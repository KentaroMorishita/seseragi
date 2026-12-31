import { describe, expect, test } from "bun:test"
import {
  createWebSocketClientProvider,
  type WebSocketHost,
} from "../src/websocket-host-provider"

class FakeSocket implements WebSocketHost {
  readyState = 1
  protocol = ""
  bufferedAmount = 0
  binaryType = "arraybuffer"
  closeCalls: Array<[number | undefined, string | undefined]> = []
  #listeners = new Map<string, Set<(event: never) => void>>()

  constructor(_url: string, _protocols?: string | string[]) {
    queueMicrotask(() => this.emit("open", {}))
  }

  send(_data: string | Uint8Array): void {}

  close(code?: number, reason?: string): void {
    this.closeCalls.push([code, reason])
    this.readyState = 3
  }

  addEventListener(type: string, listener: (event: never) => void): void {
    let set = this.#listeners.get(type)
    if (!set) {
      set = new Set()
      this.#listeners.set(type, set)
    }
    set.add(listener)
  }

  removeEventListener(type: string, listener: (event: never) => void): void {
    this.#listeners.get(type)?.delete(listener)
  }

  emit(type: string, event: unknown): void {
    for (const listener of this.#listeners.get(type) ?? []) {
      listener(event as never)
    }
  }
}

async function openProviderHandle() {
  let socket: FakeSocket | undefined
  class CapturingSocket extends FakeSocket {
    constructor(url: string, protocols?: string | string[]) {
      super(url, protocols)
      socket = this
    }
  }
  const provider = createWebSocketClientProvider(
    "test/ws-host",
    "bun-process",
    CapturingSocket
  )
  const result = await provider.connect!({
    url: "ws://example.com/socket",
    protocols: [],
    receiveBuffer: { value: 4 },
  })
  if (result.kind !== "success") {
    throw new Error("expected connect to succeed")
  }
  return { provider, handle: result.value, socket: socket as FakeSocket }
}

describe("websocket-host-provider boundary validation", () => {
  test("rejects invalid close codes and overlong UTF-8 reasons", async () => {
    const { provider, handle, socket } = await openProviderHandle()

    for (const bad of [
      { connection: handle, code: 1006, reason: "" },
      { connection: handle, code: 2999, reason: "" },
      { connection: handle, code: 5000, reason: "" },
      { connection: handle, code: 1000.5, reason: "" },
      { connection: handle, code: "1000", reason: "" },
      { connection: handle, code: 1000, reason: 42 },
      { connection: handle, code: 1000, reason: "a".repeat(124) },
      { connection: handle, code: 1000, reason: "あ".repeat(42) },
    ]) {
      await expect(provider.closeConnection!(bad)).rejects.toThrow(
        new TypeError("WebSocket close code or reason is invalid")
      )
    }
    expect(socket.closeCalls).toEqual([])
  })

  test("a close takes no place in a full receive buffer", async () => {
    const { provider, handle, socket } = await openProviderHandle()
    const texts = ["a", "b", "c", "d"]
    for (const data of texts) socket.emit("message", { data })
    socket.emit("close", { code: 1000, reason: "bye", wasClean: true })
    await new Promise((resolve) => setTimeout(resolve, 0))
    const events: unknown[] = []
    ;(provider.receive as (...input: unknown[]) => unknown)(handle, {
      next: (event: unknown) => events.push(event),
      complete: () => events.push("complete"),
      failure: (cause: unknown) => events.push(cause),
      defect: (cause: unknown) => events.push(cause),
    })
    expect(events).toEqual([
      ...texts.map((text) => ({ tag: "TextMessage", text })),
      {
        tag: "RemoteClosed",
        close: { code: 1000, reason: "bye", wasClean: true },
      },
      "complete",
    ])
    expect(socket.closeCalls).toEqual([])
  })

  test("leaves the URL out of a refused connection", async () => {
    const connect = async (url: string, message: string) => {
      class RefusingSocket extends FakeSocket {
        constructor(address: string) {
          super(address)
          throw new SyntaxError(message.replace("%", address))
        }
      }
      const provider = createWebSocketClientProvider(
        "test/ws-host",
        "bun-process",
        RefusingSocket
      )
      return await provider.connect!({
        url,
        protocols: [],
        receiveBuffer: { value: 4 },
      })
    }
    const refused = (message: string) => ({
      kind: "failure",
      failure: { tag: "WebSocketConnectionFailed", message },
    })
    expect(await connect("ws://a.test/?token=b#c", "bad fragment: %")).toEqual(
      refused("URL has fragment component")
    )
    expect(await connect("ws://a.test/?token=b", "blocked: %")).toEqual(
      refused("WebSocket connection was refused by the host")
    )
    expect(await connect("ws://a.test/", "duplicate protocols")).toEqual(
      refused("duplicate protocols")
    )
  })

  test("rejects forged connection handles", async () => {
    const { provider } = await openProviderHandle()
    const forged = {
      socket: {
        send() {},
        close() {},
      },
    }

    await expect(
      provider.closeConnection!({
        connection: forged,
        code: 1000,
        reason: "",
      })
    ).rejects.toThrow(new TypeError("WebSocket connection handle is invalid"))
    await expect(provider.protocol!(forged)).rejects.toThrow(
      new TypeError("WebSocket connection handle is invalid")
    )
    expect(() =>
      provider.send!({
        connection: forged,
        message: { tag: "TextMessage", text: "hi" },
      })
    ).toThrow(new TypeError("WebSocket connection handle is invalid"))
  })

  test("accepts valid close code and 123-byte UTF-8 reason", async () => {
    const { provider, handle, socket } = await openProviderHandle()
    const reason = "あ".repeat(41) // 123 UTF-8 bytes
    const result = await provider.closeConnection!({
      connection: handle,
      code: 3000,
      reason,
    })
    expect(result).toEqual({ kind: "success", value: undefined })
    expect(socket.closeCalls).toEqual([[3000, reason]])
  })
})
