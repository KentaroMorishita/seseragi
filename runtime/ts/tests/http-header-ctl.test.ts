import { describe, expect, test } from "bun:test"
import { appendHeader, emptyHeaders } from "../src/http-client"

describe("http-client header CTL validation (#1993)", () => {
  test("rejects CTL chars except HTAB and accepts HTAB", () => {
    for (const bad of [
      "a\x00b",
      "a\x01b",
      "a\x08b",
      "a\nb",
      "a\rb",
      "a\x1fb",
      "a\x7fb",
    ]) {
      const result = appendHeader("X-Test", bad, emptyHeaders)
      expect(result.tag).toBe("Left")
      if (result.tag === "Left") {
        expect(result.value).toEqual({
          tag: "InvalidHeaderValue",
          value: { name: "x-test", offset: 1 },
        })
      }
    }
    const ok = appendHeader("X-Test", "a\tb", emptyHeaders)
    expect(ok.tag).toBe("Right")
  })
})
