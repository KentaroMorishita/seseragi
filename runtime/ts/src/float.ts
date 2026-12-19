import type { Unit } from "./effect"
import { assertInt } from "./int"
import type { RoundingMode } from "./number"
import { canonicalFloat } from "./show"
import {
  type Either,
  Equal,
  Greater,
  Just,
  Left,
  Less,
  type Maybe,
  Nothing,
  type Ordering,
  Right,
} from "./sum"

export const floatZero = /* @__PURE__ */ Object.freeze({
  zero: (_unit: Unit): number => 0,
})

export const floatOne = /* @__PURE__ */ Object.freeze({
  one: (_unit: Unit): number => 1,
})

export type FloatParseError =
  | Readonly<{ readonly tag: "EmptyFloat" }>
  | Readonly<{
      readonly tag: "InvalidFloat"
      readonly value: Readonly<{ readonly offset: number }>
    }>
  | Readonly<{ readonly tag: "FloatParseOverflow" }>

export const EmptyFloat: FloatParseError = /* @__PURE__ */ Object.freeze({
  tag: "EmptyFloat",
})
export const InvalidFloat = (
  value: Readonly<{ readonly offset: number }>
): FloatParseError => ({ tag: "InvalidFloat", value })
export const FloatParseOverflow: FloatParseError =
  /* @__PURE__ */ Object.freeze({
    tag: "FloatParseOverflow",
  })

export type FloatConversionError =
  | Readonly<{ readonly tag: "FloatNotFinite" }>
  | Readonly<{ readonly tag: "FloatOutsideIntRange" }>

export const FloatNotFinite: FloatConversionError =
  /* @__PURE__ */ Object.freeze({
    tag: "FloatNotFinite",
  })
export const FloatOutsideIntRange: FloatConversionError =
  /* @__PURE__ */ Object.freeze({
    tag: "FloatOutsideIntRange",
  })

export function nan(_unit: undefined): number {
  return Number.NaN
}

export function positiveInfinity(_unit: undefined): number {
  return Number.POSITIVE_INFINITY
}

export function negativeInfinity(_unit: undefined): number {
  return Number.NEGATIVE_INFINITY
}

export function parse(text: string): Either<FloatParseError, number> {
  if (text.length === 0) return Left(EmptyFloat)
  if (text[0] === "N") return parseSpecial(text, "NaN", Number.NaN)
  if (text[0] === "I") {
    return parseSpecial(text, "Infinity", Number.POSITIVE_INFINITY)
  }
  if (text.startsWith("-I")) {
    return parseSpecial(text, "-Infinity", Number.NEGATIVE_INFINITY)
  }
  const invalidOffset = floatSyntaxErrorOffset(text)
  if (invalidOffset !== undefined)
    return Left(InvalidFloat({ offset: invalidOffset }))
  const value = Number(text)
  return Number.isFinite(value) ? Right(value) : Left(FloatParseOverflow)
}

function parseSpecial(
  text: string,
  spelling: string,
  value: number
): Either<FloatParseError, number> {
  if (text === spelling) return Right(value)
  // The matching prefix is ASCII, so its length is also the UTF-8 offset.
  let offset = 0
  while (offset < spelling.length && text[offset] === spelling[offset]) {
    offset += 1
  }
  return Left(InvalidFloat({ offset }))
}

export function format(value: number): string {
  return canonicalFloat(value)
}

export function fromInt(value: number): number {
  return assertInt(value)
}

export function toInt(
  rounding: RoundingMode,
  value: number
): Either<FloatConversionError, number> {
  if (!Number.isFinite(value)) return Left(FloatNotFinite)
  const rounded = roundIntegral(rounding, value)
  if (!Number.isSafeInteger(rounded)) return Left(FloatOutsideIntRange)
  return Right(assertInt(rounded))
}

// biome-ignore lint/suspicious/noShadowRestrictedNames: std/float ABI name.
export function isNaN(value: number): boolean {
  return Number.isNaN(value)
}

// biome-ignore lint/suspicious/noShadowRestrictedNames: std/float ABI name.
export function isFinite(value: number): boolean {
  return Number.isFinite(value)
}

export function isInfinite(value: number): boolean {
  return (
    value === Number.POSITIVE_INFINITY || value === Number.NEGATIVE_INFINITY
  )
}

export function isNegativeZero(value: number): boolean {
  return Object.is(value, -0)
}

export function ieeeEq(left: number, right: number): boolean {
  return left === right
}

export function totalCompare(left: number, right: number): Ordering {
  if (Number.isNaN(left)) return Number.isNaN(right) ? Equal : Greater
  if (Number.isNaN(right)) return Less
  if (left === right) {
    if (Object.is(left, -0) && Object.is(right, 0)) return Less
    if (Object.is(left, 0) && Object.is(right, -0)) return Greater
    return Equal
  }
  return left < right ? Less : Greater
}

export function minimumNumber(right: number, left: number): number {
  if (Number.isNaN(left)) return Number.isNaN(right) ? Number.NaN : right
  if (Number.isNaN(right)) return left
  return Math.min(left, right)
}

export function maximumNumber(right: number, left: number): number {
  if (Number.isNaN(left)) return Number.isNaN(right) ? Number.NaN : right
  if (Number.isNaN(right)) return left
  return Math.max(left, right)
}

export function clampNumber(
  lower: number,
  upper: number,
  value: number
): Maybe<number> {
  if (Number.isNaN(lower) || Number.isNaN(upper) || Number.isNaN(value)) {
    return Nothing
  }
  if (
    lower > upper ||
    (lower === 0 &&
      upper === 0 &&
      !Object.is(lower, -0) &&
      Object.is(upper, -0))
  ) {
    return Nothing
  }
  if (
    value < lower ||
    (value === 0 &&
      lower === 0 &&
      Object.is(value, -0) &&
      !Object.is(lower, -0))
  ) {
    return Just(lower)
  }
  if (
    value > upper ||
    (value === 0 &&
      upper === 0 &&
      !Object.is(value, -0) &&
      Object.is(upper, -0))
  ) {
    return Just(upper)
  }
  return Just(value)
}

export function abs(value: number): number {
  return Number.isNaN(value) ? Number.NaN : Math.abs(value)
}

export function sign(value: number): Maybe<number> {
  if (Number.isNaN(value)) return Nothing
  return Just(value < 0 ? -1 : value > 0 ? 1 : 0)
}

export function power(exponent: number, base: number): number {
  return base ** exponent
}

export const floatAdd = /* @__PURE__ */ Object.freeze({
  add:
    (left: number) =>
    (right: number): number =>
      left + right,
})

export const floatSub = /* @__PURE__ */ Object.freeze({
  sub:
    (left: number) =>
    (right: number): number =>
      left - right,
})

export const floatMul = /* @__PURE__ */ Object.freeze({
  mul:
    (left: number) =>
    (right: number): number =>
      left * right,
})

export const floatDiv = /* @__PURE__ */ Object.freeze({
  div:
    (left: number) =>
    (right: number): number =>
      left / right,
})

export const floatRem = /* @__PURE__ */ Object.freeze({
  rem:
    (left: number) =>
    (right: number): number =>
      left % right,
})

export const floatPow = /* @__PURE__ */ Object.freeze({
  pow:
    (base: number) =>
    (exponent: number): number =>
      base ** exponent,
})

export function roundIntegral(rounding: RoundingMode, value: number): number {
  if (!Number.isFinite(value) || value === 0) return value
  switch (rounding.tag) {
    case "HalfEven": {
      const floor = Math.floor(value)
      const fraction = value - floor
      const rounded =
        fraction < 0.5
          ? floor
          : fraction > 0.5
            ? floor + 1
            : floor % 2 === 0
              ? floor
              : floor + 1
      return rounded === 0 && value < 0 ? -0 : rounded
    }
    case "HalfUp": {
      const magnitude = Math.abs(value)
      const integral = Math.floor(magnitude)
      // Adding 0.5 first can round a below-midpoint value or a large integer up.
      const rounded = magnitude - integral < 0.5 ? integral : integral + 1
      return value < 0 ? -rounded : rounded
    }
    case "TowardZero":
      return Math.trunc(value)
    case "AwayFromZero":
      return value < 0 ? Math.floor(value) : Math.ceil(value)
    case "Floor":
      return Math.floor(value)
    case "Ceiling":
      return Math.ceil(value)
  }
}

function floatSyntaxErrorOffset(text: string): number | undefined {
  const length = text.length
  let index = 0
  let code = text.charCodeAt(index)
  if (code === 43 || code === 45) {
    index += 1
    code = text.charCodeAt(index)
  }

  // Every character validated before a syntax error is ASCII, so UTF-8 byte
  // offset equals the UTF-16 code-unit index.
  if (!isAsciiDigit(text, index)) return index
  index += 1
  // A Float literal has no leading zero, so a digit after one is an error.
  if (code !== 48) {
    while (index < length && isAsciiDigit(text, index)) index += 1
  }
  if (index < length && text.charCodeAt(index) === 46) {
    index += 1
    if (!isAsciiDigit(text, index)) return index
    index += 1
    while (index < length && isAsciiDigit(text, index)) index += 1
  }

  if (index < length) {
    const exp = text.charCodeAt(index)
    if (exp === 101 || exp === 69) {
      index += 1
      if (index < length) {
        const signCode = text.charCodeAt(index)
        if (signCode === 43 || signCode === 45) index += 1
      }
      if (!isAsciiDigit(text, index)) return index
      index += 1
      while (index < length && isAsciiDigit(text, index)) index += 1
    }
  }
  return index === length ? undefined : index
}

function isAsciiDigit(text: string, index: number): boolean {
  const code = text.charCodeAt(index)
  return code >= 48 && code <= 57
}
