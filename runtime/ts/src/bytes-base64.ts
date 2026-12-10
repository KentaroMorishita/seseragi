import type { Bytes } from "./bytes"
import type { Eq } from "./equality"
import { type Either, Left, Right } from "./sum"
import { utf8Width } from "./text-core"

export type Base64DecodeError =
  | {
      readonly tag: "InvalidBase64Length"
      readonly value: number
    }
  | {
      readonly tag: "InvalidBase64Digit"
      readonly value: { readonly offset: number }
    }
  | {
      readonly tag: "InvalidBase64Padding"
      readonly value: { readonly offset: number }
    }
  | {
      readonly tag: "NonCanonicalBase64Bits"
      readonly value: { readonly offset: number }
    }

export const InvalidBase64Length = (value: number): Base64DecodeError => ({
  tag: "InvalidBase64Length",
  value,
})

export const InvalidBase64Digit = (value: {
  readonly offset: number
}): Base64DecodeError => ({ tag: "InvalidBase64Digit", value })

export const InvalidBase64Padding = (value: {
  readonly offset: number
}): Base64DecodeError => ({ tag: "InvalidBase64Padding", value })

export const NonCanonicalBase64Bits = (value: {
  readonly offset: number
}): Base64DecodeError => ({ tag: "NonCanonicalBase64Bits", value })

const STANDARD_ALPHABET =
  "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"
const URL_ALPHABET =
  "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_"

const STANDARD_CODES = new Uint8Array(64)
const URL_CODES = new Uint8Array(64)
const STANDARD_DECODE = new Int8Array(128).fill(-1)
const URL_DECODE = new Int8Array(128).fill(-1)

for (let index = 0; index < 64; index += 1) {
  const stdCode = STANDARD_ALPHABET.charCodeAt(index)
  const urlCode = URL_ALPHABET.charCodeAt(index)
  STANDARD_CODES[index] = stdCode
  URL_CODES[index] = urlCode
  STANDARD_DECODE[stdCode] = index
  URL_DECODE[urlCode] = index
}

const asciiDecoder = new TextDecoder()

export function encode(bytes: Bytes): string {
  return encodeWithTable(bytes, STANDARD_CODES, true)
}

export function encodeUrl(bytes: Bytes): string {
  return encodeWithTable(bytes, URL_CODES, false)
}

function encodeWithTable(
  bytes: Bytes,
  table: Uint8Array,
  padded: boolean
): string {
  const len = bytes.length
  if (len === 0) return ""
  const rem = len % 3
  const fullLen = len - rem
  const outLen = padded
    ? Math.floor((len + 2) / 3) * 4
    : (fullLen / 3) * 4 + (rem === 0 ? 0 : rem + 1)
  const output = new Uint8Array(outLen)
  let outIndex = 0
  for (let index = 0; index < fullLen; index += 3) {
    const first = bytes[index] as number
    const second = bytes[index + 1] as number
    const third = bytes[index + 2] as number
    output[outIndex] = table[first >>> 2] as number
    output[outIndex + 1] = table[
      ((first & 0x03) << 4) | (second >>> 4)
    ] as number
    output[outIndex + 2] = table[
      ((second & 0x0f) << 2) | (third >>> 6)
    ] as number
    output[outIndex + 3] = table[third & 0x3f] as number
    outIndex += 4
  }
  if (rem === 1) {
    const first = bytes[fullLen] as number
    output[outIndex] = table[first >>> 2] as number
    output[outIndex + 1] = table[(first & 0x03) << 4] as number
    if (padded) {
      output[outIndex + 2] = 0x3d
      output[outIndex + 3] = 0x3d
    }
  } else if (rem === 2) {
    const first = bytes[fullLen] as number
    const second = bytes[fullLen + 1] as number
    output[outIndex] = table[first >>> 2] as number
    output[outIndex + 1] = table[
      ((first & 0x03) << 4) | (second >>> 4)
    ] as number
    output[outIndex + 2] = table[(second & 0x0f) << 2] as number
    if (padded) {
      output[outIndex + 3] = 0x3d
    }
  }
  return asciiDecoder.decode(output)
}

export function decode(text: string): Either<Base64DecodeError, Bytes> {
  const len = text.length
  if (len === 0) return Right(new Uint8Array(0) as Bytes)
  if ((len & 3) !== 0) return decodeSlow(text, false)

  let pad = 0
  if (text.charCodeAt(len - 1) === 0x3d) {
    pad = text.charCodeAt(len - 2) === 0x3d ? 2 : 1
  }
  const fullEnd = pad === 0 ? len : len - 4
  const output = new Uint8Array((len / 4) * 3 - pad)
  let outIndex = 0

  for (let index = 0; index < fullEnd; index += 4) {
    const c0 = text.charCodeAt(index)
    const c1 = text.charCodeAt(index + 1)
    const c2 = text.charCodeAt(index + 2)
    const c3 = text.charCodeAt(index + 3)
    if ((c0 | c1 | c2 | c3) >= 128) return decodeSlow(text, false)
    const v0 = STANDARD_DECODE[c0] as number
    const v1 = STANDARD_DECODE[c1] as number
    const v2 = STANDARD_DECODE[c2] as number
    const v3 = STANDARD_DECODE[c3] as number
    if ((v0 | v1 | v2 | v3) < 0) return decodeSlow(text, false)
    output[outIndex] = (v0 << 2) | (v1 >>> 4)
    output[outIndex + 1] = ((v1 & 0x0f) << 4) | (v2 >>> 2)
    output[outIndex + 2] = ((v2 & 0x03) << 6) | v3
    outIndex += 3
  }

  if (pad === 2) {
    const c0 = text.charCodeAt(fullEnd)
    const c1 = text.charCodeAt(fullEnd + 1)
    if ((c0 | c1) >= 128) return decodeSlow(text, false)
    const v0 = STANDARD_DECODE[c0] as number
    const v1 = STANDARD_DECODE[c1] as number
    if ((v0 | v1) < 0) return decodeSlow(text, false)
    if ((v1 & 0x0f) !== 0) {
      return Left(NonCanonicalBase64Bits({ offset: fullEnd + 1 }))
    }
    output[outIndex] = (v0 << 2) | (v1 >>> 4)
  } else if (pad === 1) {
    const c0 = text.charCodeAt(fullEnd)
    const c1 = text.charCodeAt(fullEnd + 1)
    const c2 = text.charCodeAt(fullEnd + 2)
    if ((c0 | c1 | c2) >= 128) return decodeSlow(text, false)
    const v0 = STANDARD_DECODE[c0] as number
    const v1 = STANDARD_DECODE[c1] as number
    const v2 = STANDARD_DECODE[c2] as number
    if ((v0 | v1 | v2) < 0) return decodeSlow(text, false)
    if ((v2 & 0x03) !== 0) {
      return Left(NonCanonicalBase64Bits({ offset: fullEnd + 2 }))
    }
    output[outIndex] = (v0 << 2) | (v1 >>> 4)
    output[outIndex + 1] = ((v1 & 0x0f) << 4) | (v2 >>> 2)
  }

  return Right(output as Bytes)
}

export function decodeUrl(text: string): Either<Base64DecodeError, Bytes> {
  const len = text.length
  if (len === 0) return Right(new Uint8Array(0) as Bytes)
  const rem = len & 3
  if (rem === 1) return decodeSlow(text, true)

  const fullEnd = len - rem
  const output = new Uint8Array((fullEnd / 4) * 3 + (rem === 0 ? 0 : rem - 1))
  let outIndex = 0

  for (let index = 0; index < fullEnd; index += 4) {
    const c0 = text.charCodeAt(index)
    const c1 = text.charCodeAt(index + 1)
    const c2 = text.charCodeAt(index + 2)
    const c3 = text.charCodeAt(index + 3)
    if ((c0 | c1 | c2 | c3) >= 128) return decodeSlow(text, true)
    const v0 = URL_DECODE[c0] as number
    const v1 = URL_DECODE[c1] as number
    const v2 = URL_DECODE[c2] as number
    const v3 = URL_DECODE[c3] as number
    if ((v0 | v1 | v2 | v3) < 0) return decodeSlow(text, true)
    output[outIndex] = (v0 << 2) | (v1 >>> 4)
    output[outIndex + 1] = ((v1 & 0x0f) << 4) | (v2 >>> 2)
    output[outIndex + 2] = ((v2 & 0x03) << 6) | v3
    outIndex += 3
  }

  if (rem === 2) {
    const c0 = text.charCodeAt(fullEnd)
    const c1 = text.charCodeAt(fullEnd + 1)
    if ((c0 | c1) >= 128) return decodeSlow(text, true)
    const v0 = URL_DECODE[c0] as number
    const v1 = URL_DECODE[c1] as number
    if ((v0 | v1) < 0) return decodeSlow(text, true)
    if ((v1 & 0x0f) !== 0) {
      return Left(NonCanonicalBase64Bits({ offset: fullEnd + 1 }))
    }
    output[outIndex] = (v0 << 2) | (v1 >>> 4)
  } else if (rem === 3) {
    const c0 = text.charCodeAt(fullEnd)
    const c1 = text.charCodeAt(fullEnd + 1)
    const c2 = text.charCodeAt(fullEnd + 2)
    if ((c0 | c1 | c2) >= 128) return decodeSlow(text, true)
    const v0 = URL_DECODE[c0] as number
    const v1 = URL_DECODE[c1] as number
    const v2 = URL_DECODE[c2] as number
    if ((v0 | v1 | v2) < 0) return decodeSlow(text, true)
    if ((v2 & 0x03) !== 0) {
      return Left(NonCanonicalBase64Bits({ offset: fullEnd + 2 }))
    }
    output[outIndex] = (v0 << 2) | (v1 >>> 4)
    output[outIndex + 1] = ((v1 & 0x0f) << 4) | (v2 >>> 2)
  }

  return Right(output as Bytes)
}

function decodeSlow(
  text: string,
  urlSafe: boolean
): Either<Base64DecodeError, Bytes> {
  const length = utf8Length(text)
  if (!urlSafe && length % 4 !== 0) return Left(InvalidBase64Length(length))
  if (urlSafe && length % 4 === 1) return Left(InvalidBase64Length(length))
  return decodeValidated(text, urlSafe)
}

function decodeValidated(
  text: string,
  urlSafe: boolean
): Either<Base64DecodeError, Bytes> {
  const table = urlSafe ? URL_DECODE : STANDARD_DECODE
  const sextets: number[] = []
  let firstPadding = -1

  for (let index = 0; index < text.length; index += 1) {
    const code = text.charCodeAt(index)
    if (code === 0x3d) {
      if (urlSafe) return Left(InvalidBase64Padding({ offset: index }))
      if (firstPadding < 0) firstPadding = index
      continue
    }

    const value = code < 128 ? (table[code] as number) : -1
    if (value < 0) return Left(InvalidBase64Digit({ offset: index }))
    if (firstPadding >= 0) {
      return Left(InvalidBase64Padding({ offset: firstPadding }))
    }
    sextets.push(value)
  }

  if (!urlSafe) {
    const padding = text.length - sextets.length
    const expectedPadding =
      sextets.length % 4 === 2 ? 2 : sextets.length % 4 === 3 ? 1 : 0
    if (
      sextets.length % 4 === 1 ||
      padding > 2 ||
      padding !== expectedPadding
    ) {
      return Left(
        InvalidBase64Padding({
          offset: firstPadding < 0 ? text.length : firstPadding,
        })
      )
    }
  }

  const remainder = sextets.length % 4
  const lastOffset = sextets.length - 1
  if (remainder === 2 && ((sextets.at(-1) as number) & 0x0f) !== 0) {
    return Left(NonCanonicalBase64Bits({ offset: lastOffset }))
  }
  if (remainder === 3 && ((sextets.at(-1) as number) & 0x03) !== 0) {
    return Left(NonCanonicalBase64Bits({ offset: lastOffset }))
  }

  const output = new Uint8Array(Math.floor((sextets.length * 6) / 8))
  let bits = 0
  let buffer = 0
  let outputIndex = 0
  for (const sextet of sextets) {
    buffer = (buffer << 6) | sextet
    bits += 6
    if (bits < 8) continue
    bits -= 8
    output[outputIndex] = (buffer >>> bits) & 0xff
    outputIndex += 1
    buffer &= (1 << bits) - 1
  }
  return Right(output as Bytes)
}

function utf8Length(text: string): number {
  let length = 0
  for (const scalar of text) length += utf8Width(scalar.codePointAt(0)!)
  return length
}

export const base64DecodeErrorEq: Eq<Base64DecodeError> =
  /* @__PURE__ */ Object.freeze({
    eq:
      (left) =>
      (right): boolean => {
        if (left.tag !== right.tag) return false
        if (left.tag === "InvalidBase64Length") {
          return (
            right.tag === "InvalidBase64Length" && left.value === right.value
          )
        }
        return (
          right.tag !== "InvalidBase64Length" &&
          left.value.offset === right.value.offset
        )
      },
  })
