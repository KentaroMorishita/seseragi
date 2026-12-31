import { describe, expect, test } from "bun:test"
import * as json from "../src/json"

describe("JSON parse and stringify fast paths", () => {
  test("preserves keys and values cut from large JSON inputs", () => {
    const pad = " ".repeat(65536)
    for (const length of [16, 256, 257]) {
      const part = `\uFEFF${"a".repeat(length - 3)}🙂`
      for (const raw of [
        part,
        `\\n${part}`,
        `${part}\\n`,
        `${part}\\n${part}`,
      ]) {
        const quoted = `"${raw}"`
        const parsed = json.parse(`${pad}{${quoted}:${quoted}}${pad}`)
        expect(parsed.tag).toBe("Right")
        if (parsed.tag === "Right") {
          expect(json.stringify(parsed.value)).toBe(`{${quoted}:${quoted}}`)
        }
      }
      expect(json.parse(`{"${part}a":0,"${part}\\u0061":1}`)).toEqual({
        tag: "Left",
        value: json.DuplicateJsonField({ path: [], field: `${part}a` }),
      })
    }
  })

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

  test("preserves integer fast-path normalization and large numbers", () => {
    const parsed = json.parse(
      "[-0, 0, 1000, -99999999999999, 9007199254740993, 1.2500]"
    )
    expect(parsed.tag).toBe("Right")
    if (parsed.tag !== "Right") return
    expect(json.stringify(parsed.value)).toBe(
      "[0,0,1000,-99999999999999,9007199254740993,1.25]"
    )
  })

  test("preserves strict object, record, and derived ADT error precedence", () => {
    const mustParse = (source: string): json.Json => {
      const parsed = json.parse(source)
      if (parsed.tag !== "Right") throw new Error("expected valid JSON")
      return parsed.value
    }

    const structDecode = json.derivedStructJsonDecode<{ a: number; b: number }>(
      ["a", "b"],
      [() => json.intJsonDecode, () => json.intJsonDecode]
    )
    // Equal field count with a bad value + unknown field must report UnknownJsonField first.
    expect(structDecode.decodeJson(mustParse('{"a":"bad","extra":1}'))).toEqual(
      {
        tag: "Left",
        value: { path: [], kind: json.UnknownJsonField("extra") },
      }
    )
    expect(structDecode.decodeJson(mustParse('{"a":1}'))).toEqual({
      tag: "Left",
      value: { path: [], kind: json.MissingJsonField("b") },
    })
    // Invalid earlier field + missing later field without unknown fields must report earlier field error.
    expect(structDecode.decodeJson(mustParse('{"a":"bad"}'))).toEqual({
      tag: "Left",
      value: {
        path: [json.JsonField("a")],
        kind: json.ExpectedJsonType("number"),
      },
    })

    const recDecoder = json.record([
      ["a", json.intJsonDecode.decodeJson],
      ["b", json.intJsonDecode.decodeJson],
    ])
    expect(recDecoder(mustParse('{"a":"bad","extra":1}'))).toEqual({
      tag: "Left",
      value: { path: [], kind: json.UnknownJsonField("extra") },
    })
    expect(recDecoder(mustParse('{"a":"bad"}'))).toEqual({
      tag: "Left",
      value: {
        path: [json.JsonField("a")],
        kind: json.ExpectedJsonType("number"),
      },
    })

    const optRecDecode = json.recordJsonDecode<{
      a: number
      __proto__?: number
    }>(
      ["a", "__proto__"],
      [false, true],
      json.intJsonDecode,
      json.intJsonDecode
    )
    const protoOk = optRecDecode.decodeJson(mustParse('{"a":1,"__proto__":2}'))
    expect(protoOk.tag).toBe("Right")
    if (protoOk.tag === "Right") {
      expect(Object.hasOwn(protoOk.value, "__proto__")).toBe(true)
      expect(
        Object.getOwnPropertyDescriptor(protoOk.value, "__proto__")?.value
      ).toBe(2)
    }
    expect(optRecDecode.decodeJson(mustParse('{"a":1,"extra":2}'))).toEqual({
      tag: "Left",
      value: { path: [], kind: json.UnknownJsonField("extra") },
    })

    const adtDecode = json.derivedAdtJsonDecode<
      { tag: "Ready"; value: number } | { tag: "Pending" }
    >([
      ["Ready", () => json.intJsonDecode],
      ["Pending", undefined],
    ])
    expect(
      adtDecode.decodeJson(mustParse('{"tag":"Pending","extra":1}'))
    ).toEqual({
      tag: "Left",
      value: { path: [], kind: json.UnknownJsonField("extra") },
    })
    expect(
      adtDecode.decodeJson(mustParse('{"tag":"Ready","extra":1}'))
    ).toEqual({
      tag: "Left",
      value: { path: [], kind: json.UnknownJsonField("extra") },
    })
    expect(adtDecode.decodeJson(mustParse('{"tag":"Ready"}'))).toEqual({
      tag: "Left",
      value: { path: [], kind: json.MissingJsonField("value") },
    })
  })
})
