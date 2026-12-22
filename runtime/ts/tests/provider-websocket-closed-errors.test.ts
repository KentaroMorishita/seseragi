import { describe, expect, test } from "bun:test"
import { createEffectExecution } from "../src/effect"
import { createProviderWebSocketClient } from "../src/provider-websocket"
import { createProviderWebSocketServer } from "../src/provider-websocket-server"

const makeClient = (failure: unknown) =>
  createProviderWebSocketClient({
    provider: "acme/ws#c",
    service: "std/websocket::WebSocketClient",
    entry: {
      connect: async () => ({ kind: "failure", failure }),
    },
  })

const makeServer = (failure: unknown) =>
  createProviderWebSocketServer({
    provider: "acme/ws-server#s",
    service: "std/websocket/server::WebSocketServer",
    entry: {
      listen: async () => ({ kind: "failure", failure }),
    },
  })

describe("provider-websocket & provider-websocket-server closed error validation (#1982)", () => {
  test("websocket client rejects extra, inherited, and accessor error fields", async () => {
    const ctx = createEffectExecution().context
    const options = {
      url: "ws://127.0.0.1/",
      protocols: [],
      receiveBuffer: { tag: "FailOnOverflow" as const, value: 16 },
    }
    const ok = await makeClient({
      tag: "WebSocketConnectionFailed",
      message: "refused",
    }).connect(options, ctx)
    expect(ok.kind).toBe("failure")

    await expect(
      makeClient({
        tag: "WebSocketConnectionFailed",
        message: "refused",
        extra: true,
      }).connect(options, ctx)
    ).rejects.toThrow()

    const inherited = Object.create({ tag: "WebSocketConnectionFailed" })
    inherited.message = "refused"
    await expect(makeClient(inherited).connect(options, ctx)).rejects.toThrow()

    let getterCalled = false
    const withGetter = {
      message: "refused",
      get tag() {
        getterCalled = true
        return "WebSocketConnectionFailed"
      },
    }
    await expect(makeClient(withGetter).connect(options, ctx)).rejects.toThrow()
    expect(getterCalled).toBe(false)
  })

  test("websocket server rejects extra, inherited, and accessor error fields", async () => {
    const ctx = createEffectExecution().context
    const options = {
      hostname: "127.0.0.1",
      port: 8080,
      path: "/ws",
      protocols: [],
      receiveBuffer: { tag: "FailOnOverflow" as const, value: 16 },
      handler: () => {
        throw new Error("unused")
      },
    }
    const ok = await makeServer({
      tag: "WebSocketConnectionFailed",
      message: "refused",
    }).listen(options, ctx)
    expect(ok.kind).toBe("failure")

    await expect(
      makeServer({
        tag: "WebSocketConnectionFailed",
        message: "refused",
        extra: 1,
      }).listen(options, ctx)
    ).rejects.toThrow()

    const inherited = Object.create({ tag: "WebSocketConnectionFailed" })
    inherited.message = "refused"
    await expect(makeServer(inherited).listen(options, ctx)).rejects.toThrow()
  })
})
