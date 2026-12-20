import { describe, expect, test } from "bun:test"
import { createEffectExecution } from "../src/effect"
import { createProviderHttpClient } from "../src/provider-http-client"
import { createProviderHttpServer } from "../src/provider-http-server"

const makeServer = (failure: unknown) =>
  createProviderHttpServer({
    provider: "acme/http-server#s",
    service: "std/http/server::HttpServer",
    entry: {
      listen: async () => ({ kind: "failure", failure }),
    },
  })

const makeClient = (failure: unknown) =>
  createProviderHttpClient({
    provider: "acme/http-client#c",
    service: "std/http::HttpClient",
    entry: {
      send: async () => ({ kind: "failure", failure }),
    },
  })

describe("provider-http-server & provider-http-client closed error validation (#1979)", () => {
  test("http server rejects extra, inherited, and accessor error fields", async () => {
    const ctx = createEffectExecution().context
    const options = {
      hostname: "127.0.0.1",
      port: 8080,
      handler: () => {
        throw new Error("unused")
      },
    }
    const ok = await makeServer({
      tag: "HttpServerUnavailable",
      message: "offline",
    }).listen(options, ctx)
    expect(ok.kind).toBe("failure")

    await expect(
      makeServer({
        tag: "HttpServerUnavailable",
        message: "offline",
        extra: true,
      }).listen(options, ctx)
    ).rejects.toThrow()

    const inherited = Object.create({ tag: "HttpServerUnavailable" })
    inherited.message = "offline"
    await expect(makeServer(inherited).listen(options, ctx)).rejects.toThrow()

    let getterCalled = false
    const withGetter = {
      message: "offline",
      get tag() {
        getterCalled = true
        return "HttpServerUnavailable"
      },
    }
    await expect(makeServer(withGetter).listen(options, ctx)).rejects.toThrow()
    expect(getterCalled).toBe(false)
  })

  test("http client does not invoke accessor tag getter on error decode", async () => {
    const ctx = createEffectExecution().context
    let getterCalled = false
    const withGetter = {
      get tag() {
        getterCalled = true
        return "HttpClientUnavailable"
      },
    }
    await expect(
      makeClient(withGetter).send(
        {
          method: { tag: "GET" },
          url: "http://127.0.0.1/",
          headers: [],
          body: new Uint8Array(0),
          timeoutMilliseconds: 0,
          followRedirects: false,
          maxRedirects: 0,
          maxResponseBodyBytes: 1024,
        },
        ctx
      )
    ).rejects.toThrow()
    expect(getterCalled).toBe(false)
  })
})
