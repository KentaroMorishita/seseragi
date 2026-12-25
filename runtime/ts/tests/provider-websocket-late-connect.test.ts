import { describe, expect, test } from "bun:test"
import { createEffectExecution } from "../src/effect"
import { createProviderWebSocketClient } from "../src/provider-websocket"
import type { BufferCapacity } from "../src/stream"

const success = (value?: unknown) => ({ kind: "success", value })
const options = {
  url: "ws://example.test/",
  protocols: [],
  receiveBuffer: { value: 1 } as unknown as BufferCapacity,
}

function setup(overrides: Record<string, unknown> = {}) {
  const connected = Promise.withResolvers<unknown>()
  const released = Promise.withResolvers<unknown>()
  let closes = 0
  const client = createProviderWebSocketClient({
    provider: "test/late#web-socket",
    service: "std/websocket::WebSocketClient",
    entry: {
      connect: () => connected.promise,
      protocol: async () => success(""),
      closeConnection: () => {
        closes += 1
        return released.promise
      },
      ...overrides,
    } as never,
  })
  return { client, connected, released, closes: () => closes }
}

describe("WebSocket connections that finish late (spec 15.27, 15.28)", () => {
  test("closes a connection that opens after the caller was cancelled", async () => {
    const { client, connected, released, closes } = setup()
    const execution = createEffectExecution()
    const opened = Promise.resolve(client.connect(options, execution.context))
    const outcome = opened.then(
      () => "opened",
      () => "cancelled"
    )
    const cancelled = execution.cancel("test")
    released.resolve(success())
    connected.resolve(success({ id: 1 }))
    expect(await outcome).toBe("cancelled")
    await cancelled
    expect(closes()).toBe(1)
  })

  test("closes a connection whose protocol cannot be read", async () => {
    const { client, connected, released, closes } = setup({
      protocol: async () => success(1),
    })
    const execution = createEffectExecution()
    released.resolve(success())
    connected.resolve(success({ id: 1 }))
    await expect(
      Promise.resolve(client.connect(options, execution.context))
    ).rejects.toThrow()
    await execution.cancel("test")
    expect(closes()).toBe(1)
  })

  test("a second close waits for the first", async () => {
    const { client, connected, released, closes } = setup()
    const execution = createEffectExecution()
    connected.resolve(success({ id: 1 }))
    const result = await client.connect(options, execution.context)
    if (result.kind !== "success") throw new Error("not connected")
    const first = Promise.resolve(
      result.value.close(1000, "", execution.context)
    )
    let done = false
    const second = Promise.resolve(
      result.value.close(1000, "", execution.context)
    ).then(() => {
      done = true
    })
    await Bun.sleep(5)
    expect(done).toBe(false)
    released.resolve(success())
    await Promise.all([first, second])
    expect(closes()).toBe(1)
  })
})
