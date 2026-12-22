import { describe, expect, test } from "bun:test"
import { fromUint8Array } from "../src/bytes"
import { Just } from "../src/sum"
import { fromBytes } from "../src/web-file"

describe("web-file validMimeType", () => {
  const empty = fromUint8Array(new Uint8Array())

  test("rejects CRLF, non-OWS whitespace, and control chars in quoted params", () => {
    for (const bad of [
      "text/plain\r\n; charset=utf-8",
      "text/plain;\n charset=utf-8",
      "text/plain\v; charset=utf-8",
      "text/plain\u00a0; charset=utf-8",
      'text/plain; name="a\x00b"',
      'text/plain; name="a\x01b"',
      'text/plain; name="a\x1fb"',
      'text/plain; name="a\x7fb"',
    ]) {
      expect(fromBytes(Just(bad), empty)).toEqual({
        tag: "Left",
        value: { tag: "InvalidBlobMimeType", value: bad },
      })
    }
  })

  test("accepts valid MIME types with OWS and HTAB", () => {
    for (const ok of [
      "text/plain",
      "text/plain; charset=utf-8",
      "text/plain\t;\tcharset=utf-8",
      'text/plain; name="a\tb"',
    ]) {
      expect(fromBytes(Just(ok), empty).tag).toBe("Right")
    }
  })
})
