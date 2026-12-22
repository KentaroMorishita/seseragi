import { describe, expect, test } from "bun:test"
import { createEffectExecution } from "../src/effect"
import { providerRuntimeAbi } from "../src/provider"
import {
  defineProviderPackage,
  ProviderPackageLoader,
} from "../src/provider-package"
import { createProviderWebSocketClient } from "../src/provider-websocket"
import type { BufferCapacity } from "../src/stream"

let nextProviderId = 0

async function setupClient(closeEventCode?: number) {
  const provider = `test/ws-client-${++nextProviderId}`
  const entry = defineProviderPackage({
    abi: providerRuntimeAbi,
    provider,
    service: "std/websocket::WebSocketClient",
    targets: ["bun-process"],
    operations: {
      async connect(input) {
        if ((input as { url: string }).url === "") {
          return {
            kind: "failure",
            failure: {
              tag: "InvalidWebSocketUrl",
              message: "WebSocket URL is invalid",
            },
          }
        }
        return { kind: "success", value: { id: 1 } }
      },
      async protocol() {
        return { kind: "success", value: "" }
      },
      async closeConnection() {
        return { kind: "success", value: undefined }
      },
      receive(_input, observer) {
        const target = observer as {
          next(value: unknown): void
          complete(): void
        }
        queueMicrotask(() => {
          target.next({
            tag: "RemoteClosed",
            close: { code: closeEventCode, reason: "", wasClean: true },
          })
          target.complete()
        })
        return { demand() {}, unsubscribe() {} }
      },
    },
  })
  const loader = new ProviderPackageLoader("bun-process", [
    {
      provider,
      service: "std/websocket::WebSocketClient",
      target: "bun-process",
      module: `test:${provider}`,
      exportName: "default",
      importModule: async () => ({ default: entry }),
    },
  ])
  const loaded = await loader.load(provider)
  return createProviderWebSocketClient(loaded)
}

describe("provider-websocket connect and event validation", () => {
  test("returns the adapter failure for an empty url", async () => {
    const client = await setupClient(1000)
    const execution = createEffectExecution()
    try {
      const result = await client.connect(
        {
          url: "",
          protocols: [],
          receiveBuffer: { value: 4 } as BufferCapacity,
        },
        execution.context
      )
      expect(result).toMatchObject({
        kind: "failure",
        error: { tag: "InvalidWebSocketUrl" },
      })
    } finally {
      await execution.close()
    }
  })

  test("rejects out-of-range RemoteClosed codes and accepts 1000..4999", async () => {
    for (const badCode of [-1, 0, 999, 5000, 99999]) {
      const client = await setupClient(badCode)
      const execution = createEffectExecution()
      try {
        const connected = await client.connect(
          {
            url: "ws://example.com/ws",
            protocols: [],
            receiveBuffer: { value: 4 } as BufferCapacity,
          },
          execution.context
        )
        if (connected.kind !== "success") {
          throw new Error("expected connect to succeed")
        }
        const cursor = await connected.value.events.open(
          undefined,
          execution.context
        )
        await expect(cursor.next()).rejects.toThrow(
          /WebSocket event is invalid/
        )
      } finally {
        await execution.close()
      }
    }

    const client = await setupClient(1006)
    const execution = createEffectExecution()
    try {
      const connected = await client.connect(
        {
          url: "ws://example.com/ws",
          protocols: [],
          receiveBuffer: { value: 4 } as BufferCapacity,
        },
        execution.context
      )
      if (connected.kind !== "success") {
        throw new Error("expected connect to succeed")
      }
      const cursor = await connected.value.events.open(
        undefined,
        execution.context
      )
      const next = await cursor.next()
      expect(next.done).toBe(false)
      if (!next.done) {
        expect(next.value).toEqual({
          tag: "RemoteClosed",
          close: { code: 1006, reason: "", wasClean: true },
        })
      }
    } finally {
      await execution.close()
    }
  })
})
