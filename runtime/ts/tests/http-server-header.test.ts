import { describe, expect, test } from "bun:test"
import { emptyResponse, header } from "../src/http-server"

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
