import { expect, test } from "bun:test"
import { provider as httpServer } from "../../providers/bun/http-server"
import { provider as webSocketServer } from "../../providers/bun/websocket-server"
import { createEffectExecution } from "../src/effect"
import { createProviderHttpServer } from "../src/provider-http-server"
import { ProviderPackageLoader } from "../src/provider-package"
import { createProviderWebSocketServer } from "../src/provider-websocket-server"
import type { BufferCapacity } from "../src/stream"

// Two servers that share a port would each get some of the requests.
test.each(["http", "websocket"] as const)(
  "%s: a second server on a used port fails",
  async (kind) => {
    const provider = `seseragi/runtime-bun#${kind}-server`
    const service =
      kind === "http"
        ? "std/http/server::HttpServer"
        : "std/websocket/server::WebSocketServer"
    const loader = new ProviderPackageLoader("bun-process", [
      {
        provider,
        service,
        target: "bun-process",
        module: `test:${kind}-server`,
        exportName: "default",
        importModule: async () => ({
          default: kind === "http" ? httpServer : webSocketServer,
        }),
      },
    ])
    const loaded = await loader.load(provider)
    const execution = createEffectExecution()
    const listen = (port: number) =>
      kind === "http"
        ? createProviderHttpServer(loaded).listen(
            {
              port,
              hostname: "127.0.0.1",
              handler: async () => ({
                status: 200,
                headers: [],
                body: new Uint8Array(),
              }),
            },
            execution.context
          )
        : createProviderWebSocketServer(loaded).listen(
            {
              port,
              hostname: "127.0.0.1",
              path: "/ws",
              protocols: [],
              receiveBuffer: { value: 4 } as BufferCapacity,
              handler: async () => {},
            },
            execution.context
          )
    const used = Bun.listen({
      port: 0,
      hostname: "127.0.0.1",
      socket: { data() {} },
    })
    const port = used.port
    used.stop(true)
    try {
      expect((await listen(port)).kind).toBe("success")
      expect((await listen(port)).kind).toBe("failure")
    } finally {
      await execution.close()
      await loader.shutdown()
    }
  }
)
