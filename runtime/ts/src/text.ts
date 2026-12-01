import type { Bytes } from "./bytes"
import { type Either, Just, Left, type Maybe, Nothing, Right } from "./sum"
import { copySubstring, detachString } from "./text-core"
import { literalMatches } from "./text-search"
import { fullFold, lowerCase, upperCase } from "./unicode-case"
import { whitespace } from "./unicode-properties"

export type TextSliceError = {
  readonly tag: "InvalidScalarRange"
  readonly value: {
    readonly start: number
    readonly end: number
    readonly length: number
  }
}

export const InvalidScalarRange = (
  value: TextSliceError["value"]
): TextSliceError => ({ tag: "InvalidScalarRange", value })

export const isEmpty = (text: string): boolean => text.length === 0

export const textSliceErrorEq = /* @__PURE__ */ Object.freeze({
  eq: (left: TextSliceError) => (right: TextSliceError) =>
    left.value.start === right.value.start &&
    left.value.end === right.value.end &&
    left.value.length === right.value.length,
})

export function lengthScalars(text: string): number {
  let count = 0
  for (let index = 0; index < text.length; index++) {
    const unit = text.charCodeAt(index)
    if (unit >= 0xd800 && unit <= 0xdbff && index + 1 < text.length) {
      const next = text.charCodeAt(index + 1)
      if (next >= 0xdc00 && next <= 0xdfff) index++
    }
    count++
  }
  return count
}

export function lengthBytes(text: string): number {
  let count = 0
  for (let index = 0; index < text.length; index++) {
    const unit = text.charCodeAt(index)
    if (unit <= 0x7f) {
      count += 1
    } else if (unit <= 0x7ff) {
      count += 2
    } else if (unit >= 0xd800 && unit <= 0xdbff && index + 1 < text.length) {
      const next = text.charCodeAt(index + 1)
      if (next >= 0xdc00 && next <= 0xdfff) {
        count += 4
        index++
      } else {
        count += 3
      }
    } else {
      count += 3
    }
  }
  return count
}

export const concat = (texts: ReadonlyArray<string>): string => texts.join("")
export const join = (separator: string, texts: ReadonlyArray<string>): string =>
  texts.join(separator)

function isWhitespaceUnit(unit: number): boolean {
  if (unit <= 0x7f) return unit === 0x20 || (unit >= 0x09 && unit <= 0x0d)
  return unit <= 0x3000 && whitespace(unit)
}

export function split(separator: string, text: string): ReadonlyArray<string> {
  if (separator.length === 0) {
    const output: string[] = []
    for (let index = 0; index < text.length; index++) {
      const unit = text.charCodeAt(index)
      if (unit >= 0xd800 && unit <= 0xdbff && index + 1 < text.length) {
        const next = text.charCodeAt(index + 1)
        if (next >= 0xdc00 && next <= 0xdfff) {
          output.push(text.slice(index, index + 2))
          index++
          continue
        }
      }
      output.push(text[index]!)
    }
    return output
  }
  const output: string[] = []
  let previous = 0
  if (separator.length <= SHORT_NEEDLE_LIMIT) {
    let index = text.indexOf(separator)
    while (index >= 0) {
      output.push(copySubstring(text, previous, index))
      previous = index + separator.length
      index = text.indexOf(separator, previous)
    }
    output.push(copySubstring(text, previous, text.length))
    return output
  }
  for (const index of literalMatches(separator, text)) {
    output.push(copySubstring(text, previous, index))
    previous = index + separator.length
  }
  output.push(copySubstring(text, previous, text.length))
  return output
}

export function lines(text: string): ReadonlyArray<string> {
  const output: string[] = []
  let previous = 0
  for (let index = 0; index < text.length; index++) {
    const unit = text.charCodeAt(index)
    if (
      unit === 0x0a ||
      unit === 0x0d ||
      unit === 0x85 ||
      unit === 0x2028 ||
      unit === 0x2029
    ) {
      output.push(copySubstring(text, previous, index))
      if (unit === 0x0d && text.charCodeAt(index + 1) === 0x0a) index++
      previous = index + 1
    }
  }
  if (previous < text.length)
    output.push(copySubstring(text, previous, text.length))
  return output
}

export function words(text: string): ReadonlyArray<string> {
  const output: string[] = []
  let start = -1
  for (let index = 0; index < text.length; index++) {
    if (isWhitespaceUnit(text.charCodeAt(index))) {
      if (start >= 0) {
        output.push(copySubstring(text, start, index))
        start = -1
      }
    } else if (start < 0) {
      start = index
    }
  }
  if (start >= 0) output.push(copySubstring(text, start, text.length))
  return output
}

export function trimStart(text: string): string {
  let start = 0
  while (start < text.length && isWhitespaceUnit(text.charCodeAt(start))) {
    start++
  }
  return copySubstring(text, start, text.length)
}

export function trimEnd(text: string): string {
  let end = text.length
  while (end > 0 && isWhitespaceUnit(text.charCodeAt(end - 1))) {
    end--
  }
  return copySubstring(text, 0, end)
}

export function trim(text: string): string {
  let start = 0
  const length = text.length
  while (start < length && isWhitespaceUnit(text.charCodeAt(start))) {
    start++
  }
  if (start === length) return ""
  let end = length
  while (end > start && isWhitespaceUnit(text.charCodeAt(end - 1))) {
    end--
  }
  return copySubstring(text, start, end)
}

const SHORT_NEEDLE_LIMIT = 64
const DETACH_SOURCE_THRESHOLD = 4096

function detachIfShrunk(source: string, result: string): string {
  return source.length > DETACH_SOURCE_THRESHOLD &&
    result.length * 2 < source.length
    ? detachString(result)
    : result
}

export const startsWith = (prefix: string, text: string): boolean =>
  text.startsWith(prefix)
export const endsWith = (suffix: string, text: string): boolean =>
  text.endsWith(suffix)
export function contains(needle: string, text: string): boolean {
  if (needle.length <= SHORT_NEEDLE_LIMIT) return text.includes(needle)
  return !literalMatches(needle, text).next().done
}

export function replace(
  needle: string,
  replacement: string,
  text: string
): string {
  if (needle.length === 0) return replacement + text
  const index =
    needle.length <= SHORT_NEEDLE_LIMIT
      ? text.indexOf(needle)
      : (literalMatches(needle, text).next().value ?? -1)
  if (index < 0) return text
  const tailStart = index + needle.length
  return detachIfShrunk(
    text,
    text.slice(0, index) + replacement + text.slice(tailStart)
  )
}

export function replaceAll(
  needle: string,
  replacement: string,
  text: string
): string {
  if (needle.length > 0 && needle.length <= SHORT_NEEDLE_LIMIT) {
    let index = text.indexOf(needle)
    if (index < 0) return text
    let output = ""
    let previous = 0
    while (index >= 0) {
      output += text.slice(previous, index) + replacement
      previous = index + needle.length
      index = text.indexOf(needle, previous)
    }
    output += text.slice(previous)
    return detachIfShrunk(text, output)
  }
  const output: string[] = []
  let previous = 0
  for (const index of literalMatches(needle, text)) {
    output.push(copySubstring(text, previous, index), replacement)
    previous = index + needle.length
  }
  output.push(copySubstring(text, previous, text.length))
  return output.join("")
}

export const toLower = lowerCase
export const toUpper = upperCase
export const caseFold = fullFold

export function scalarAt(index: number, text: string): Maybe<string> {
  if (!Number.isInteger(index) || index < 0) return Nothing
  let count = 0
  for (const scalar of text) {
    if (count === index)
      return Just(String.fromCodePoint(scalar.codePointAt(0)!))
    count++
  }
  return Nothing
}

export function sliceScalars(
  start: number,
  end: number,
  text: string
): Either<TextSliceError, string> {
  let size = 0,
    index = 0,
    first = 0,
    last = 0
  for (const scalar of text) {
    if (size === start) first = index
    if (size === end) last = index
    size++
    index += scalar.length
  }
  if (size === start) first = index
  if (size === end) last = index
  return !Number.isInteger(start) ||
    !Number.isInteger(end) ||
    start < 0 ||
    start > end ||
    end > size
    ? Left(InvalidScalarRange({ start, end, length: size }))
    : Right(copySubstring(text, first, last))
}

export type Utf8DecodeError = {
  readonly tag: "InvalidUtf8"
  readonly value: { readonly offset: number }
}

export const InvalidUtf8 = (value: {
  readonly offset: number
}): Utf8DecodeError => ({ tag: "InvalidUtf8", value })

const encoder = new TextEncoder()
const strictDecoder = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true })
const lossyDecoder = new TextDecoder("utf-8", { ignoreBOM: true })

export function encodeUtf8(text: string): Bytes {
  return encoder.encode(text) as Bytes
}

export function decodeUtf8(bytes: Bytes): Either<Utf8DecodeError, string> {
  const offset = firstInvalidUtf8Offset(bytes)
  return offset === undefined
    ? Right(strictDecoder.decode(bytes))
    : Left(InvalidUtf8({ offset }))
}

export function decodeUtf8Lossy(bytes: Bytes): string {
  return lossyDecoder.decode(bytes)
}

function firstInvalidUtf8Offset(bytes: Uint8Array): number | undefined {
  let index = 0
  while (index < bytes.length) {
    const first = bytes[index] as number
    if (first <= 0x7f) {
      index += 1
      continue
    }

    if (first >= 0xc2 && first <= 0xdf) {
      if (!continuation(bytes[index + 1])) return index
      index += 2
      continue
    }

    if (first >= 0xe0 && first <= 0xef) {
      const second = bytes[index + 1]
      const secondValid =
        first === 0xe0
          ? second !== undefined && second >= 0xa0 && second <= 0xbf
          : first === 0xed
            ? second !== undefined && second >= 0x80 && second <= 0x9f
            : continuation(second)
      if (!secondValid || !continuation(bytes[index + 2])) return index
      index += 3
      continue
    }

    if (first >= 0xf0 && first <= 0xf4) {
      const second = bytes[index + 1]
      const secondValid =
        first === 0xf0
          ? second !== undefined && second >= 0x90 && second <= 0xbf
          : first === 0xf4
            ? second !== undefined && second >= 0x80 && second <= 0x8f
            : continuation(second)
      if (
        !secondValid ||
        !continuation(bytes[index + 2]) ||
        !continuation(bytes[index + 3])
      ) {
        return index
      }
      index += 4
      continue
    }

    return index
  }
  return undefined
}

function continuation(value: number | undefined): boolean {
  return value !== undefined && value >= 0x80 && value <= 0xbf
}
