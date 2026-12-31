import {
  type ProviderResult,
  type ProviderSubscriptionObserver,
  type ProviderSubscriptionRegistration,
  withProviderCancellation,
} from "@seseragi/runtime/provider"

type Event =
  | Readonly<{ tag: "TextMessage"; text: string }>
  | Readonly<{ tag: "BytesMessage"; bytes: Uint8Array }>
  | Readonly<{
      tag: "RemoteClosed"
      close: Readonly<{ code: number; reason: string; wasClean: boolean }>
    }>

export type ServerConnectionHost = Readonly<{
  protocol: string
  write: (message: Exclude<Event, { tag: "RemoteClosed" }>) => Promise<void>
  close: (code: number, reason: string) => void
}>

/** The largest message a server takes; a larger one closes with 1009. */
export const maxMessageBytes = 16 * 1024 * 1024

export class ServerConnectionToken {
  readonly #host: ServerConnectionHost
  readonly #capacity: number
  readonly #queued: Event[] = []
  #observer: ProviderSubscriptionObserver | undefined
  #failure: unknown
  #terminal = false
  /** A cancelled send closed the connection; its close may not be done. */
  #cancelled = false
  /** Ends each send that has not completed. */
  readonly #pendingSends = new Set<() => void>()
  #sendTail = Promise.resolve()

  constructor(host: ServerConnectionHost, capacity: number) {
    this.#host = host
    this.#capacity = capacity
  }

  get protocol(): string {
    return this.#host.protocol
  }

  emit(event: Event): void {
    if (this.#terminal) return
    if (this.#observer !== undefined) {
      this.#observer.next(event)
      if (event.tag === "RemoteClosed") {
        this.#terminal = true
        this.#observer.complete()
      }
      return
    }
    // The capacity counts messages, so the close always has a place.
    if (event.tag !== "RemoteClosed" && this.#queued.length >= this.#capacity) {
      this.#fail({
        tag: "WebSocketBufferOverflow",
        message: `WebSocket receive buffer exceeded ${this.#capacity} messages`,
      })
      this.#host.close(1008, "receive buffer overflow")
      return
    }
    this.#queued.push(event)
    if (event.tag === "RemoteClosed") this.#terminal = true
  }

  subscribe(
    observer: ProviderSubscriptionObserver
  ): ProviderSubscriptionRegistration {
    if (this.#observer !== undefined) {
      throw new TypeError("WebSocket connection already has an active receiver")
    }
    this.#observer = observer
    if (this.#failure !== undefined) {
      observer.failure(this.#failure)
    } else {
      for (const event of this.#queued.splice(0)) observer.next(event)
      if (this.#terminal) observer.complete()
    }
    return Object.freeze({
      demand() {},
      unsubscribe: () => {
        if (this.#observer === observer) this.#observer = undefined
      },
    })
  }

  send(
    message: Exclude<Event, { tag: "RemoteClosed" }>
  ): Promise<ProviderResult> {
    if (this.#terminal || this.#cancelled) {
      return Promise.resolve(failure("WebSocketClosed", "WebSocket is closed"))
    }
    if (this.#pendingSends.size >= 16) {
      return Promise.resolve(
        failure(
          "WebSocketSendFailed",
          "WebSocket send backpressure queue exceeded 16 messages"
        )
      )
    }
    const completion = this.#sendTail.then(() => {
      if (this.#terminal || this.#cancelled) {
        throw new Error("WebSocket is closed")
      }
      return this.#host.write(message)
    })
    this.#sendTail = completion.catch(() => undefined)
    // The peer may never take a message, so once one send is cancelled, no
    // send waits for its write.
    let end = (): void => undefined
    const ended = new Promise<never>((_resolve, reject) => {
      end = () => reject(new Error("WebSocket closed while sending"))
    })
    this.#pendingSends.add(end)
    return withProviderCancellation(
      Promise.race([completion, ended])
        .then(
          () => success(undefined),
          (cause) =>
            this.#cancelled
              ? failure("WebSocketClosed", "WebSocket closed while sending")
              : failure("WebSocketSendFailed", errorMessage(cause))
        )
        .finally(() => {
          this.#pendingSends.delete(end)
        }),
      () => this.#cancelSends()
    )
  }

  #cancelSends(): void {
    if (this.#terminal || this.#cancelled) return
    this.#cancelled = true
    for (const end of this.#pendingSends) end()
    this.#host.close(1000, "cancelled")
  }

  close(code: number, reason: string): void {
    if (this.#terminal) return
    this.#host.close(code, reason)
  }

  /** The peer broke the protocol or sent too large a message. */
  fail(): void {
    this.#fail({
      tag: "WebSocketConnectionFailed",
      message: "WebSocket transport failed",
    })
  }

  #fail(failureValue: unknown): void {
    if (this.#terminal) return
    this.#terminal = true
    this.#queued.length = 0
    this.#failure = failureValue
    // The host may not end their writes for a while.
    for (const end of this.#pendingSends) end()
    this.#observer?.failure(failureValue)
  }
}

export function startConnectionHandler(
  connection: ServerConnectionToken,
  handler: () => Promise<void>,
  connections: Set<ServerConnectionToken>,
  children: Set<Promise<void>>
): void {
  const child = Promise.resolve()
    .then(handler)
    .then(
      () => connection.close(1000, "handler completed"),
      () => connection.close(1011, "handler failed")
    )
  children.add(child)
  const cleanup = (): void => {
    connections.delete(connection)
    children.delete(child)
  }
  // Observe both outcomes, including a host close failure. An ignored finally()
  // would create a second rejected Promise when the connection handler fails.
  void child.then(cleanup, cleanup)
}

export const connectionOperations = Object.freeze({
  receive(value: unknown, observerValue: unknown) {
    const observer = observerValue as ProviderSubscriptionObserver
    if (
      typeof observer?.next !== "function" ||
      typeof observer.complete !== "function" ||
      typeof observer.failure !== "function" ||
      typeof observer.defect !== "function"
    ) {
      throw new TypeError("WebSocket receive bridge is invalid")
    }
    return connection(value).subscribe(observer)
  },
  send(value: unknown) {
    const request = value as {
      connection?: unknown
      message?: Exclude<Event, { tag: "RemoteClosed" }>
    }
    const token = connection(request.connection)
    if (
      request.message?.tag !== "TextMessage" &&
      request.message?.tag !== "BytesMessage"
    ) {
      throw new TypeError("WebSocket send message is invalid")
    }
    return token.send(request.message)
  },
  async closeConnection(value: unknown) {
    const request = value as {
      connection?: unknown
      code?: unknown
      reason?: unknown
    }
    const token = connection(request.connection)
    if (
      typeof request.code !== "number" ||
      typeof request.reason !== "string"
    ) {
      throw new TypeError("WebSocket close request is invalid")
    }
    token.close(request.code, request.reason)
    return success(undefined)
  },
  async protocol(value: unknown) {
    return success(connection(value).protocol)
  },
})

export function listenRequest(value: unknown): Readonly<{
  hostname?: string
  port: number
  path: string
  protocols: ReadonlyArray<string>
  receiveBuffer: Readonly<{ value: number }>
  handler: (attachment: unknown) => Promise<void>
}> {
  if (
    typeof value !== "object" ||
    value === null ||
    typeof (value as { handler?: unknown }).handler !== "function"
  ) {
    throw new TypeError("WebSocket listen request is invalid")
  }
  return value as ReturnType<typeof listenRequest>
}

export function success(value: unknown): ProviderResult {
  return { kind: "success", value }
}

export function unavailable(cause: unknown): ProviderResult {
  return failure("WebSocketConnectionFailed", errorMessage(cause))
}

function connection(value: unknown): ServerConnectionToken {
  if (!(value instanceof ServerConnectionToken)) {
    throw new TypeError("WebSocket server connection handle is invalid")
  }
  return value
}

function failure(tag: string, message: string): ProviderResult {
  return { kind: "failure", failure: Object.freeze({ tag, message }) }
}

function errorMessage(cause: unknown): string {
  return cause instanceof Error ? cause.message : "WebSocket host failure"
}
