import { describe, expect, test } from "bun:test"
import { appendBytes, empty, InvalidMultipartMimeType } from "../src/multipart"
import { Just, Nothing } from "../src/sum"

describe("multipart MIME type validation (#1997)", () => {
  test("rejects CRLF around parameter separators and CTL chars inside quoted values", () => {
    const base = empty(undefined)
    for (const bad of [
      "text/plain\r\n; charset=utf-8",
      "text/plain;\r\ncharset=utf-8",
      "text/plain\n; charset=utf-8",
      'text/plain; name="bad\x01value"',
      'text/plain; name="bad\x7fvalue"',
    ]) {
      expect(
        appendBytes("file", Nothing, Just(bad), new Uint8Array(), base)
      ).toEqual({
        tag: "Left",
        value: InvalidMultipartMimeType(bad),
      })
    }

    const ok = appendBytes(
      "file",
      Nothing,
      Just('text/plain;\tcharset="utf-8"'),
      new Uint8Array(),
      base
    )
    expect(ok.tag).toBe("Right")
  })
})
