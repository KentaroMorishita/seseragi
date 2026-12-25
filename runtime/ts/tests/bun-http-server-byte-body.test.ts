import { expect, test } from "bun:test"
import { createBunHttpServerProvider } from "../../providers/bun/http-server"
import { createEffectExecution } from "../src/effect"
import { createProviderHttpServer } from "../src/provider-http-server"
import { ProviderPackageLoader } from "../src/provider-package"

type Header = Readonly<{ name: string; value: string }>

test("Bun sends a byte body with its length and without a content-type of its own", async () => {
  let port = 0
  let body = new Uint8Array()
  let headers: Header[] = []
  const provider = createBunHttpServerProvider({
    serve(options) {
      const server = Bun.serve(options as Parameters<typeof Bun.serve>[0])
      port = server.port ?? 0
      return server
    },
  } as Parameters<typeof createBunHttpServerProvider>[0])
  const name = "seseragi/runtime-bun#http-server"
  const loader = new ProviderPackageLoader("bun-process", [
    {
      provider: name,
      service: "std/http/server::HttpServer",
      target: "bun-process",
      module: "test:bun-http-server",
      exportName: "default",
      importModule: async () => ({ default: provider }),
    },
  ])
  const server = createProviderHttpServer(await loader.load(name))
  const execution = createEffectExecution()
  const listening = await server.listen(
    {
      port: 0,
      hostname: "127.0.0.1",
      handler: async () => ({ status: 200, headers, body }),
    },
    execution.context
  )
  expect(listening.kind).toBe("success")
  try {
    // Bun buffers about 16 KiB of a stream before it gives up on its length.
    for (const size of [0, 1, 16_383, 16_384, 300_000]) {
      body = new Uint8Array(size).fill(97)
      for (const type of [undefined, "text/plain"]) {
        headers =
          type === undefined ? [] : [{ name: "Content-Type", value: type }]
        for (const method of ["GET", "HEAD"]) {
          const response = await fetch(`http://127.0.0.1:${port}/`, { method })
          const received = await response.arrayBuffer()
          expect({
            size,
            method,
            type: response.headers.get("content-type"),
            length: response.headers.get("content-length"),
            received: received.byteLength,
          }).toEqual({
            size,
            method,
            type: type ?? null,
            length: String(size),
            received: method === "GET" ? size : 0,
          })
        }
      }
    }
  } finally {
    await execution.close()
    await loader.shutdown()
  }
})
