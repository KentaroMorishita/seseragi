import type { Unit } from "./effect"
import type { Eq } from "./equality"
import type { Hash } from "./hash"
import { activeIndexSeed, bigIntWords, seededWords } from "./index-seed"
import { assertInt, MAX_INT, MIN_INT } from "./int"
import type { Ord } from "./sequence"
import { type Either, Equal, Greater, Left, Less, Right } from "./sum"

declare const bigIntBrand: unique symbol

/** Runtime representation of Seseragi's opaque arbitrary-precision integer. */
export type BigInt = bigint & { readonly [bigIntBrand]: true }

export type BigIntParseError =
  | Readonly<{ readonly tag: "EmptyBigInt" }>
  | Readonly<{ readonly tag: "InvalidBigIntRadix"; readonly value: number }>
  | Readonly<{
      readonly tag: "InvalidBigIntDigit"
      readonly value: Readonly<{
        readonly offset: number
        readonly radix: number
      }>
    }>

export type BigIntDivisionError = Readonly<{
  readonly tag: "BigIntDivisionByZero"
}>

export type BigIntPowerError = Readonly<{
  readonly tag: "NegativeBigIntExponent"
  readonly value: number
}>

export type BigIntConversionError = Readonly<{
  readonly tag: "BigIntOutsideIntRange"
}>

const asBigInt = (value: bigint): BigInt => value as BigInt
const MIN_INT_BIGINT = /* @__PURE__ */ globalThis.BigInt(MIN_INT)
const MAX_INT_BIGINT = /* @__PURE__ */ globalThis.BigInt(MAX_INT)

export const EmptyBigInt: BigIntParseError = /* @__PURE__ */ Object.freeze({
  tag: "EmptyBigInt",
})

export const InvalidBigIntRadix = (value: number): BigIntParseError => ({
  tag: "InvalidBigIntRadix",
  value,
})

export const InvalidBigIntDigit = (
  value: Readonly<{ readonly offset: number; readonly radix: number }>
): BigIntParseError => ({ tag: "InvalidBigIntDigit", value })

export const BigIntDivisionByZero: BigIntDivisionError =
  /* @__PURE__ */ Object.freeze({
    tag: "BigIntDivisionByZero",
  })

export const NegativeBigIntExponent = (value: number): BigIntPowerError => ({
  tag: "NegativeBigIntExponent",
  value,
})

export const BigIntOutsideIntRange: BigIntConversionError =
  /* @__PURE__ */ Object.freeze({
    tag: "BigIntOutsideIntRange",
  })

export function parse(text: string): Either<BigIntParseError, BigInt> {
  return parseInteger(10, text, true)
}

export function parseRadix(
  radix: number,
  text: string
): Either<BigIntParseError, BigInt> {
  return parseInteger(radix, text, false)
}

export function format(value: BigInt): string {
  return value.toString(10)
}

export function formatRadix(
  radix: number,
  value: BigInt
): Either<BigIntParseError, string> {
  if (!validRadix(radix)) return Left(InvalidBigIntRadix(radix))
  return Right(value.toString(radix))
}

export function fromInt(value: number): BigInt {
  return asBigInt(globalThis.BigInt(assertInt(value)))
}

export function toInt(value: BigInt): Either<BigIntConversionError, number> {
  if (value < MIN_INT_BIGINT || value > MAX_INT_BIGINT) {
    return Left(BigIntOutsideIntRange)
  }
  return Right(Number(value))
}

export function add(left: BigInt, right: BigInt): BigInt {
  return asBigInt(left + right)
}

export function subtract(left: BigInt, right: BigInt): BigInt {
  return asBigInt(left - right)
}

export function multiply(left: BigInt, right: BigInt): BigInt {
  return asBigInt(left * right)
}

export function divide(left: BigInt, right: BigInt): BigInt {
  if (right === 0n) {
    throw new RangeError("Seseragi BigInt division by zero")
  }
  return asBigInt(left / right)
}

export function remainder(left: BigInt, right: BigInt): BigInt {
  if (right === 0n) {
    throw new RangeError("Seseragi BigInt remainder by zero")
  }
  return asBigInt(left % right)
}

export function power(base: BigInt, exponent: number): BigInt {
  assertInt(exponent)
  if (exponent < 0) {
    throw new RangeError("Seseragi BigInt negative exponent")
  }
  return exactPower(base, exponent)
}

export function checkedDivide(
  divisor: BigInt,
  dividend: BigInt
): Either<BigIntDivisionError, BigInt> {
  return divisor === 0n
    ? Left(BigIntDivisionByZero)
    : Right(asBigInt(dividend / divisor))
}

export function checkedRemainder(
  divisor: BigInt,
  dividend: BigInt
): Either<BigIntDivisionError, BigInt> {
  return divisor === 0n
    ? Left(BigIntDivisionByZero)
    : Right(asBigInt(dividend % divisor))
}

export function checkedPower(
  exponent: number,
  base: BigInt
): Either<BigIntPowerError, BigInt> {
  assertInt(exponent)
  return exponent < 0
    ? Left(NegativeBigIntExponent(exponent))
    : Right(exactPower(base, exponent))
}

export function abs(value: BigInt): BigInt {
  return value < 0n ? asBigInt(-value) : value
}

export function sign(value: BigInt): number {
  return value < 0n ? -1 : value > 0n ? 1 : 0
}

export const bigIntEq: Eq<BigInt> = /* @__PURE__ */ Object.freeze({
  eq:
    (left) =>
    (right): boolean =>
      left === right,
})

export const bigIntOrd: Ord<BigInt> & Eq<BigInt> = /* @__PURE__ */ (() =>
  Object.freeze({
    ...bigIntEq,
    compare: (left) => (right) =>
      left < right ? Less : left > right ? Greater : Equal,
  }))()

export const bigIntHash: Hash<BigInt> = /* @__PURE__ */ Object.freeze({
  hash: (value): number => {
    const seed = activeIndexSeed()
    if (seed !== undefined) return seededWords(seed, bigIntWords(value))
    let magnitude = value < 0n ? -value : value
    let state = Math.imul(0x811c9dc5 ^ (value < 0n ? 1 : 0), 0x01000193)
    do {
      state = Math.imul(state ^ Number(magnitude & 0xffff_ffffn), 0x01000193)
      magnitude >>= 32n
    } while (magnitude !== 0n)
    return state | 0
  },
})

export const bigIntZero = /* @__PURE__ */ Object.freeze({
  zero: (_unit: Unit): BigInt => asBigInt(0n),
})

export const bigIntOne = /* @__PURE__ */ Object.freeze({
  one: (_unit: Unit): BigInt => asBigInt(1n),
})

export const bigIntAdd = /* @__PURE__ */ Object.freeze({
  add:
    (left: BigInt) =>
    (right: BigInt): BigInt =>
      add(left, right),
})

export const bigIntSub = /* @__PURE__ */ Object.freeze({
  sub:
    (left: BigInt) =>
    (right: BigInt): BigInt =>
      subtract(left, right),
})

export const bigIntMul = /* @__PURE__ */ Object.freeze({
  mul:
    (left: BigInt) =>
    (right: BigInt): BigInt =>
      multiply(left, right),
})

export const bigIntDiv = /* @__PURE__ */ Object.freeze({
  div:
    (left: BigInt) =>
    (right: BigInt): BigInt =>
      divide(left, right),
})

export const bigIntRem = /* @__PURE__ */ Object.freeze({
  rem:
    (left: BigInt) =>
    (right: BigInt): BigInt =>
      remainder(left, right),
})

export const bigIntPow = /* @__PURE__ */ Object.freeze({
  pow:
    (base: BigInt) =>
    (exponent: number): BigInt =>
      power(base, exponent),
})

export const bigIntParseErrorEq: Eq<BigIntParseError> =
  /* @__PURE__ */ Object.freeze({
    eq:
      (left) =>
      (right): boolean => {
        if (left.tag !== right.tag) return false
        switch (left.tag) {
          case "EmptyBigInt":
            return true
          case "InvalidBigIntRadix":
            return (
              right.tag === "InvalidBigIntRadix" && left.value === right.value
            )
          case "InvalidBigIntDigit":
            return (
              right.tag === "InvalidBigIntDigit" &&
              left.value.offset === right.value.offset &&
              left.value.radix === right.value.radix
            )
        }
      },
  })

export const bigIntDivisionErrorEq: Eq<BigIntDivisionError> =
  /* @__PURE__ */ Object.freeze({
    eq:
      (_left) =>
      (_right): boolean =>
        true,
  })

export const bigIntPowerErrorEq: Eq<BigIntPowerError> =
  /* @__PURE__ */ Object.freeze({
    eq:
      (left) =>
      (right): boolean =>
        left.value === right.value,
  })

export const bigIntConversionErrorEq: Eq<BigIntConversionError> =
  /* @__PURE__ */ Object.freeze({
    eq:
      (_left) =>
      (_right): boolean =>
        true,
  })

function parseInteger(
  radix: number,
  text: string,
  canonicalDecimal: boolean
): Either<BigIntParseError, BigInt> {
  if (!validRadix(radix)) return Left(InvalidBigIntRadix(radix))
  const length = text.length
  if (length === 0) return Left(EmptyBigInt)
  let index = 0
  let negative = false
  const first = text.charCodeAt(0)
  if (first === 43 || first === 45) {
    negative = first === 45
    index = 1
  }
  // Every character validated before a syntax error is ASCII, so UTF-8 byte
  // offset equals the UTF-16 code-unit index.
  if (index === length) {
    return Left(InvalidBigIntDigit({ offset: index, radix }))
  }
  if (canonicalDecimal && text.charCodeAt(index) === 48 && index + 1 < length) {
    return Left(InvalidBigIntDigit({ offset: index + 1, radix }))
  }
  const start = index
  const digitCount = length - start
  const safeDigits = radix === 10 ? 15 : radix <= 16 ? 13 : 10
  if (digitCount <= safeDigits) {
    let value = 0
    for (; index < length; index += 1) {
      const digit = digitValue(text.charCodeAt(index))
      if (digit < 0 || digit >= radix) {
        return Left(InvalidBigIntDigit({ offset: index, radix }))
      }
      value = value * radix + digit
    }
    return Right(
      asBigInt(globalThis.BigInt(negative && value !== 0 ? -value : value))
    )
  }
  if (radix === 10) {
    for (; index < length; index += 1) {
      const code = text.charCodeAt(index)
      if (code < 48 || code > 57) {
        return Left(InvalidBigIntDigit({ offset: index, radix }))
      }
    }
    const slice = first === 43 ? text.slice(1) : text
    return Right(asBigInt(globalThis.BigInt(slice)))
  }
  if (radix === 16 || radix === 8 || radix === 2) {
    for (; index < length; index += 1) {
      const digit = digitValue(text.charCodeAt(index))
      if (digit < 0 || digit >= radix) {
        return Left(InvalidBigIntDigit({ offset: index, radix }))
      }
    }
    const prefix = radix === 16 ? "0x" : radix === 8 ? "0o" : "0b"
    const raw = globalThis.BigInt(
      prefix + (start === 0 ? text : text.slice(start))
    )
    return Right(asBigInt(negative ? -raw : raw))
  }
  // General radix: validate and accumulate in safe-integer chunks to minimize
  // BigInt allocations.
  const chunkLen = safeDigits
  const chunkBase = globalThis.BigInt(radix ** chunkLen)
  let result = 0n
  while (index < length) {
    const end = index + chunkLen < length ? index + chunkLen : length
    const count = end - index
    let chunk = 0
    for (; index < end; index += 1) {
      const digit = digitValue(text.charCodeAt(index))
      if (digit < 0 || digit >= radix) {
        return Left(InvalidBigIntDigit({ offset: index, radix }))
      }
      chunk = chunk * radix + digit
    }
    const multiplier =
      count === chunkLen ? chunkBase : globalThis.BigInt(radix ** count)
    result = result * multiplier + globalThis.BigInt(chunk)
  }
  return Right(asBigInt(negative ? -result : result))
}

function exactPower(base: BigInt, exponent: number): BigInt {
  return asBigInt(base ** globalThis.BigInt(exponent))
}

function validRadix(radix: number): boolean {
  return Number.isSafeInteger(radix) && radix >= 2 && radix <= 36
}

function digitValue(code: number): number {
  if (code >= 48 && code <= 57) return code - 48
  if (code >= 65 && code <= 90) return code - 65 + 10
  if (code >= 97 && code <= 122) return code - 97 + 10
  return -1
}
