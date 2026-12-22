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

async function captureHandler(offeredProtocols: ReadonlyArray<string>) {
  const provider = `test/ws-attach-${++nextProviderId}`
  let captured: ((value: unknown) => Promise<void>) | undefined
  let seenProtocol: string | undefined
  const entry = defineProviderPackage({
    abi: providerRuntimeAbi,
    provider,
    service: "std/websocket/server::WebSocketServer",
    targets: ["bun-process"],
    operations: {
      async listen(options) {
        captured = (options as { handler: (value: unknown) => Promise<void> })
          .handler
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
      module: `test:${provider}`,
      exportName: "default",
      importModule: async () => ({ default: entry }),
    },
  ])
  const loaded = await loader.load(provider)
  const server = createProviderWebSocketServer(loaded)
  const execution = createEffectExecution()
  const listened = await server.listen(
    {
      port: 0,
      path: "/ws",
      protocols: offeredProtocols,
      receiveBuffer: { value: 4 } as BufferCapacity,
      handler: async (connection) => {
        seenProtocol = connection.protocol
      },
    },
    execution.context
  )
  if (listened.kind !== "success" || captured === undefined) {
    await execution.close()
    throw new Error("expected listen to succeed")
  }
  return {
    handler: captured,
    getSeenProtocol: () => seenProtocol,
    close: () => execution.close(),
  }
}

describe("provider-websocket-server connectionAttachment validation", () => {
  test("rejects extra keys, getters, prototypes, and invalid/unoffered protocols", async () => {
    const { handler, close } = await captureHandler(["chat"])
    try {
      const withGetter = {}
      Object.defineProperty(withGetter, "token", {
        enumerable: true,
        get: () => ({}),
      })
      Object.defineProperty(withGetter, "protocol", {
        enumerable: true,
        value: "chat",
      })
      const inherited = Object.create({ token: {}, protocol: "chat" })

      for (const bad of [
        { token: {}, protocol: "chat", extra: true },
        withGetter,
        inherited,
        { token: {}, protocol: "bad protocol" },
        { token: {}, protocol: "other" },
      ]) {
        await expect(handler(bad)).rejects.toThrow(
          new TypeError("WebSocket server connection attachment is invalid")
        )
      }
    } finally {
      await close()
    }
  })

  test("accepts empty protocol and offered protocol", async () => {
    const { handler, getSeenProtocol, close } = await captureHandler(["chat"])
    try {
      await handler({ token: {}, protocol: "" })
      expect(getSeenProtocol()).toBe("")
      await handler({ token: {}, protocol: "chat" })
      expect(getSeenProtocol()).toBe("chat")
    } finally {
      await close()
    }
  })
})
