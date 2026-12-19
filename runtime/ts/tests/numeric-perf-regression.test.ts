import { describe, expect, test } from "bun:test"
import * as BigIntMod from "../src/big-int"
import * as Float from "../src/float"
import * as Int from "../src/int"

describe("Int, BigInt, and Float numeric edge cases", () => {
  test("Int divide, remainder, checked, saturating, and power match BigInt semantics at safe boundaries", () => {
    // 9007199254740989 / 3 rounds UP in binary64 (Math.trunc would give 3002399751580330).
    expect(Int.divide(9007199254740989, 3)).toBe(3002399751580329)
    expect(Int.remainder(9007199254740989, 3)).toBe(2)
    expect(Int.divide(-9007199254740989, 3)).toBe(-3002399751580329)
    expect(Int.remainder(-9007199254740989, 3)).toBe(-2)
    expect(Int.divide(Int.MIN_INT, -1)).toBe(Int.MAX_INT)
    expect(Object.is(Int.divide(1, -2), 0)).toBe(true)
    expect(Object.is(Int.remainder(-4, 2), 0)).toBe(true)

    expect(Int.checkedDivide(3, 9007199254740989)).toEqual({
      tag: "Right",
      value: 3002399751580329,
    })
    expect(Int.checkedRemainder(3, -9007199254740989)).toEqual({
      tag: "Right",
      value: -2,
    })

    expect(Int.checkedAdd(1, Int.MAX_INT)).toEqual({ tag: "Nothing" })
    expect(Int.checkedAdd(-1, Int.MIN_INT)).toEqual({ tag: "Nothing" })
    expect(Int.checkedSubtract(1, Int.MIN_INT)).toEqual({ tag: "Nothing" })
    expect(Int.checkedMultiply(3, 3002399751580330)).toEqual({
      tag: "Just",
      value: 9007199254740990,
    })
    expect(Int.checkedMultiply(3, 3002399751580331)).toEqual({ tag: "Nothing" })
    const negZeroMul = Int.checkedMultiply(0, -1)
    expect(negZeroMul.tag === "Just" && Object.is(negZeroMul.value, 0)).toBe(
      true
    )

    expect(Int.saturatingAdd(1, Int.MAX_INT)).toBe(Int.MAX_INT)
    expect(Int.saturatingAdd(-1, Int.MIN_INT)).toBe(Int.MIN_INT)
    expect(Int.saturatingSubtract(1, Int.MIN_INT)).toBe(Int.MIN_INT)
    expect(Int.saturatingMultiply(Int.MAX_INT, Int.MAX_INT)).toBe(Int.MAX_INT)
    expect(Int.saturatingMultiply(Int.MAX_INT, Int.MIN_INT)).toBe(Int.MIN_INT)
    expect(Object.is(Int.saturatingMultiply(0, Int.MIN_INT), 0)).toBe(true)

    expect(Int.checkedPower(52, 2)).toEqual({
      tag: "Right",
      value: 4503599627370496,
    })
    expect(Int.checkedPower(53, 2)).toEqual({
      tag: "Left",
      value: Int.IntPowerOverflow,
    })
    expect(Int.saturatingPower(53, -2)).toEqual({
      tag: "Right",
      value: Int.MIN_INT,
    })
    expect(Int.saturatingPower(54, -2)).toEqual({
      tag: "Right",
      value: Int.MAX_INT,
    })
  })

  test("Int parse preserves boundary values, overflow precedence, and error offsets", () => {
    expect(Int.parse("9007199254740991")).toEqual({
      tag: "Right",
      value: Int.MAX_INT,
    })
    expect(Int.parse("-9007199254740991")).toEqual({
      tag: "Right",
      value: Int.MIN_INT,
    })
    expect(Int.parse("9007199254740992")).toEqual({
      tag: "Left",
      value: Int.IntOutsideRange,
    })
    expect(Int.parse("-9007199254740992")).toEqual({
      tag: "Left",
      value: Int.IntOutsideRange,
    })
    expect(Int.parse("9999999999999999999x")).toEqual({
      tag: "Left",
      value: Int.IntOutsideRange,
    })
    const negZero = Int.parse("-0")
    expect(negZero.tag === "Right" && Object.is(negZero.value, 0)).toBe(true)
    expect(Int.parse("12あ")).toEqual({
      tag: "Left",
      value: Int.InvalidIntDigit({ offset: 2, radix: 10 }),
    })
  })

  test("BigInt parse handles long decimal, power-of-two, and general radixes", () => {
    expect(BigIntMod.parse("+123456789012345678901234567890")).toEqual({
      tag: "Right",
      value: 123456789012345678901234567890n as BigIntMod.BigInt,
    })
    expect(BigIntMod.parseRadix(10, "+00000000000000000000")).toEqual({
      tag: "Right",
      value: 0n as BigIntMod.BigInt,
    })
    expect(
      BigIntMod.parseRadix(16, "-deadbeefcafebabe0123456789abcdef")
    ).toEqual({
      tag: "Right",
      value: -0xdeadbeefcafebabe0123456789abcdefn as BigIntMod.BigInt,
    })
    expect(BigIntMod.parseRadix(8, "+77777777777777777777777")).toEqual({
      tag: "Right",
      value: 0o77777777777777777777777n as BigIntMod.BigInt,
    })
    expect(
      BigIntMod.parseRadix(2, "-10101010101010101010101010101010101010101010101010101010")
    ).toEqual({
      tag: "Right",
      value:
        -0b10101010101010101010101010101010101010101010101010101010n as BigIntMod.BigInt,
    })
    const base36 = BigIntMod.parseRadix(36, "-zzzzzzzzzzzzzzzzzzzzzz")
    expect(base36).toEqual({
      tag: "Right",
      value: -(36n ** 22n - 1n) as BigIntMod.BigInt,
    })
    expect(BigIntMod.parseRadix(36, "zzzzzzzzzzzzzzzzzzzzzz!")).toEqual({
      tag: "Left",
      value: BigIntMod.InvalidBigIntDigit({ offset: 22, radix: 36 }),
    })
  })

  test("Float parse locates the first wrong byte of a special value", () => {
    for (const [spelling, value] of [
      ["NaN", Number.NaN],
      ["Infinity", Number.POSITIVE_INFINITY],
      ["-Infinity", Number.NEGATIVE_INFINITY],
    ] as const) {
      expect(Float.parse(spelling)).toEqual({ tag: "Right", value })
      for (let i = 1; i <= spelling.length; i += 1) {
        const prefix = spelling.slice(0, i)
        const failure = {
          tag: "Left",
          value: Float.InvalidFloat({ offset: i }),
        }
        if (i < spelling.length) expect(Float.parse(prefix)).toEqual(failure)
        expect(Float.parse(`${prefix}🙂`)).toEqual(failure)
      }
    }
    for (const [text, offset] of [
      ["nan", 0],
      ["NAN", 1],
      ["InfinitY", 7],
      ["+Infinity", 1],
      ["-NaN", 1],
    ] as const) {
      expect(Float.parse(text)).toEqual({
        tag: "Left",
        value: Float.InvalidFloat({ offset }),
      })
    }
  })

  test("Float parse error offsets and clampNumber signed-zero semantics", () => {
    expect(Float.parse("12.34あ")).toEqual({
      tag: "Left",
      value: Float.InvalidFloat({ offset: 5 }),
    })
    expect(Float.parse("1e+")).toEqual({
      tag: "Left",
      value: Float.InvalidFloat({ offset: 3 }),
    })
    expect(Float.parse(".e5")).toEqual({
      tag: "Left",
      value: Float.InvalidFloat({ offset: 0 }),
    })
    expect(Float.parse("1.")).toEqual({
      tag: "Left",
      value: Float.InvalidFloat({ offset: 2 }),
    })
    expect(Float.parse("-01.5")).toEqual({
      tag: "Left",
      value: Float.InvalidFloat({ offset: 2 }),
    })

    expect(Float.clampNumber(0, -0, 0)).toEqual({ tag: "Nothing" })
    const c1 = Float.clampNumber(-0, 0, -0)
    expect(c1.tag === "Just" && Object.is(c1.value, -0)).toBe(true)
    const c2 = Float.clampNumber(0, 0, -0)
    expect(c2.tag === "Just" && Object.is(c2.value, 0)).toBe(true)
    const c3 = Float.clampNumber(-0, -0, 0)
    expect(c3.tag === "Just" && Object.is(c3.value, -0)).toBe(true)
  })
})
