import { expect, test } from "bun:test"
import * as http from "node:http"
import type { AddressInfo } from "node:net"
import {
  absoluteFormRequestTarget,
  originFormRequestTarget,
} from "../../providers/http-request-url"
import { createBunHttp1Exchange } from "../../providers/http1-stream"
import { requestQuery, requestUrl } from "../src/http-server"

test("request target helpers preserve an empty trailing question mark", () => {
  expect(originFormRequestTarget(new URL("http://127.0.0.1:8080/q?"))).toBe(
    "/q?"
  )
  expect(originFormRequestTarget(new URL("http://127.0.0.1:8080/q"))).toBe("/q")
  expect(originFormRequestTarget(new URL("http://127.0.0.1:8080/q?a=1"))).toBe(
    "/q?a=1"
  )
  expect(originFormRequestTarget(new URL("http://127.0.0.1:8080/?"))).toBe("/?")
  expect(
    originFormRequestTarget(new URL("http://127.0.0.1:8080/q?#frag"))
  ).toBe("/q?")
  expect(absoluteFormRequestTarget(new URL("http://127.0.0.1:8080/q?"))).toBe(
    "http://127.0.0.1:8080/q?"
  )
  expect(absoluteFormRequestTarget(new URL("http://127.0.0.1:8080/q"))).toBe(
    "http://127.0.0.1:8080/q"
  )
})

test("HTTP/1 client preserves empty query on the wire and requestQuery returns Just empty string", async () => {
  let receivedTarget = ""
  const server = http.createServer((req, res) => {
    receivedTarget = req.url ?? ""
    res.writeHead(200, { "content-type": "text/plain" })
    res.end("ok")
  })
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve))
  try {
    const port = (server.address() as AddressInfo).port
    const targetUrl = `http://127.0.0.1:${port}/q?`
    await new Promise<void>((resolve, reject) => {
      const sub = createBunHttp1Exchange(
        { method: "GET", url: targetUrl, headers: [] },
        {
          next: () => {},
          failure: (err) => reject(err),
          defect: (err) => reject(err),
          complete: () => resolve(),
        },
        {
          pull: async () => ({ done: true as const }),
          cancel: async () => {},
        }
      )
      sub.demand(16)
    })
    expect(receivedTarget).toBe("/q?")
    const serverReq = {
      url: targetUrl,
      method: "GET",
      headers: [],
      body: { kind: "empty" as const },
    }
    expect(requestUrl(serverReq as never)).toBe(targetUrl)
    expect(requestQuery(serverReq as never)).toEqual({ tag: "Just", value: "" })
  } finally {
    await new Promise<void>((resolve, reject) =>
      server.close((err) => (err ? reject(err) : resolve()))
    )
  }
})
