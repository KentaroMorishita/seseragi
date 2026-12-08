import type { Unit } from "./effect"
import { locateRuntimeDefect, type RuntimeSource } from "./runtime-diagnostic"
import { type Either, Just, Left, type Maybe, Nothing, Right } from "./sum"

export const MIN_INT = Number.MIN_SAFE_INTEGER
export const MAX_INT = Number.MAX_SAFE_INTEGER

export function assertInt(value: number, source?: RuntimeSource): number {
  if (!Number.isSafeInteger(value)) {
    throw locateRuntimeDefect(new RangeError("Seseragi Int overflow"), source)
  }
  return value === 0 ? 0 : value
}

/** Decode an untrusted TypeScript value at a generated foreign boundary. */
export function decodeForeignInt(value: unknown): number {
  return decodeIntBoundary("foreign TypeScript", value)
}

/** Encode a Seseragi Int for a generated TypeScript wrapper. */
export function encodeForeignInt(value: number): number {
  return assertInt(value)
}

/** Decode an untrusted JavaScript JSON value as a Seseragi Int. */
export function decodeJsonInt(value: unknown): number {
  return decodeIntBoundary("JSON", value)
}

/** Encode a Seseragi Int as a JavaScript JSON number value. */
export function encodeJsonInt(value: number): number {
  return assertInt(value)
}

export function add(
  left: number,
  right: number,
  source?: RuntimeSource
): number {
  return assertInt(left + right, source)
}

export const intZero = {
  zero: (_unit: Unit): number => 0,
} as const

export const intOne = {
  one: (_unit: Unit): number => 1,
} as const

export const intAdd = {
  add:
    (left: number) =>
    (right: number): number =>
      add(left, right),
} as const

export const intSub = {
  sub:
    (left: number) =>
    (right: number): number =>
      subtract(left, right),
} as const

export function subtract(
  left: number,
  right: number,
  source?: RuntimeSource
): number {
  return assertInt(left - right, source)
}

export function multiply(
  left: number,
  right: number,
  source?: RuntimeSource
): number {
  return assertInt(left * right, source)
}

export const intMul = {
  mul:
    (left: number) =>
    (right: number): number =>
      multiply(left, right),
} as const

export const intDiv = {
  div:
    (left: number) =>
    (right: number): number =>
      divide(left, right),
} as const

export const intRem = {
  rem:
    (left: number) =>
    (right: number): number =>
      remainder(left, right),
} as const

export const intPow = {
  pow:
    (base: number) =>
    (exponent: number): number =>
      power(base, exponent),
} as const

export function divide(
  left: number,
  right: number,
  source?: RuntimeSource
): number {
  if (right === 0) {
    throw locateRuntimeDefect(
      new RangeError("Seseragi Int division by zero"),
      source
    )
  }
  assertInt(left, source)
  assertInt(right, source)
  // IEEE 754 `%` is exact for all safe integers, so `(left - rem) / right` is an
  // exact integer quotient without BigInt allocation.
  const quotient = (left - (left % right)) / right
  return quotient === 0 ? 0 : quotient
}

export function remainder(
  left: number,
  right: number,
  source?: RuntimeSource
): number {
  if (right === 0) {
    throw locateRuntimeDefect(
      new RangeError("Seseragi Int remainder by zero"),
      source
    )
  }
  assertInt(left, source)
  assertInt(right, source)
  const rem = left % right
  return rem === 0 ? 0 : rem
}

export function power(
  base: number,
  exponent: number,
  source?: RuntimeSource
): number {
  if (exponent < 0) {
    throw locateRuntimeDefect(
      new RangeError("Seseragi Int negative exponent"),
      source
    )
  }
  return assertInt(base ** exponent, source)
}

export type IntParseError =
  | Readonly<{ readonly tag: "EmptyInt" }>
  | Readonly<{ readonly tag: "InvalidIntRadix"; readonly value: number }>
  | Readonly<{
      readonly tag: "InvalidIntDigit"
      readonly value: Readonly<{
        readonly offset: number
        readonly radix: number
      }>
    }>
  | Readonly<{ readonly tag: "IntOutsideRange" }>

export const EmptyInt: IntParseError = /* @__PURE__ */ Object.freeze({
  tag: "EmptyInt",
})
export const InvalidIntRadix = (value: number): IntParseError => ({
  tag: "InvalidIntRadix",
  value,
})
export const InvalidIntDigit = (
  value: Readonly<{ readonly offset: number; readonly radix: number }>
): IntParseError => ({ tag: "InvalidIntDigit", value })
export const IntOutsideRange: IntParseError = /* @__PURE__ */ Object.freeze({
  tag: "IntOutsideRange",
})

export type IntDivisionError = Readonly<{ readonly tag: "IntDivisionByZero" }>
export const IntDivisionByZero: IntDivisionError =
  /* @__PURE__ */ Object.freeze({
    tag: "IntDivisionByZero",
  })

export type IntPowerError =
  | Readonly<{ readonly tag: "NegativeIntExponent"; readonly value: number }>
  | Readonly<{ readonly tag: "IntPowerOverflow" }>
export const NegativeIntExponent = (value: number): IntPowerError => ({
  tag: "NegativeIntExponent",
  value,
})
export const IntPowerOverflow: IntPowerError = /* @__PURE__ */ Object.freeze({
  tag: "IntPowerOverflow",
})

export function minValue(_unit: Unit): number {
  return MIN_INT
}

export function maxValue(_unit: Unit): number {
  return MAX_INT
}

export function parse(text: string): Either<IntParseError, number> {
  return parseInteger(10, text, true)
}

export function parseRadix(
  radix: number,
  text: string
): Either<IntParseError, number> {
  return parseInteger(radix, text, false)
}

export function format(value: number): string {
  return assertInt(value).toString(10)
}

export function formatRadix(
  radix: number,
  value: number
): Either<IntParseError, string> {
  if (!validRadix(radix)) return Left(InvalidIntRadix(radix))
  return Right(assertInt(value).toString(radix))
}

export function checkedAdd(right: number, left: number): Maybe<number> {
  const sum = left + right
  return Number.isSafeInteger(sum) ? Just(sum === 0 ? 0 : sum) : Nothing
}

export function checkedSubtract(right: number, left: number): Maybe<number> {
  const diff = left - right
  return Number.isSafeInteger(diff) ? Just(diff === 0 ? 0 : diff) : Nothing
}

export function checkedMultiply(right: number, left: number): Maybe<number> {
  const product = left * right
  return Number.isSafeInteger(product)
    ? Just(product === 0 ? 0 : product)
    : Nothing
}

export function saturatingAdd(right: number, left: number): number {
  const sum = left + right
  if (Number.isSafeInteger(sum)) return sum === 0 ? 0 : sum
  return sum < 0 ? MIN_INT : MAX_INT
}

export function saturatingSubtract(right: number, left: number): number {
  const diff = left - right
  if (Number.isSafeInteger(diff)) return diff === 0 ? 0 : diff
  return diff < 0 ? MIN_INT : MAX_INT
}

export function saturatingMultiply(right: number, left: number): number {
  const product = left * right
  if (Number.isSafeInteger(product)) return product === 0 ? 0 : product
  return product < 0 ? MIN_INT : MAX_INT
}

export function checkedDivide(
  divisor: number,
  dividend: number
): Either<IntDivisionError, number> {
  if (divisor === 0) return Left(IntDivisionByZero)
  assertInt(divisor)
  assertInt(dividend)
  const quotient = (dividend - (dividend % divisor)) / divisor
  return Right(quotient === 0 ? 0 : quotient)
}

export function checkedRemainder(
  divisor: number,
  dividend: number
): Either<IntDivisionError, number> {
  if (divisor === 0) return Left(IntDivisionByZero)
  assertInt(divisor)
  assertInt(dividend)
  const rem = dividend % divisor
  return Right(rem === 0 ? 0 : rem)
}

export function checkedPower(
  exponent: number,
  base: number
): Either<IntPowerError, number> {
  assertInt(exponent)
  assertInt(base)
  if (exponent < 0) return Left(NegativeIntExponent(exponent))
  const result = boundedPower(base, exponent)
  return result === undefined ? Left(IntPowerOverflow) : Right(result)
}

export function saturatingPower(
  exponent: number,
  base: number
): Either<IntPowerError, number> {
  assertInt(exponent)
  assertInt(base)
  if (exponent < 0) return Left(NegativeIntExponent(exponent))
  const result = boundedPower(base, exponent)
  if (result !== undefined) return Right(result)
  return Right(base < 0 && exponent % 2 === 1 ? MIN_INT : MAX_INT)
}

export function abs(value: number): number {
  return Math.abs(assertInt(value))
}

export function minimum(right: number, left: number): number {
  return Math.min(assertInt(left), assertInt(right))
}

export function maximum(right: number, left: number): number {
  return Math.max(assertInt(left), assertInt(right))
}

export function clamp(lower: number, upper: number, value: number): number {
  assertInt(lower)
  assertInt(upper)
  assertInt(value)
  if (lower > upper) {
    throw new RangeError("Seseragi Int clamp lower bound exceeds upper bound")
  }
  return Math.min(upper, Math.max(lower, value))
}

export function sign(value: number): number {
  const integer = assertInt(value)
  return integer < 0 ? -1 : integer > 0 ? 1 : 0
}

function parseInteger(
  radix: number,
  text: string,
  canonicalDecimal: boolean
): Either<IntParseError, number> {
  if (!validRadix(radix)) return Left(InvalidIntRadix(radix))
  const length = text.length
  if (length === 0) return Left(EmptyInt)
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
    return Left(InvalidIntDigit({ offset: index, radix }))
  }
  if (canonicalDecimal && text.charCodeAt(index) === 48 && index + 1 < length) {
    return Left(InvalidIntDigit({ offset: index + 1, radix }))
  }
  const maxLastDigit = MAX_INT % radix
  const maxBeforeMul = (MAX_INT - maxLastDigit) / radix
  let result = 0
  for (; index < length; index += 1) {
    const digit = digitValue(text.charCodeAt(index))
    if (digit < 0 || digit >= radix) {
      return Left(InvalidIntDigit({ offset: index, radix }))
    }
    if (
      result > maxBeforeMul ||
      (result === maxBeforeMul && digit > maxLastDigit)
    ) {
      return Left(IntOutsideRange)
    }
    result = result * radix + digit
  }
  return Right(negative && result !== 0 ? -result : result)
}

function validRadix(radix: number): boolean {
  return Number.isSafeInteger(radix) && radix >= 2 && radix <= 36
}

function decodeIntBoundary(boundary: string, value: unknown): number {
  if (typeof value !== "number") {
    throw new TypeError(`${boundary} Int input must be a number`)
  }
  if (!Number.isFinite(value)) {
    throw new RangeError(`${boundary} Int input must be finite`)
  }
  if (!Number.isInteger(value)) {
    throw new RangeError(`${boundary} Int input must be integral`)
  }
  if (!Number.isSafeInteger(value)) {
    throw new RangeError(`${boundary} Int input must be a safe integer`)
  }
  return value === 0 ? 0 : value
}

function digitValue(code: number): number {
  if (code >= 48 && code <= 57) return code - 48
  if (code >= 65 && code <= 90) return code - 65 + 10
  if (code >= 97 && code <= 122) return code - 97 + 10
  return -1
}

function boundedPower(base: number, exponent: number): number | undefined {
  if (exponent === 0) return 1
  if (base === 0) return 0
  if (base === 1) return 1
  if (base === -1) return exponent % 2 === 0 ? 1 : -1
  if (exponent >= 53) return undefined
  let result = 1
  let factor = base
  let remaining = exponent
  while (remaining > 0) {
    if ((remaining & 1) === 1) {
      result *= factor
      if (!Number.isSafeInteger(result)) return undefined
    }
    remaining >>>= 1
    if (remaining > 0) {
      factor *= factor
      if (!Number.isSafeInteger(factor)) return undefined
    }
  }
  return result === 0 ? 0 : result
}
