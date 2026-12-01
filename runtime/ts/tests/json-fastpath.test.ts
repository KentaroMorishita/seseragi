import { describe, expect, test } from "bun:test"
import * as json from "../src/json"

describe("JSON parse and stringify fast paths", () => {
  test("roundtrips nested objects, arrays, numbers, escapes, and astral scalars", () => {
    const sample =
      '{"id":42,"neg":-0.5e+2,"name":"a\\n\\"b\\"\\\\\\u0001👍","empty":"","arr":[],"obj":{},"nested":[true,false,null,[1,2]]}'
    const parsed = json.parse(sample)
    expect(parsed.tag).toBe("Right")
    if (parsed.tag !== "Right") return
    expect(json.stringify(parsed.value)).toBe(
      '{"id":42,"neg":-50,"name":"a\\n\\"b\\"\\\\\\u0001👍","empty":"","arr":[],"obj":{},"nested":[true,false,null,[1,2]]}'
    )
  })

  test("preserves duplicate field paths and syntax error byte offsets", () => {
    const dup = json.parse('{"a":[{"b":1,"b":2}]}')
    expect(dup).toEqual({
      tag: "Left",
      value: json.DuplicateJsonField({
        path: [json.JsonField("a"), json.JsonIndex(0)],
        field: "b",
      }),
    })

    const leadingZero = json.parse("01")
    expect(leadingZero).toEqual({
      tag: "Left",
      value: json.InvalidJsonSyntax({
        offset: 1,
        message: "leading zero in JSON number",
      }),
    })

    const badEscape = json.parse('"👍\\u123g"')
    expect(badEscape).toEqual({
      tag: "Left",
      value: json.InvalidJsonSyntax({
        offset: 5,
        message: "invalid Unicode escape",
      }),
    })

    const unpairedHigh = json.parse('"\ud800"')
    expect(unpairedHigh.tag).toBe("Left")
    expect(() => json.stringify(json.JsonString("\ud800"))).toThrow(
      "JsonString contains an unpaired surrogate"
    )
    expect(() => json.stringify(json.JsonString("\udc00"))).toThrow(
      "JsonString contains an unpaired surrogate"
    )
  })
})
