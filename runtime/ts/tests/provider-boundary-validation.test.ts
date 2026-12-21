import { describe, expect, test } from "bun:test"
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
    expect(Object.prototype.hasOwnProperty.call(decoded, "__proto__")).toBe(true)
    expect(Object.getOwnPropertyDescriptor(decoded, "__proto__")?.value).toBe(7)
    expect(Object.getPrototypeOf(decoded)).toBe(Object.prototype)

    const encoded = encodeProviderValue(
      schema,
      input,
      new ProviderCodecRegistry()
    ) as Record<string, unknown>
    expect(Object.prototype.hasOwnProperty.call(encoded, "__proto__")).toBe(true)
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
})
