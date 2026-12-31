import type { Unit } from "./effect"
import { bytesEq, type Eq } from "./equality"
import type { Hash } from "./hash"
import { activeIndexSeed, seededHash, seededInt } from "./index-seed"
import type { Ord } from "./sequence"
import {
  type Either,
  Equal,
  Greater,
  Just,
  Left,
  Less,
  type Maybe,
  Nothing,
  Right,
} from "./sum"

declare const byteBrand: unique symbol
declare const bytesBrand: unique symbol

/** Runtime representation of Seseragi's opaque unsigned Byte value. */
export type Byte = number & { readonly [byteBrand]: true }

/** Runtime representation of immutable Seseragi Bytes. */
export type Bytes = Uint8Array & { readonly [bytesBrand]: true }

export type ByteError = {
  readonly tag: "ByteOutOfRange"
  readonly value: number
}

export type BytesSliceError = {
  readonly tag: "InvalidByteRange"
  readonly value: {
    readonly start: number
    readonly end: number
    readonly length: number
  }
}

const asByte = (value: number): Byte => value as Byte
const asBytes = (value: Uint8Array): Bytes => value as Bytes
const EMPTY_BYTES: Bytes = /* @__PURE__ */ asBytes(new Uint8Array(0))

export const ByteOutOfRange = (value: number): ByteError => ({
  tag: "ByteOutOfRange",
  value,
})

export const InvalidByteRange = (value: {
  readonly start: number
  readonly end: number
  readonly length: number
}): BytesSliceError => ({ tag: "InvalidByteRange", value })

export function byte(value: number): Either<ByteError, Byte> {
  return !Number.isInteger(value) || value < 0 || value > 255
    ? Left(ByteOutOfRange(value))
    : Right(asByte(value))
}

export function toInt(value: Byte): number {
  return value
}

export function empty(_unit: Unit): Bytes {
  return EMPTY_BYTES
}

export function singleton(value: Byte): Bytes {
  return asBytes(new Uint8Array([value]))
}

export function fromArray(values: ReadonlyArray<Byte>): Bytes {
  return asBytes(new Uint8Array(values))
}

export function fromInts(
  values: ReadonlyArray<number>
): Either<ByteError, Bytes> {
  const result = new Uint8Array(values.length)
  for (let index = 0; index < values.length; index += 1) {
    const value = values[index] as number
    if (!Number.isInteger(value) || value < 0 || value > 255) {
      return Left(ByteOutOfRange(value))
    }
    result[index] = value
  }
  return Right(asBytes(result))
}

export function toArray(values: Bytes): ReadonlyArray<Byte> {
  const count = values.length
  const result = new Array<Byte>(count)
  for (let index = 0; index < count; index += 1) {
    result[index] = values[index] as Byte
  }
  return result
}

export function toInts(values: Bytes): ReadonlyArray<number> {
  const count = values.length
  const result = new Array<number>(count)
  for (let index = 0; index < count; index += 1) {
    result[index] = values[index] as number
  }
  return result
}

export function length(values: Bytes): number {
  return values.length
}

export function isEmpty(values: Bytes): boolean {
  return values.length === 0
}

export function get(index: number, values: Bytes): Maybe<Byte> {
  return index < 0 || index >= values.length
    ? Nothing
    : Just(asByte(values[index] as number))
}

export function slice(
  start: number,
  end: number,
  values: Bytes
): Either<BytesSliceError, Bytes> {
  if (start < 0 || start > end || end > values.length) {
    return Left(InvalidByteRange({ start, end, length: values.length }))
  }
  return Right(asBytes(values.subarray(start, end)))
}

export function copy(values: Bytes): Bytes {
  return asBytes(new Uint8Array(values))
}

export function append(suffix: Bytes, values: Bytes): Bytes {
  if (values.length === 0) return suffix
  if (suffix.length === 0) return values
  const result = new Uint8Array(values.length + suffix.length)
  result.set(values, 0)
  result.set(suffix, values.length)
  return asBytes(result)
}

export function concat(values: ReadonlyArray<Bytes>): Bytes {
  if (values.length === 0) return EMPTY_BYTES
  if (values.length === 1) return values[0] as Bytes
  let resultLength = 0
  for (const value of values) resultLength += value.length
  const result = new Uint8Array(resultLength)
  let offset = 0
  for (const value of values) {
    result.set(value, offset)
    offset += value.length
  }
  return asBytes(result)
}

/** Copy a mutable TypeScript view into immutable Seseragi Bytes. */
export function fromUint8Array(values: Uint8Array): Bytes {
  return asBytes(new Uint8Array(values))
}

/** Copy immutable Seseragi Bytes into a mutable TypeScript view. */
export function toUint8Array(values: Bytes): Uint8Array {
  return new Uint8Array(values)
}

/** Standard `Eq<Byte>` dictionary. */
export const byteEq: Eq<Byte> = /* @__PURE__ */ Object.freeze({
  eq:
    (left) =>
    (right): boolean =>
      left === right,
})

/** Standard `Ord<Byte>` dictionary: unsigned byte order. */
export const byteOrd: Ord<Byte> & Eq<Byte> = /* @__PURE__ */ (() =>
  Object.freeze({
    ...byteEq,
    compare: (left) => (right) =>
      left < right ? Less : left > right ? Greater : Equal,
  }))()

/** Standard `Hash<Byte>` dictionary: the unsigned byte value. */
export const byteHash: Hash<Byte> = /* @__PURE__ */ Object.freeze({
  hash: (value): number => {
    const seed = activeIndexSeed()
    return seed === undefined ? value : seededInt(seed, value)
  },
})

export { bytesEq }

/** Standard `Ord<Bytes>` dictionary: lexicographic unsigned byte order. */
export const bytesOrd: Ord<Bytes> & Eq<Bytes> = /* @__PURE__ */ (() =>
  Object.freeze({
    ...bytesEq,
    compare: (left) => (right) => {
      const shared = Math.min(left.length, right.length)
      for (let index = 0; index < shared; index += 1) {
        const a = left[index] as number
        const b = right[index] as number
        if (a !== b) return a < b ? Less : Greater
      }
      return left.length < right.length
        ? Less
        : left.length > right.length
          ? Greater
          : Equal
    },
  }))()

// The four bytes of a word. Bytes past the end count as zero.
const wordAt = (value: Uint8Array, index: number): number => {
  const start = index * 4
  return (
    (value[start] as number) |
    ((value[start + 1] as number) << 8) |
    ((value[start + 2] as number) << 16) |
    ((value[start + 3] as number) << 24)
  )
}

/** Standard `Hash<Bytes>` dictionary: 32-bit FNV-1a over the bytes. */
export const bytesHash: Hash<Bytes> = /* @__PURE__ */ Object.freeze({
  hash: (value): number => {
    const seed = activeIndexSeed()
    if (seed !== undefined) {
      const { length } = value
      return seededHash(seed, value, Math.ceil(length / 4), wordAt, length)
    }
    let state = 0x811c9dc5
    for (let index = 0; index < value.length; index += 1) {
      state = Math.imul(state ^ (value[index] as number), 0x01000193)
    }
    return state | 0
  },
})
