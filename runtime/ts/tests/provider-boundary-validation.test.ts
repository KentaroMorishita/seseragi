import { describe, expect, test } from "bun:test"
import { invokeForeignPure } from "../src/foreign"
import {
  decodeProviderValue,
  encodeProviderValue,
  ProviderCodecRegistry,
} from "../src/provider"

describe("provider.ts boundary validation (#1969)", () => {
  test("projectRecord defines __proto__ as an own data property without mutating prototype", () => {
    const input = Object.defineProperty({}, "__proto__", {
      value: 7,
      enumerable: true,
    })
    const schema = {
      kind: "record" as const,
      fields: [
        { name: "__proto__", type: { kind: "primitive" as const, name: "int" as const } },
      ],
    }
    const decoded = decodeProviderValue(
      schema,
      input,
      new ProviderCodecRegistry()
    ) as Record<string, unknown>
    expect(Object.hasOwn(decoded, "__proto__")).toBe(true)
    expect(Object.getOwnPropertyDescriptor(decoded, "__proto__")?.value).toBe(7)
    expect(Object.getPrototypeOf(decoded)).toBe(Object.prototype)

    const encoded = encodeProviderValue(
      schema,
      input,
      new ProviderCodecRegistry()
    ) as Record<string, unknown>
    expect(Object.hasOwn(encoded, "__proto__")).toBe(true)
    expect(Object.getOwnPropertyDescriptor(encoded, "__proto__")?.value).toBe(7)
  })

  test("named codec decode returning undefined is rejected", () => {
    const codecs = new ProviderCodecRegistry([
      {
        identity: "acme/x::T",
        encode: (value) => value,
        decode: () => undefined,
      },
    ])
    expect(() =>
      decodeProviderValue({ kind: "named", identity: "acme/x::T" }, 1, codecs)
    ).toThrow(TypeError)
  })

  test("ProviderCodecRegistry rejects empty, untrimmed, and control-character identities", () => {
    for (const identity of ["", "   ", " acme/x::T", "acme/x::T ", "acme/x::T\n"]) {
      expect(
        () =>
          new ProviderCodecRegistry([
            { identity, encode: (value) => value, decode: (value) => value },
          ])
      ).toThrow(TypeError)
    }
  })

  test("ProviderCodecRegistry rejects non-object entries, non-string identities, and non-function encode/decode", () => {
    for (const bad of [
      null,
      { identity: 123, encode: (v: unknown) => v, decode: (v: unknown) => v },
      { identity: "acme/x::T", encode: "nope", decode: (v: unknown) => v },
      { identity: "acme/x::T", encode: (v: unknown) => v, decode: null },
    ]) {
      expect(() => new ProviderCodecRegistry([bad as never])).toThrow(TypeError)
    }
  })

  test("foreign.ts convertValue keeps __proto__ as an own property on records", () => {
    const payload = Object.defineProperty({}, "__proto__", {
      value: { polluted: 1 },
      enumerable: true,
    })
    const result = invokeForeignPure<Record<string, unknown>>(
      { get: () => payload },
      "get",
      "function",
      [],
      [],
      { record: { ["__proto__"]: "js-unknown" } }
    )
    expect(Object.hasOwn(result, "__proto__")).toBe(true)
    expect(Object.getOwnPropertyDescriptor(result, "__proto__")?.value).toEqual(
      { polluted: 1 }
    )
    expect(Object.getPrototypeOf(result)).toBe(Object.prototype)
  })
})
