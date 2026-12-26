import { afterEach, expect, spyOn, test } from "bun:test"
import { connect, createServer } from "node:net"
import { createBunHttpServerProvider } from "../../providers/bun/http-server"
import { absoluteRequestUrl } from "../../providers/http-request-url"
import { createNodeHttpServerProvider } from "../../providers/node/http-server"
import { createEffectExecution } from "../src/effect"
import { createProviderHttpServer } from "../src/provider-http-server"
import { ProviderPackageLoader } from "../src/provider-package"

type Handler = Parameters<
  ReturnType<typeof createProviderHttpServer>["listen"]
>[0]["handler"]

const closing: Array<() => Promise<unknown>> = []

afterEach(async () => {
  for (const close of closing.splice(0)) await close()
})

test("a request URL comes from the target and the Host header", () => {
  for (const [target, host, url] of [
    ["/a?q", "x:81", "http://x:81/a?q"],
    ["/a", null, "http://localhost/a"],
    ["/a", undefined, "http://localhost/a"],
    ["//other/a", "x", "http://x//other/a"],
    ["*", "x", "http://x/*"],
    ["http://y/a", "x", "http://y/a"],
    ["/a", "", undefined],
    ["/a", "x/y", undefined],
    ["/a", "user@x", undefined],
    ["/a", "x y", undefined],
    ["/a", "x:99999", undefined],
  ] as const) {
    expect(absoluteRequestUrl(target, host)).toBe(url)
  }
})

test.each(["bun", "node"] as const)(
  "%s refuses a host that names no server",
  async (target) => {
    const urls: string[] = []
    const port = await serve(target, async (request) => {
      urls.push(request.url)
      return { status: 200, headers: [], body: new Uint8Array() }
    })
    expect(await exchange(port, "GET /a HTTP/1.0\r\n\r\n")).toStartWith(
      "HTTP/1.1 200 "
    )
    expect(urls).toEqual(["http://localhost/a"])
    for (const host of ["", "x/y", "user@x", "x:99999"]) {
      const response = await exchange(
        port,
        `GET /a HTTP/1.1\r\nHost: ${host}\r\n\r\n`
      )
      expect(response).toStartWith("HTTP/1.1 400 ")
      expect(response).toEndWith("\r\n\r\n")
    }
    expect(urls).toHaveLength(1)
  }
)

test("Bun keeps the details of a defect out of the response", async () => {
  const errors = spyOn(console, "error").mockImplementation(() => undefined)
  try {
    const port = await serve("bun", async () => {
      throw new Error("a detail")
    })
    const response = await exchange(port, "GET /a HTTP/1.1\r\nHost: x\r\n\r\n")
    expect(response).toStartWith("HTTP/1.1 500 ")
    expect(response).toEndWith("\r\n\r\n")
    expect(String(errors.mock.calls[0]?.[0])).toContain("a detail")
  } finally {
    errors.mockRestore()
  }
})

async function serve(
  target: "bun" | "node",
  handler: Handler
): Promise<number> {
  const port = await freePort()
  const process = `${target}-process` as const
  const name = `seseragi/runtime-${target}#http-server`
  const provider =
    target === "bun"
      ? createBunHttpServerProvider()
      : createNodeHttpServerProvider()
  const loader = new ProviderPackageLoader(process, [
    {
      provider: name,
      service: "std/http/server::HttpServer",
      target: process,
      module: `test:${target}-http-server`,
      exportName: "default",
      importModule: async () => ({ default: provider }),
    },
  ])
  const server = createProviderHttpServer(await loader.load(name))
  const execution = createEffectExecution()
  const listening = await server.listen(
    { port, hostname: "127.0.0.1", handler },
    execution.context
  )
  expect(listening.kind).toBe("success")
  closing.push(async () => {
    await execution.cancel()
    await loader.shutdown()
  })
  return port
}

function freePort(): Promise<number> {
  return new Promise((resolve, reject) => {
    const server = createServer()
    server.on("error", reject)
    server.listen(0, "127.0.0.1", () => {
      const address = server.address()
      server.close(() =>
        typeof address === "object" && address !== null
          ? resolve(address.port)
          : reject(new Error("no port"))
      )
    })
  })
}

function exchange(port: number, request: string): Promise<string> {
  return new Promise((resolve, reject) => {
    let received = ""
    const socket = connect(port, "127.0.0.1", () => socket.write(request))
    socket.setTimeout(2_000, () => reject(new Error("no response")))
    socket.on("error", reject)
    socket.on("data", (data) => {
      received += data
      if (received.includes("\r\n\r\n")) {
        socket.destroy()
        resolve(received)
      }
    })
  })
}
