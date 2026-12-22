import { describe, expect, test } from "bun:test"
import { createEffectExecution } from "../src/effect"
import { providerRuntimeAbi } from "../src/provider"
import {
  defineProviderPackage,
  ProviderPackageLoader,
} from "../src/provider-package"
import { createProviderWebSocketServer } from "../src/provider-websocket-server"
import type { BufferCapacity } from "../src/stream"

let nextProviderId = 0

async function runListen(overrides: Record<string, unknown>) {
  const provider = `test/ws-server-${++nextProviderId}`
  let called = false
  const entry = defineProviderPackage({
    abi: providerRuntimeAbi,
    provider,
    service: "std/websocket/server::WebSocketServer",
    targets: ["bun-process"],
    operations: {
      async listen() {
        called = true
        return { kind: "success", value: { id: 1 } }
      },
      async closeServer() {
        return { kind: "success", value: undefined }
      },
    },
  })
  const loader = new ProviderPackageLoader("bun-process", [
    {
      provider,
      service: "std/websocket/server::WebSocketServer",
      target: "bun-process",
      module: "test:ws-server",
      exportName: "default",
      importModule: async () => ({ default: entry }),
    },
  ])
  const loaded = await loader.load(provider)
  const server = createProviderWebSocketServer(loaded)
  const execution = createEffectExecution()
  try {
    const result = await server.listen(
      {
        port: 0,
        path: "/ws",
        protocols: [],
        receiveBuffer: { value: 4 } as BufferCapacity,
        handler: async () => {},
        ...overrides,
      },
      execution.context
    )
    return { result, called }
  } finally {
    await execution.close()
  }
}

describe("provider-websocket-server listen options validation", () => {
  test("rejects empty, untrimmed, non-string, or control/whitespace hostname", async () => {
    for (const hostname of [
      "",
      " 127.0.0.1",
      "localhost ",
      "local host",
      "127.0.0.1\u0000bad",
      "local\r\nhost",
      "127.0.0.1\thost",
      "host\u007fname",
      123,
    ]) {
      await expect(runListen({ hostname })).rejects.toThrow(
        new TypeError("WebSocket server options are invalid")
      )
    }
  })

  test("rejects path containing fragment marker #", async () => {
    await expect(runListen({ path: "/ws#frag" })).rejects.toThrow(
      new TypeError("WebSocket server options are invalid")
    )
  })

  test("accepts valid hostname and path", async () => {
    const { result, called } = await runListen({
      hostname: "127.0.0.1",
      path: "/ws/events",
    })
    expect(called).toBe(true)
    expect(result.kind).toBe("success")
  })
})
