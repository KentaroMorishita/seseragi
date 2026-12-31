import {
  type EffectContext,
  fail,
  registerResourceFinalizer,
  throwIfCancelled,
  type Unit,
} from "./effect"
import {
  invokeProviderOperation,
  openProviderSubscription,
  type ProviderBridgeOutcome,
  ProviderCodecRegistry,
  type ProviderHandle,
  type ProviderOperationContract,
} from "./provider"
import type { LoadedProviderEntry } from "./provider-package"
import { type ServiceResult, serviceSuccess } from "./service"
import { fromPull, type PullStreamSource } from "./stream"
import {
  type WebSocketClient,
  type WebSocketConnection,
  type WebSocketConnectOptions,
  type WebSocketError,
  type WebSocketErrorTag,
  type WebSocketEvent,
  type WebSocketMessage,
  type WebSocketProviderFailure,
  webSocketErrorFrom,
  webSocketFailure,
} from "./websocket"

const handleType = /* @__PURE__ */ Object.freeze({
  kind: "named",
  identity: "std/websocket::ConnectionHandle",
} as const)
const errorType = /* @__PURE__ */ Object.freeze({
  kind: "named",
  identity: "std/websocket::WebSocketError",
} as const)
const messageType = /* @__PURE__ */ Object.freeze({
  kind: "named",
  identity: "std/websocket::WebSocketEvent",
} as const)
const unit = /* @__PURE__ */ Object.freeze({ kind: "unit" } as const)
const never = /* @__PURE__ */ Object.freeze({ kind: "never" } as const)
const string = /* @__PURE__ */ Object.freeze({
  kind: "primitive",
  name: "string",
} as const)

const connectContract = contract(
  "std/websocket::WebSocketClient#connect",
  "resource",
  "std/websocket::ConnectRequest",
  handleType,
  errorType
)
const codecs = new ProviderCodecRegistry([
  namedCodec("std/websocket::ConnectRequest", validateConnect),
  namedCodec("std/websocket::WebSocketEvent", validateEvent),
  namedCodec("std/websocket::WebSocketError", validateError),
])

export function createProviderWebSocketClient(
  loaded: LoadedProviderEntry
): WebSocketClient {
  if (loaded.service !== "std/websocket::WebSocketClient") {
    throw new TypeError(
      "resolved provider does not implement std/websocket::WebSocketClient"
    )
  }
  return Object.freeze({
    async connect(options: WebSocketConnectOptions, context: EffectContext) {
      const outcome = await invokeProviderOperation({
        provider: loaded.provider,
        service: loaded.service,
        operation: connectContract,
        entry: loaded.entry,
        input: options,
        codecs,
        context,
      })
      if (outcome.kind === "defect") throw outcome.defect
      if (outcome.kind === "failure") {
        return webSocketFailureResult(outcome.failure)
      }
      const handle = outcome.value as ProviderHandle
      // The connection is owned before anything else can fail or be cancelled,
      // so one that opens late is still closed (spec 15.28).
      const state = connectionState(loaded, handle)
      const registration = registerResourceFinalizer(context, () =>
        closeState(state, 1000, "").then(() => undefined)
      )
      state.unregisterCleanup = registration.unregister
      await registration.ready
      throwIfCancelled(context)
      const protocol = await invoke(
        loaded,
        contractsFor(loaded.service).protocol,
        handle,
        context
      )
      return serviceSuccess(connectionFor(state, options, protocol as string))
    },
  })
}

type ConnectionState = {
  readonly loaded: LoadedProviderEntry
  readonly handle: ProviderHandle
  unregisterCleanup: () => void
  closeCompletion?: Promise<ServiceResult<never, Unit>>
}

function connectionState(
  loaded: LoadedProviderEntry,
  handle: ProviderHandle
): ConnectionState {
  return { loaded, handle, unregisterCleanup: () => undefined }
}

/** Closes a connection once; later closes wait for the first. */
function closeState(
  state: ConnectionState,
  code: number,
  reason: string
): Promise<ServiceResult<never, Unit>> {
  state.closeCompletion ??= (async () => {
    const { loaded, handle } = state
    const outcome = await invokeProviderOperation({
      provider: loaded.provider,
      service: loaded.service,
      operation: contractsFor(loaded.service).close,
      entry: loaded.entry,
      input: { connection: handle, code, reason },
      codecs,
    })
    if (outcome.kind === "defect") throw outcome.defect
    if (outcome.kind === "failure") {
      throw new TypeError("WebSocket close returned an impossible failure")
    }
    // The scope owns the connection until the close completes.
    state.unregisterCleanup()
    return serviceSuccess(undefined)
  })()
  return state.closeCompletion
}

function connectionFor(
  state: ConnectionState,
  options: WebSocketConnectOptions,
  protocol: string
): WebSocketConnection {
  const { loaded, handle } = state
  const contracts = contractsFor(loaded.service)
  const events = fromPull<unknown, WebSocketError, WebSocketEvent>(() => {
    const source = openProviderSubscription({
      provider: loaded.provider,
      service: loaded.service,
      operation: contracts.receive,
      entry: loaded.entry,
      input: handle,
      codecs,
      pushBuffer: {
        capacity: options.receiveBuffer.value,
        // The capacity counts messages. The close is the last event, so it
        // always has a place.
        takesPlace: (event) =>
          (event as WebSocketEvent | undefined)?.tag !== "RemoteClosed",
        overflowFailure: Object.freeze({
          tag: "WebSocketBufferOverflow",
          message: `WebSocket receive buffer exceeded ${options.receiveBuffer.value} messages`,
        }),
      },
    })
    // The subscription rejects a pull with the decoded WebSocketError; the
    // Stream fails with it, as a typed failure rather than a Defect.
    return Object.freeze({
      async pull(context: EffectContext) {
        try {
          return (await source.pull(context)) as IteratorResult<WebSocketEvent>
        } catch (cause) {
          if (!isWebSocketError(cause)) throw cause
          return await fail(webSocketErrorFrom(cause))(undefined, context)
        }
      },
      close: source.close,
    }) satisfies PullStreamSource<WebSocketEvent>
  })
  return Object.freeze({
    handle,
    protocol,
    events,
    async send(message: WebSocketMessage, context: EffectContext) {
      if (state.closeCompletion !== undefined)
        return webSocketFailure("WebSocketClosed", "WebSocket is closed")
      const outcome = await invokeProviderOperation({
        provider: loaded.provider,
        service: loaded.service,
        operation: contracts.send,
        entry: loaded.entry,
        input: { connection: handle, message },
        codecs,
        context,
      })
      return unitResult(outcome)
    },
    async close(code: number, reason: string) {
      if (state.closeCompletion === undefined) validateCloseCode(code, reason)
      return closeState(state, code, reason)
    },
  })
}

async function invoke(
  loaded: LoadedProviderEntry,
  operation: ProviderOperationContract,
  input: unknown,
  context: EffectContext
): Promise<unknown> {
  const outcome = await invokeProviderOperation({
    provider: loaded.provider,
    service: loaded.service,
    operation,
    entry: loaded.entry,
    input,
    codecs,
    context,
  })
  if (outcome.kind === "defect") throw outcome.defect
  if (outcome.kind === "failure") {
    throw new TypeError(`${operation.identity} returned an impossible failure`)
  }
  return outcome.value
}

function unitResult(
  outcome: ProviderBridgeOutcome
): ServiceResult<WebSocketError, Unit> {
  if (outcome.kind === "defect") throw outcome.defect
  if (outcome.kind === "failure") {
    return webSocketFailureResult(outcome.failure)
  }
  return serviceSuccess(undefined)
}

function webSocketFailureResult(
  value: unknown
): ServiceResult<WebSocketError, never> {
  const error = validateError(value)
  return webSocketFailure(error.tag, error.message)
}

function contract(
  identity: string,
  kind: ProviderOperationContract["kind"],
  input: ProviderOperationContract["input"] | string,
  success: ProviderOperationContract["success"],
  failure: ProviderOperationContract["failure"]
): ProviderOperationContract {
  return Object.freeze({
    identity,
    kind,
    input:
      typeof input === "string"
        ? ({ kind: "named", identity: input } as const)
        : input,
    success,
    failure,
  })
}

function namedCodec(identity: string, validate: (value: unknown) => unknown) {
  return { identity, encode: validate, decode: validate }
}

function validateConnect(value: unknown): WebSocketConnectOptions {
  const options = value as Partial<WebSocketConnectOptions>
  if (
    typeof value !== "object" ||
    value === null ||
    typeof options.url !== "string" ||
    !Array.isArray(options.protocols) ||
    options.protocols.some((protocol) => !validProtocol(protocol)) ||
    new Set(options.protocols).size !== options.protocols.length ||
    typeof options.receiveBuffer !== "object" ||
    options.receiveBuffer === null ||
    !Number.isSafeInteger(options.receiveBuffer.value) ||
    options.receiveBuffer.value <= 0
  ) {
    throw new TypeError("WebSocket connect options are invalid")
  }
  return Object.freeze({
    url: options.url,
    protocols: Object.freeze([...options.protocols]),
    receiveBuffer: options.receiveBuffer,
  }) as WebSocketConnectOptions
}

function validateEvent(value: unknown, allowClose = true): WebSocketEvent {
  if (typeof value !== "object" || value === null) {
    throw new TypeError("WebSocket event is invalid")
  }
  const event = value as WebSocketEvent
  if (event.tag === "TextMessage" && typeof event.text === "string") {
    return Object.freeze({ tag: event.tag, text: event.text })
  }
  if (event.tag === "BytesMessage" && event.bytes instanceof Uint8Array) {
    return Object.freeze({ tag: event.tag, bytes: new Uint8Array(event.bytes) })
  }
  if (
    allowClose &&
    event.tag === "RemoteClosed" &&
    Number.isSafeInteger(event.close?.code) &&
    event.close.code >= 1000 &&
    event.close.code <= 4999 &&
    typeof event.close?.reason === "string" &&
    typeof event.close?.wasClean === "boolean"
  ) {
    return Object.freeze({
      tag: event.tag,
      close: Object.freeze({ ...event.close }),
    })
  }
  throw new TypeError("WebSocket event is invalid")
}

function readClosedError(value: unknown): WebSocketProviderFailure | undefined {
  if (
    typeof value !== "object" ||
    value === null ||
    value instanceof Error ||
    ![Object.prototype, null].includes(Object.getPrototypeOf(value))
  ) {
    return undefined
  }
  const keys = Reflect.ownKeys(value)
  if (
    keys.length !== 2 ||
    keys.some((key) => key !== "tag" && key !== "message")
  ) {
    return undefined
  }
  const tagDesc = Object.getOwnPropertyDescriptor(value, "tag")
  const messageDesc = Object.getOwnPropertyDescriptor(value, "message")
  if (
    tagDesc === undefined ||
    !("value" in tagDesc) ||
    messageDesc === undefined ||
    !("value" in messageDesc) ||
    !isWebSocketErrorTag(tagDesc.value) ||
    typeof messageDesc.value !== "string"
  ) {
    return undefined
  }
  return Object.freeze({
    tag: tagDesc.value,
    message: messageDesc.value,
  })
}

function validateError(value: unknown): WebSocketProviderFailure {
  const error = readClosedError(value)
  if (error === undefined) {
    throw new TypeError("WebSocket failure is invalid")
  }
  return error
}

function isWebSocketError(value: unknown): value is WebSocketProviderFailure {
  return readClosedError(value) !== undefined
}

function isWebSocketErrorTag(value: unknown): value is WebSocketErrorTag {
  return (
    value === "InvalidWebSocketUrl" ||
    value === "WebSocketConnectionFailed" ||
    value === "WebSocketProtocolMismatch" ||
    value === "WebSocketSendFailed" ||
    value === "WebSocketBufferOverflow" ||
    value === "WebSocketClosed"
  )
}

function validProtocol(value: unknown): value is string {
  return (
    typeof value === "string" &&
    value.length > 0 &&
    /^[!#$%&'*+\-.^_`|~0-9A-Za-z]+$/u.test(value)
  )
}

function validateCloseCode(code: unknown, reason: unknown): void {
  if (
    typeof code !== "number" ||
    !Number.isSafeInteger(code) ||
    (code !== 1000 && (code < 3000 || code > 4999)) ||
    typeof reason !== "string" ||
    new TextEncoder().encode(reason).byteLength > 123
  ) {
    throw new TypeError("WebSocket close code or reason is invalid")
  }
}

/** Wraps a connection that a server accepted. */
export function createProviderWebSocketConnection(
  loaded: LoadedProviderEntry,
  handle: ProviderHandle,
  options: WebSocketConnectOptions,
  protocol: string
): WebSocketConnection {
  return connectionFor(connectionState(loaded, handle), options, protocol)
}

function contractsFor(service: string): Readonly<{
  receive: ProviderOperationContract
  send: ProviderOperationContract
  close: ProviderOperationContract
  protocol: ProviderOperationContract
}> {
  return Object.freeze({
    receive: Object.freeze({
      identity: `${service}#receive`,
      kind: "subscription",
      input: handleType,
      success: messageType,
      failure: errorType,
    }),
    send: contract(
      `${service}#send`,
      "one-shot",
      {
        kind: "record",
        fields: [
          { name: "connection", type: handleType },
          { name: "message", type: messageType },
        ],
      },
      unit,
      errorType
    ),
    close: contract(
      `${service}#closeConnection`,
      "one-shot",
      {
        kind: "record",
        fields: [
          { name: "connection", type: handleType },
          { name: "code", type: { kind: "primitive", name: "int" } },
          { name: "reason", type: string },
        ],
      },
      unit,
      never
    ),
    protocol: Object.freeze({
      identity: `${service}#protocol`,
      kind: "one-shot",
      input: handleType,
      success: string,
      failure: never,
    }),
  })
}
