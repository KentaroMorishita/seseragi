import { describe, expect, test } from "bun:test"
import { createBrowserHttpClientProvider } from "../src/browser/provider-http-client"
import {
  createWebSocketClientProvider,
  type WebSocketHost,
  type WebSocketHostConstructor,
} from "../src/websocket-host-provider"

class FakeSocket implements WebSocketHost {
  readyState = 0
  protocol = ""
  bufferedAmount = 0
  binaryType = "arraybuffer"
  closeCalls = 0
  private listeners = new Map<string, Set<(event: never) => void>>()

  constructor(_url: string, _protocols?: string | string[]) {
    queueMicrotask(() => {
      this.readyState = 1
      this.emit("open", {} as never)
    })
  }

  private emit(type: string, event: never): void {
    for (const listener of this.listeners.get(type) ?? []) listener(event)
  }

  send(_data: string | Uint8Array): void {}

  close(_code?: number, _reason?: string): void {
    this.closeCalls += 1
    this.readyState = 2
  }

  addEventListener(type: string, listener: (event: never) => void): void {
    let set = this.listeners.get(type)
    if (set === undefined) {
      set = new Set()
      this.listeners.set(type, set)
    }
    set.add(listener)
  }

  removeEventListener(type: string, listener: (event: never) => void): void {
    this.listeners.get(type)?.delete(listener)
  }
}

describe("WebSocket closeConnection cleanup & browser HTTP knownLength (#1989)", () => {
  test("closeConnection removes the token so shutdown does not retain or close it again", async () => {
    const sockets: FakeSocket[] = []
    class TrackingSocket extends FakeSocket {
      constructor(url: string, protocols?: string | string[]) {
        super(url, protocols)
        sockets.push(this)
      }
    }
    const provider = createWebSocketClientProvider(
      "acme/ws#client",
      "browser",
      TrackingSocket as unknown as WebSocketHostConstructor
    )
    const connected = (await provider.connect!({
      url: "ws://127.0.0.1/",
      protocols: [],
      receiveBuffer: { tag: "FailOnOverflow", value: 4 },
    })) as { kind: "success"; value: unknown }
    expect(connected.kind).toBe("success")

    await provider.closeConnection!({
      connection: connected.value,
      code: 1000,
      reason: "done",
    })
    expect(sockets[0]!.closeCalls).toBe(1)
    // Simulate a host whose readyState stays < 2 after close()
    sockets[0]!.readyState = 1
    await (provider as { shutdown?: () => Promise<void> }).shutdown?.()
    expect(sockets[0]!.closeCalls).toBe(1)
  })

  test("browser HTTP exchange rejects overlong knownLength chunk with TypeError", async () => {
    let failure: unknown
    let fetched = false
    const provider = createBrowserHttpClientProvider(async () => {
      fetched = true
      return new Response("ok")
    })
    let pulled = false
    const body = {
      knownLength: 2,
      pull: async () => {
        if (pulled) return { done: true as const, value: undefined }
        pulled = true
        return { done: false as const, value: new Uint8Array([1, 2, 3]) }
      },
      cancel: async () => {},
    }
    const reg = provider.exchange!(
      {
        method: "POST",
        url: "https://example.com/",
        headers: [],
        followRedirects: false,
        maxRedirects: 0,
        maxResponseBodyBytes: 1024,
      },
      {
        next: () => {},
        complete: () => {},
        failure: (value: unknown) => {
          failure = value
        },
        defect: (value: unknown) => {
          failure = value
        },
      },
      body
    ) as { demand: (n: number) => void; unsubscribe: () => Promise<void> }
    reg.demand(1)
    await new Promise((resolve) => setTimeout(resolve, 20))
    expect(fetched).toBe(false)
    expect(failure).toEqual({
      tag: "HttpConnectionFailure",
      value: "HTTP request body length is invalid",
    })
    await reg.unsubscribe()
  })
})
