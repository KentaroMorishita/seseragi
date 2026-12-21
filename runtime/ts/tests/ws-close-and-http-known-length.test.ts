import { describe, expect, test } from "bun:test"
import { ProviderPackageLoader } from "../src/provider-package"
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
  test.each([true, false])(
    "shutdown retries only a failed close (throws: %p)",
    async (throws) => {
      let attempts = 0
      class TrackingSocket extends FakeSocket {
        close(): void {
          attempts += 1
          if (throws && attempts === 1) throw new Error("close failed")
          // A host can still report OPEN when close returns successfully.
        }
      }
      const id = "acme/ws#client"
      const provider = createWebSocketClientProvider(
        id,
        "browser",
        TrackingSocket as unknown as WebSocketHostConstructor
      )
      const loader = new ProviderPackageLoader("browser", [
        {
          provider: id,
          service: "std/websocket::WebSocketClient",
          target: "browser",
          module: "acme/ws",
          exportName: "provider",
          loadMode: "eager",
          importModule: async () => ({ provider }),
        },
      ])
      await loader.start()
      try {
        const connected = (await provider.connect!({
          url: "ws://127.0.0.1/",
          protocols: [],
          receiveBuffer: { tag: "FailOnOverflow", value: 4 },
        })) as { kind: "success"; value: unknown }
        expect(connected.kind).toBe("success")
        const closing = provider.closeConnection!({
          connection: connected.value,
          code: 1000,
          reason: "done",
        })
        if (throws) await expect(closing).rejects.toThrow("close failed")
        else await closing
        expect(attempts).toBe(1)
      } finally {
        await loader.shutdown()
      }
      expect(attempts).toBe(throws ? 2 : 1)
    }
  )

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
