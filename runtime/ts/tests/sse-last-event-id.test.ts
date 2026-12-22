import { describe, expect, test } from "bun:test"
import { get, type HttpUrl, request } from "../src/http-client"
import { InvalidSseEventId, withLastEventId } from "../src/sse"

describe("sse.withLastEventId (#1991)", () => {
  test("returns Left(InvalidSseEventId) when control chars are rejected by header validation", () => {
    const req = request(get, "https://example.com/events" as HttpUrl)

    for (const bad of ["bad\x01id", "bad\x7fid", "bad\r\nid", "bad\0id"]) {
      expect(withLastEventId(bad, req)).toEqual({
        tag: "Left",
        value: InvalidSseEventId(bad),
      })
    }

    const ok = withLastEventId("evt-42", req)
    expect(ok.tag).toBe("Right")
  })
})
