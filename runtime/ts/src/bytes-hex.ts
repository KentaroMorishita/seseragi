import type { Bytes } from "./bytes"
import type { Eq } from "./equality"
import { type Either, Left, Right } from "./sum"
import { utf8Width } from "./text-core"

export type HexDecodeError =
  | {
      readonly tag: "OddHexLength"
      readonly value: number
    }
  | {
      readonly tag: "InvalidHexDigit"
      readonly value: { readonly offset: number }
    }

export const OddHexLength = (value: number): HexDecodeError => ({
  tag: "OddHexLength",
  value,
})

export const InvalidHexDigit = (value: {
  readonly offset: number
}): HexDecodeError => ({ tag: "InvalidHexDigit", value })

const HEX_DIGITS = "0123456789abcdef"
const HEX_CODES = new Uint8Array(16)
const HEX_DECODE = new Int8Array(128).fill(-1)

for (let index = 0; index < 16; index += 1) {
  HEX_CODES[index] = HEX_DIGITS.charCodeAt(index)
}
for (let code = 0x30; code <= 0x39; code += 1) HEX_DECODE[code] = code - 0x30
for (let code = 0x41; code <= 0x46; code += 1)
  HEX_DECODE[code] = code - 0x41 + 10
for (let code = 0x61; code <= 0x66; code += 1)
  HEX_DECODE[code] = code - 0x61 + 10

const asciiDecoder = new TextDecoder()

export function encode(bytes: Bytes): string {
  const len = bytes.length
  if (len === 0) return ""
  const output = new Uint8Array(len * 2)
  for (let index = 0, outIndex = 0; index < len; index += 1, outIndex += 2) {
    const value = bytes[index] as number
    output[outIndex] = HEX_CODES[value >>> 4] as number
    output[outIndex + 1] = HEX_CODES[value & 0x0f] as number
  }
  return asciiDecoder.decode(output)
}

export function decode(text: string): Either<HexDecodeError, Bytes> {
  const len = text.length
  if (len === 0) return Right(new Uint8Array(0) as Bytes)
  if ((len & 1) !== 0) return decodeSlow(text)

  const output = new Uint8Array(len / 2)
  for (let index = 0, outIndex = 0; index < len; index += 2, outIndex += 1) {
    const c0 = text.charCodeAt(index)
    const c1 = text.charCodeAt(index + 1)
    if ((c0 | c1) >= 128) return decodeSlow(text)
    const high = HEX_DECODE[c0] as number
    const low = HEX_DECODE[c1] as number
    if ((high | low) < 0) return decodeSlow(text)
    output[outIndex] = (high << 4) | low
  }
  return Right(output as Bytes)
}

function decodeSlow(text: string): Either<HexDecodeError, Bytes> {
  const length = utf8Length(text)
  if (length % 2 !== 0) return Left(OddHexLength(length))

  const output = new Uint8Array(length / 2)
  for (let index = 0; index < text.length; index += 2) {
    const c0 = text.charCodeAt(index)
    const high = c0 < 128 ? (HEX_DECODE[c0] as number) : -1
    if (high < 0) return Left(InvalidHexDigit({ offset: index }))
    const c1 = text.charCodeAt(index + 1)
    const low = c1 < 128 ? (HEX_DECODE[c1] as number) : -1
    if (low < 0) return Left(InvalidHexDigit({ offset: index + 1 }))
    output[index / 2] = (high << 4) | low
  }
  return Right(output as Bytes)
}

function utf8Length(text: string): number {
  let length = 0
  for (const scalar of text) length += utf8Width(scalar.codePointAt(0)!)
  return length
}

export const hexDecodeErrorEq: Eq<HexDecodeError> =
  /* @__PURE__ */ Object.freeze({
    eq:
      (left) =>
      (right): boolean =>
        left.tag === right.tag &&
        (left.tag === "OddHexLength"
          ? right.tag === "OddHexLength" && left.value === right.value
          : right.tag === "InvalidHexDigit" &&
            left.value.offset === right.value.offset),
  })
