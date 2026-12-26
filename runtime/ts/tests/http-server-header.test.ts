import { describe, expect, test } from "bun:test"
import { emptyResponse, header, requestHeaderValues } from "../src/http-server"

describe("http-server header validation (#1995)", () => {
  test("rejects non-token names and CTL/non-latin1 values while accepting HTAB", () => {
    for (const badName of ["", "bad name", "bad:name", "X\x01", "ヘッダ"]) {
      expect(() => emptyResponse(200, [header(badName, "ok")])).toThrow(
        TypeError
      )
    }
    for (const badValue of [
      "a\x00b",
      "a\x01b",
      "a\nb",
      "a\rb",
      "a\x7fb",
      "a\u0100b",
    ]) {
      expect(() => emptyResponse(200, [header("X-Test", badValue)])).toThrow(
        TypeError
      )
    }
    const ok = emptyResponse(200, [header("X-Test", "a\tb")])
    expect(ok.headers).toEqual([{ name: "x-test", value: "a\tb" }])
  })
})

test("request header lookup only folds ASCII letters", () => {
  const request = {
    method: "GET",
    url: "https://example.com/",
    headers: [header("X-Key", "one"), header("x-key", "two")],
    body: new Uint8Array(),
  }
  expect(requestHeaderValues("X-Key", request)).toEqual([])
  expect(requestHeaderValues("X-KEY", request)).toEqual(["one", "two"])
})
