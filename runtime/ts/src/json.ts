import { arrayIterable } from "./array"
import type { RuntimeDictionary } from "./collection"
import {
  type Decimal,
  format as decimalFormat,
  fromInt as decimalFromInt,
  parse as decimalParse,
  toIntExact as decimalToIntExact,
} from "./decimal"
import type { Unit } from "./effect"
import { type Eq, stringEq } from "./equality"
import { type Hash, stringHash } from "./hash"
import type { List } from "./list"
import { toArray as listToArray } from "./list"
import * as maps from "./map"
import * as sets from "./set"
import { type Either, Just, Left, type Maybe, Nothing, Right } from "./sum"

export type JsonMap<Key = string, Value = Json> = maps.Map<Key, Value>

export type Json =
  | Readonly<{ readonly tag: "JsonNull" }>
  | Readonly<{ readonly tag: "JsonBool"; readonly value: boolean }>
  | Readonly<{ readonly tag: "JsonNumber"; readonly value: Decimal }>
  | Readonly<{ readonly tag: "JsonString"; readonly value: string }>
  | Readonly<{ readonly tag: "JsonArray"; readonly value: ReadonlyArray<Json> }>
  | Readonly<{
      readonly tag: "JsonObject"
      readonly value: JsonMap<string, Json>
    }>

export type JsonPathSegment =
  | Readonly<{ readonly tag: "JsonField"; readonly value: string }>
  | Readonly<{ readonly tag: "JsonIndex"; readonly value: number }>

export type DecodeErrorKind =
  | Readonly<{ readonly tag: "ExpectedJsonType"; readonly value: string }>
  | Readonly<{ readonly tag: "MissingJsonField"; readonly value: string }>
  | Readonly<{ readonly tag: "UnknownJsonField"; readonly value: string }>
  | Readonly<{ readonly tag: "UnknownJsonTag"; readonly value: string }>
  | Readonly<{ readonly tag: "InvalidJsonValue"; readonly value: string }>

export type DecodeError = Readonly<{
  readonly path: ReadonlyArray<JsonPathSegment>
  readonly kind: DecodeErrorKind
}>

export type JsonParseError =
  | Readonly<{
      readonly tag: "InvalidJsonSyntax"
      readonly value: Readonly<{
        readonly offset: number
        readonly message: string
      }>
    }>
  | Readonly<{
      readonly tag: "DuplicateJsonField"
      readonly value: Readonly<{
        readonly path: ReadonlyArray<JsonPathSegment>
        readonly field: string
      }>
    }>

export type JsonReadError =
  | Readonly<{
      readonly tag: "JsonSyntaxFailure"
      readonly value: JsonParseError
    }>
  | Readonly<{ readonly tag: "JsonDecodeFailure"; readonly value: DecodeError }>

export type Decoder<A> = (value: Json) => Either<DecodeError, A>
export type Encoder<A> = (value: A) => Json

export type JsonEncode<A> = Readonly<{ readonly encodeJson: Encoder<A> }>
export type JsonDecode<A> = Readonly<{ readonly decodeJson: Decoder<A> }>

export const JsonNull: Json = /* @__PURE__ */ Object.freeze({ tag: "JsonNull" })
export const JsonBool = (value: boolean): Json => ({ tag: "JsonBool", value })
export const JsonNumber = (value: Decimal): Json => ({
  tag: "JsonNumber",
  value,
})
export const JsonString = (value: string): Json => ({
  tag: "JsonString",
  value,
})
export const JsonArray = (value: ReadonlyArray<Json>): Json => ({
  tag: "JsonArray",
  value,
})
export const JsonObject = (value: JsonMap<string, Json>): Json => ({
  tag: "JsonObject",
  value,
})

/** Public JsonObject uses the canonical Map; parser/encoder internals build it
 * from ordered fields without exposing a second collection representation. */
const jsonObjectFromEntries = (
  entries: ReadonlyArray<readonly [string, Json]>
): Json =>
  JsonObject(maps.fromEntries(arrayIterable, stringEq, stringHash, entries))

export const JsonField = (value: string): JsonPathSegment => ({
  tag: "JsonField",
  value,
})
export const JsonIndex = (value: number): JsonPathSegment => ({
  tag: "JsonIndex",
  value,
})

export const ExpectedJsonType = (value: string): DecodeErrorKind => ({
  tag: "ExpectedJsonType",
  value,
})
export const MissingJsonField = (value: string): DecodeErrorKind => ({
  tag: "MissingJsonField",
  value,
})
export const UnknownJsonField = (value: string): DecodeErrorKind => ({
  tag: "UnknownJsonField",
  value,
})
export const UnknownJsonTag = (value: string): DecodeErrorKind => ({
  tag: "UnknownJsonTag",
  value,
})
export const InvalidJsonValue = (value: string): DecodeErrorKind => ({
  tag: "InvalidJsonValue",
  value,
})

export const InvalidJsonSyntax = (value: {
  readonly offset: number
  readonly message: string
}): JsonParseError => ({ tag: "InvalidJsonSyntax", value })
export const DuplicateJsonField = (value: {
  readonly path: ReadonlyArray<JsonPathSegment>
  readonly field: string
}): JsonParseError => ({ tag: "DuplicateJsonField", value })
export const JsonSyntaxFailure = (value: JsonParseError): JsonReadError => ({
  tag: "JsonSyntaxFailure",
  value,
})
export const JsonDecodeFailure = (value: DecodeError): JsonReadError => ({
  tag: "JsonDecodeFailure",
  value,
})

function decodeError(kind: DecodeErrorKind): Either<DecodeError, never> {
  return Left({ path: [], kind })
}

function prependPath(
  segment: JsonPathSegment,
  result: Either<DecodeError, never>
): Either<DecodeError, never> {
  return Left({
    path: [segment, ...result.value.path],
    kind: result.value.kind,
  })
}

export function decimalFromCanonical(source: string): Decimal {
  const parsed = decimalParse(source)
  if (parsed.tag === "Left") throw new Error(`invalid JSON number: ${source}`)
  return parsed.value
}

export function decimalToCanonical(value: Decimal): string {
  return decimalFormat(value)
}

const jsonEncoder = new TextEncoder()

function isAsciiDigit(unit: number): boolean {
  return unit >= 0x30 && unit <= 0x39
}

function hexDigitValue(unit: number): number {
  if (unit >= 0x30 && unit <= 0x39) return unit - 0x30
  if (unit >= 0x41 && unit <= 0x46) return unit - 0x37
  if (unit >= 0x61 && unit <= 0x66) return unit - 0x57
  return -1
}

class ParseFailure {
  constructor(readonly error: JsonParseError) {}
}

class Parser {
  private index = 0
  private readonly path: Array<string | number> = []

  constructor(private readonly source: string) {}

  parse(): Json {
    this.skipWhitespace()
    const result = this.value()
    this.skipWhitespace()
    if (this.index !== this.source.length) {
      this.fail("unexpected trailing input")
    }
    return result
  }

  private materializePath(): ReadonlyArray<JsonPathSegment> {
    return this.path.map((segment) =>
      typeof segment === "number" ? JsonIndex(segment) : JsonField(segment)
    )
  }

  private byteOffset(index = this.index): number {
    return jsonEncoder.encode(this.source.slice(0, index)).length
  }

  private fail(message: string, index = this.index): never {
    throw new ParseFailure(
      InvalidJsonSyntax({ offset: this.byteOffset(index), message })
    )
  }

  private skipWhitespace(): void {
    const source = this.source
    const length = source.length
    let index = this.index
    while (index < length) {
      const unit = source.charCodeAt(index)
      if (unit === 0x20 || unit === 0x09 || unit === 0x0a || unit === 0x0d) {
        index += 1
      } else {
        break
      }
    }
    this.index = index
  }

  private value(): Json {
    if (this.index >= this.source.length) {
      this.fail("expected JSON value")
    }
    const unit = this.source.charCodeAt(this.index)
    if (unit === 0x22) return JsonString(this.string())
    if (unit === 0x5b) return this.array()
    if (unit === 0x7b) return this.object()
    if (unit === 0x74) return this.literal("true", JsonBool(true))
    if (unit === 0x66) return this.literal("false", JsonBool(false))
    if (unit === 0x6e) return this.literal("null", JsonNull)
    if (unit === 0x2d || isAsciiDigit(unit)) {
      return JsonNumber(this.number())
    }
    this.fail("invalid JSON value")
  }

  private literal(text: string, value: Json): Json {
    if (!this.source.startsWith(text, this.index)) {
      this.fail(`expected ${text}`)
    }
    this.index += text.length
    return value
  }

  private number(): Decimal {
    const source = this.source
    const length = source.length
    const start = this.index
    let index = start
    if (index < length && source.charCodeAt(index) === 0x2d) index += 1
    if (index < length && source.charCodeAt(index) === 0x30) {
      index += 1
      if (index < length && isAsciiDigit(source.charCodeAt(index))) {
        this.index = index
        this.fail("leading zero in JSON number")
      }
    } else if (
      index < length &&
      source.charCodeAt(index) >= 0x31 &&
      source.charCodeAt(index) <= 0x39
    ) {
      index += 1
      while (index < length && isAsciiDigit(source.charCodeAt(index))) {
        index += 1
      }
    } else {
      this.index = index
      this.fail("expected digit in JSON number")
    }
    if (index < length && source.charCodeAt(index) === 0x2e) {
      index += 1
      if (index >= length || !isAsciiDigit(source.charCodeAt(index))) {
        this.index = index
        this.fail("expected digit after decimal point")
      }
      index += 1
      while (index < length && isAsciiDigit(source.charCodeAt(index))) {
        index += 1
      }
    }
    if (
      index < length &&
      (source.charCodeAt(index) === 0x65 || source.charCodeAt(index) === 0x45)
    ) {
      index += 1
      if (
        index < length &&
        (source.charCodeAt(index) === 0x2b || source.charCodeAt(index) === 0x2d)
      ) {
        index += 1
      }
      if (index >= length || !isAsciiDigit(source.charCodeAt(index))) {
        this.index = index
        this.fail("expected exponent digit")
      }
      index += 1
      while (index < length && isAsciiDigit(source.charCodeAt(index))) {
        index += 1
      }
    }
    this.index = index
    return decimalFromCanonical(source.slice(start, index))
  }

  private string(): string {
    const source = this.source
    const length = source.length
    let index = this.index + 1
    let chunkStart = index
    let result: string | undefined
    while (index < length) {
      const code = source.charCodeAt(index)
      if (code === 0x22) {
        const slice = source.slice(chunkStart, index)
        this.index = index + 1
        return result === undefined ? slice : result + slice
      }
      if (code === 0x5c) {
        const prefix = source.slice(chunkStart, index)
        this.index = index
        const escaped = this.escape()
        result =
          result === undefined ? prefix + escaped : result + prefix + escaped
        index = this.index
        chunkStart = index
        continue
      }
      if (code <= 0x1f) {
        this.index = index
        this.fail("unescaped control character")
      }
      if (code >= 0xd800 && code <= 0xdbff) {
        const low = source.charCodeAt(index + 1)
        if (low < 0xdc00 || low > 0xdfff) {
          this.index = index
          this.fail("unpaired high surrogate")
        }
        index += 2
        continue
      }
      if (code >= 0xdc00 && code <= 0xdfff) {
        this.index = index
        this.fail("unpaired low surrogate")
      }
      index += 1
    }
    this.index = index
    this.fail("unterminated JSON string")
  }

  private escape(): string {
    const escapeStart = this.index
    this.index += 1
    const character = this.source[this.index]
    this.index += 1
    switch (character) {
      case '"':
      case "\\":
      case "/":
        return character
      case "b":
        return "\b"
      case "f":
        return "\f"
      case "n":
        return "\n"
      case "r":
        return "\r"
      case "t":
        return "\t"
      case "u": {
        const first = this.hexCodeUnit(escapeStart)
        if (first >= 0xd800 && first <= 0xdbff) {
          if (!this.source.startsWith("\\u", this.index)) {
            this.fail("unpaired escaped high surrogate", escapeStart)
          }
          this.index += 2
          const second = this.hexCodeUnit(escapeStart)
          if (second < 0xdc00 || second > 0xdfff) {
            this.fail("unpaired escaped high surrogate", escapeStart)
          }
          return String.fromCodePoint(
            0x10000 + ((first - 0xd800) << 10) + second - 0xdc00
          )
        }
        if (first >= 0xdc00 && first <= 0xdfff) {
          this.fail("unpaired escaped low surrogate", escapeStart)
        }
        return String.fromCharCode(first)
      }
      default:
        this.fail("invalid JSON escape", escapeStart)
    }
  }

  private hexCodeUnit(escapeStart: number): number {
    const source = this.source
    if (this.index + 4 > source.length) {
      this.fail("invalid Unicode escape", escapeStart)
    }
    const d0 = hexDigitValue(source.charCodeAt(this.index))
    const d1 = hexDigitValue(source.charCodeAt(this.index + 1))
    const d2 = hexDigitValue(source.charCodeAt(this.index + 2))
    const d3 = hexDigitValue(source.charCodeAt(this.index + 3))
    if ((d0 | d1 | d2 | d3) < 0) {
      this.fail("invalid Unicode escape", escapeStart)
    }
    this.index += 4
    return (d0 << 12) | (d1 << 8) | (d2 << 4) | d3
  }

  private array(): Json {
    this.index += 1
    this.skipWhitespace()
    const values: Json[] = []
    if (this.source.charCodeAt(this.index) === 0x5d) {
      this.index += 1
      return JsonArray(values)
    }
    while (true) {
      this.path.push(values.length)
      const element = this.value()
      this.path.pop()
      values.push(element)
      this.skipWhitespace()
      const next = this.source.charCodeAt(this.index)
      if (next === 0x5d) {
        this.index += 1
        return JsonArray(values)
      }
      if (next !== 0x2c) this.fail("expected ',' or ']'")
      this.index += 1
      this.skipWhitespace()
      if (this.source.charCodeAt(this.index) === 0x5d) {
        this.fail("trailing array comma")
      }
    }
  }

  private object(): Json {
    this.index += 1
    this.skipWhitespace()
    const entries: Array<readonly [string, Json]> = []
    const names = new Set<string>()
    if (this.source.charCodeAt(this.index) === 0x7d) {
      this.index += 1
      return jsonObjectFromEntries(entries)
    }
    while (true) {
      if (this.source.charCodeAt(this.index) !== 0x22) {
        this.fail("expected object field")
      }
      const name = this.string()
      if (names.has(name)) {
        throw new ParseFailure(
          DuplicateJsonField({ path: this.materializePath(), field: name })
        )
      }
      names.add(name)
      this.skipWhitespace()
      if (this.source.charCodeAt(this.index) !== 0x3a) {
        this.fail("expected ':'")
      }
      this.index += 1
      this.skipWhitespace()
      this.path.push(name)
      const fieldValue = this.value()
      this.path.pop()
      entries.push([name, fieldValue])
      this.skipWhitespace()
      const next = this.source.charCodeAt(this.index)
      if (next === 0x7d) {
        this.index += 1
        return jsonObjectFromEntries(entries)
      }
      if (next !== 0x2c) this.fail("expected ',' or '}'")
      this.index += 1
      this.skipWhitespace()
      if (this.source.charCodeAt(this.index) === 0x7d) {
        this.fail("trailing object comma")
      }
    }
  }
}

export function parse(text: string): Either<JsonParseError, Json> {
  try {
    return Right(new Parser(text).parse())
  } catch (error) {
    if (error instanceof ParseFailure) return Left(error.error)
    throw error
  }
}

function escapeString(value: string): string {
  const length = value.length
  let chunkStart = 0
  let result: string | undefined
  for (let index = 0; index < length; index++) {
    const code = value.charCodeAt(index)
    let replacement: string | undefined
    if (code === 0x22) {
      replacement = '\\"'
    } else if (code === 0x5c) {
      replacement = "\\\\"
    } else if (code <= 0x1f) {
      switch (code) {
        case 0x08:
          replacement = "\\b"
          break
        case 0x09:
          replacement = "\\t"
          break
        case 0x0a:
          replacement = "\\n"
          break
        case 0x0c:
          replacement = "\\f"
          break
        case 0x0d:
          replacement = "\\r"
          break
        default:
          replacement = `\\u${code.toString(16).toUpperCase().padStart(4, "0")}`
      }
    } else if (code >= 0xd800 && code <= 0xdbff) {
      const next = value.charCodeAt(index + 1)
      if (next >= 0xdc00 && next <= 0xdfff) {
        index += 1
        continue
      }
      throw new Error("JsonString contains an unpaired surrogate")
    } else if (code >= 0xdc00 && code <= 0xdfff) {
      throw new Error("JsonString contains an unpaired surrogate")
    }
    if (replacement !== undefined) {
      const prefix = value.slice(chunkStart, index)
      result =
        result === undefined
          ? `"${prefix}${replacement}`
          : `${result}${prefix}${replacement}`
      chunkStart = index + 1
    }
  }
  if (result === undefined) return `"${value}"`
  return `${result}${value.slice(chunkStart)}"`
}

export function stringify(value: Json): string {
  switch (value.tag) {
    case "JsonNull":
      return "null"
    case "JsonBool":
      return value.value ? "true" : "false"
    case "JsonNumber":
      return decimalToCanonical(value.value)
    case "JsonString":
      return escapeString(value.value)
    case "JsonArray": {
      const items = value.value
      const length = items.length
      if (length === 0) return "[]"
      let output = `[${stringify(items[0]!)}`
      for (let index = 1; index < length; index += 1) {
        output += `,${stringify(items[index]!)}`
      }
      return `${output}]`
    }
    case "JsonObject": {
      const entries = maps.entries(value.value)
      const length = entries.length
      if (length === 0) return "{}"
      const first = entries[0]!
      let output = `{${escapeString(first[0])}:${stringify(first[1])}`
      for (let index = 1; index < length; index += 1) {
        const entry = entries[index]!
        output += `,${escapeString(entry[0])}:${stringify(entry[1])}`
      }
      return `${output}}`
    }
  }
}

function objectEntries(
  value: Json
): Either<DecodeError, ReadonlyArray<readonly [string, Json]>> {
  return value.tag === "JsonObject"
    ? Right(maps.entries(value.value))
    : decodeError(ExpectedJsonType("object"))
}

export function field<A>(name: string, decoder: Decoder<A>): Decoder<A> {
  return (value) => {
    const object = objectEntries(value)
    if (object.tag === "Left") return object
    const entry = object.value.find(([fieldName]) => fieldName === name)
    if (entry === undefined) return decodeError(MissingJsonField(name))
    const decoded = decoder(entry[1])
    return decoded.tag === "Left"
      ? prependPath(JsonField(name), decoded)
      : decoded
  }
}

export function optionalField<A>(
  name: string,
  decoder: Decoder<A>
): Decoder<Maybe<A>> {
  return (value) => {
    const object = objectEntries(value)
    if (object.tag === "Left") return object
    const entry = object.value.find(([fieldName]) => fieldName === name)
    if (entry === undefined) return Right(Nothing)
    const decoded = decoder(entry[1])
    return decoded.tag === "Left"
      ? prependPath(JsonField(name), decoded)
      : Right(Just(decoded.value))
  }
}

export function index<A>(position: number, decoder: Decoder<A>): Decoder<A> {
  return (value) => {
    if (value.tag !== "JsonArray") return decodeError(ExpectedJsonType("array"))
    if (position < 0 || position >= value.value.length) {
      return decodeError(InvalidJsonValue(`missing array index ${position}`))
    }
    const decoded = decoder(value.value[position] as Json)
    return decoded.tag === "Left"
      ? prependPath(JsonIndex(position), decoded)
      : decoded
  }
}

export function array<A>(decoder: Decoder<A>): Decoder<ReadonlyArray<A>> {
  return (value) => {
    if (value.tag !== "JsonArray") return decodeError(ExpectedJsonType("array"))
    const result: A[] = []
    for (let position = 0; position < value.value.length; position += 1) {
      const decoded = decoder(value.value[position] as Json)
      if (decoded.tag === "Left") {
        return prependPath(JsonIndex(position), decoded)
      }
      result.push(decoded.value)
    }
    return Right(result)
  }
}

export function record<A>(
  fields: ReadonlyArray<readonly [string, Decoder<A>]>
): Decoder<ReadonlyArray<readonly [string, A]>> {
  return (value) => {
    if (value.tag !== "JsonObject")
      return decodeError(ExpectedJsonType("object"))
    const expected = new Set(fields.map(([name]) => name))
    const unknown = maps
      .entries(value.value)
      .find(([name]) => !expected.has(name))
    if (unknown !== undefined) return decodeError(UnknownJsonField(unknown[0]))
    const result: Array<readonly [string, A]> = []
    for (const [name, decoder] of fields) {
      const decoded = field(name, decoder)(value)
      if (decoded.tag === "Left") return decoded
      result.push([name, decoded.value])
    }
    return Right(result)
  }
}

export function oneOf<A>(decoders: ReadonlyArray<Decoder<A>>): Decoder<A> {
  return (value) => {
    let last: Either<DecodeError, A> | undefined
    for (const decoder of decoders) {
      const decoded = decoder(value)
      if (decoded.tag === "Right") return decoded
      last = decoded
    }
    return last ?? decodeError(InvalidJsonValue("no JSON decoder matched"))
  }
}

export function map<A, B>(
  transform: (value: A) => B,
  decoder: Decoder<A>
): Decoder<B> {
  return (value) => {
    const decoded = decoder(value)
    return decoded.tag === "Left" ? decoded : Right(transform(decoded.value))
  }
}

export function flatMap<A, B>(
  transform: (value: A) => Decoder<B>,
  decoder: Decoder<A>
): Decoder<B> {
  return (value) => {
    const decoded = decoder(value)
    return decoded.tag === "Left" ? decoded : transform(decoded.value)(value)
  }
}

export function encodeString<A>(value: A, dictionary: JsonEncode<A>): string {
  return stringify(dictionary.encodeJson(value))
}

export function decodeString<A>(
  text: string,
  dictionary: JsonDecode<A>
): Either<JsonReadError, A> {
  const parsed = parse(text)
  if (parsed.tag === "Left") return Left(JsonSyntaxFailure(parsed.value))
  const decoded = dictionary.decodeJson(parsed.value)
  return decoded.tag === "Left"
    ? Left(JsonDecodeFailure(decoded.value))
    : decoded
}

const expect =
  <A>(tag: Json["tag"], project: (value: Json) => A): Decoder<A> =>
  (value) =>
    value.tag === tag
      ? Right(project(value))
      : decodeError(ExpectedJsonType(tag))

export const boolJsonEncode: JsonEncode<boolean> =
  /* @__PURE__ */ Object.freeze({
    encodeJson: JsonBool,
  })
export const boolJsonDecode: JsonDecode<boolean> =
  /* @__PURE__ */ Object.freeze({
    decodeJson: expect(
      "JsonBool",
      (value) => (value as { value: boolean }).value
    ),
  })
export const stringJsonEncode: JsonEncode<string> =
  /* @__PURE__ */ Object.freeze({
    encodeJson: JsonString,
  })
export const stringJsonDecode: JsonDecode<string> =
  /* @__PURE__ */ Object.freeze({
    decodeJson: expect(
      "JsonString",
      (value) => (value as { value: string }).value
    ),
  })
export const intJsonEncode: JsonEncode<number> = /* @__PURE__ */ Object.freeze({
  encodeJson: (value) => JsonNumber(decimalFromInt(value)),
})

function decimalToSafeInt(value: Decimal): Either<DecodeError, number> {
  const converted = decimalToIntExact(value)
  if (converted.tag === "Right") return converted
  return converted.value.tag === "DecimalNotIntegral"
    ? decodeError(InvalidJsonValue("expected integer"))
    : decodeError(InvalidJsonValue("integer is outside the safe Int range"))
}

export const intJsonDecode: JsonDecode<number> = /* @__PURE__ */ Object.freeze({
  decodeJson: (value) => {
    if (value.tag !== "JsonNumber")
      return decodeError(ExpectedJsonType("number"))
    return decimalToSafeInt(value.value)
  },
})
export const decimalJsonEncode: JsonEncode<Decimal> =
  /* @__PURE__ */ Object.freeze({
    encodeJson: JsonNumber,
  })
export const decimalJsonDecode: JsonDecode<Decimal> =
  /* @__PURE__ */ Object.freeze({
    decodeJson: (value) =>
      value.tag === "JsonNumber"
        ? Right(value.value)
        : decodeError(ExpectedJsonType("number")),
  })
export const unitJsonEncode: JsonEncode<Unit> = /* @__PURE__ */ Object.freeze({
  encodeJson: () => JsonNull,
})
export const unitJsonDecode: JsonDecode<Unit> = /* @__PURE__ */ Object.freeze({
  decodeJson: (value) =>
    value.tag === "JsonNull"
      ? Right(undefined)
      : decodeError(ExpectedJsonType("null")),
})
export const jsonJsonEncode: JsonEncode<Json> = /* @__PURE__ */ Object.freeze({
  encodeJson: (value) => value,
})
export const jsonJsonDecode: JsonDecode<Json> = /* @__PURE__ */ Object.freeze({
  decodeJson: Right,
})

export const maybeJsonEncode = <A>(
  dictionary: JsonEncode<A>
): JsonEncode<Maybe<A>> =>
  Object.freeze({
    encodeJson: (value) =>
      value.tag === "Nothing" ? JsonNull : dictionary.encodeJson(value.value),
  })

export const maybeJsonDecode = <A>(
  dictionary: JsonDecode<A>
): JsonDecode<Maybe<A>> =>
  Object.freeze({
    decodeJson: (value) =>
      value.tag === "JsonNull"
        ? Right(Nothing)
        : map(Just, dictionary.decodeJson)(value),
  })

export const eitherJsonEncode = <E, A>(
  left: JsonEncode<E>,
  right: JsonEncode<A>
): JsonEncode<Either<E, A>> =>
  Object.freeze({
    encodeJson: (value) =>
      jsonObjectFromEntries([
        ["tag", JsonString(value.tag)],
        [
          "value",
          value.tag === "Left"
            ? left.encodeJson(value.value)
            : right.encodeJson(value.value),
        ],
      ]),
  })

export const eitherJsonDecode = <E, A>(
  left: JsonDecode<E>,
  right: JsonDecode<A>
): JsonDecode<Either<E, A>> =>
  Object.freeze({
    decodeJson: (value) => {
      const tag = field("tag", stringJsonDecode.decodeJson)(value)
      if (tag.tag === "Left") return tag
      if (tag.value === "Left") {
        const decoded = field("value", left.decodeJson)(value)
        return decoded.tag === "Left" ? decoded : Right(Left(decoded.value))
      }
      if (tag.value === "Right") {
        const decoded = field("value", right.decodeJson)(value)
        return decoded.tag === "Left" ? decoded : Right(Right(decoded.value))
      }
      return prependPath(
        JsonField("tag"),
        decodeError(UnknownJsonTag(tag.value))
      )
    },
  })

export const arrayJsonEncode = <A>(
  dictionary: JsonEncode<A>
): JsonEncode<ReadonlyArray<A>> =>
  Object.freeze({
    encodeJson: (values) => JsonArray(values.map(dictionary.encodeJson)),
  })
export const arrayJsonDecode = <A>(
  dictionary: JsonDecode<A>
): JsonDecode<ReadonlyArray<A>> =>
  Object.freeze({ decodeJson: array(dictionary.decodeJson) })

export const listJsonEncode = <A>(
  dictionary: JsonEncode<A>
): JsonEncode<List<A>> =>
  Object.freeze({
    encodeJson: (values) =>
      JsonArray(listToArray(values).map(dictionary.encodeJson)),
  })
export const listJsonDecode = <A>(
  dictionary: JsonDecode<A>
): JsonDecode<List<A>> =>
  Object.freeze({
    decodeJson: (value) => {
      const decoded = array(dictionary.decodeJson)(value)
      if (decoded.tag === "Left") return decoded
      let result: List<A> = { tag: "Empty" }
      for (
        let position = decoded.value.length - 1;
        position >= 0;
        position -= 1
      ) {
        result = {
          tag: "Cons",
          head: decoded.value[position] as A,
          tail: result,
        }
      }
      return Right(result)
    },
  })

export const mapJsonEncode = <K, V>(
  key: JsonEncode<K> | RuntimeDictionary,
  value: JsonEncode<V> | RuntimeDictionary
): JsonEncode<maps.Map<K, V>> =>
  Object.freeze({
    encodeJson: (source) =>
      JsonArray(
        maps
          .entries(source)
          .map(([k, v]) =>
            JsonArray([
              (key as JsonEncode<K>).encodeJson(k),
              (value as JsonEncode<V>).encodeJson(v),
            ])
          )
      ),
  })

export const mapJsonDecode = <K, V>(
  eq: Eq<K> | RuntimeDictionary,
  hash: Hash<K> | RuntimeDictionary,
  key: JsonDecode<K> | RuntimeDictionary,
  value: JsonDecode<V> | RuntimeDictionary
): JsonDecode<maps.Map<K, V>> =>
  Object.freeze({
    decodeJson: (source) => {
      const pair = tupleJsonDecode<readonly [K, V]>(
        key as JsonDecode<K>,
        value as JsonDecode<V>
      )
      const decoded = array(pair.decodeJson)(source)
      return decoded.tag === "Left"
        ? decoded
        : Right(maps.fromEntries(arrayIterable, eq, hash, decoded.value))
    },
  })

export const setJsonEncode = <A>(
  element: JsonEncode<A> | RuntimeDictionary
): JsonEncode<sets.Set<A>> =>
  Object.freeze({
    encodeJson: (source) =>
      JsonArray(
        sets.toArray(source).map((element as JsonEncode<A>).encodeJson)
      ),
  })

export const setJsonDecode = <A>(
  eq: Eq<A> | RuntimeDictionary,
  hash: Hash<A> | RuntimeDictionary,
  element: JsonDecode<A> | RuntimeDictionary
): JsonDecode<sets.Set<A>> =>
  Object.freeze({
    decodeJson: (source) => {
      const decoded = array((element as JsonDecode<A>).decodeJson)(source)
      return decoded.tag === "Left"
        ? decoded
        : Right(sets.fromIterable(arrayIterable, eq, hash, decoded.value))
    },
  })

export const tupleJsonEncode = <T extends ReadonlyArray<unknown>>(
  ...dictionaries: ReadonlyArray<JsonEncode<never>>
): JsonEncode<T> =>
  Object.freeze({
    encodeJson: (values) =>
      JsonArray(
        dictionaries.map((dictionary, position) =>
          (dictionary.encodeJson as unknown as Encoder<unknown>)(
            values[position]
          )
        )
      ),
  })
export const tupleJsonDecode = <T extends ReadonlyArray<unknown>>(
  ...dictionaries: ReadonlyArray<JsonDecode<unknown>>
): JsonDecode<T> =>
  Object.freeze({
    decodeJson: (value) => {
      if (value.tag !== "JsonArray")
        return decodeError(ExpectedJsonType("array"))
      if (value.value.length !== dictionaries.length) {
        return decodeError(
          InvalidJsonValue(`expected tuple length ${dictionaries.length}`)
        )
      }
      const result: unknown[] = []
      for (let position = 0; position < dictionaries.length; position += 1) {
        const decoded = (
          dictionaries[position] as JsonDecode<unknown>
        ).decodeJson(value.value[position] as Json)
        if (decoded.tag === "Left")
          return prependPath(JsonIndex(position), decoded)
        result.push(decoded.value)
      }
      return Right(result as unknown as T)
    },
  })

export const recordJsonEncode = <R extends Readonly<Record<string, unknown>>>(
  names: ReadonlyArray<string>,
  optional: ReadonlyArray<boolean>,
  ...dictionaries: ReadonlyArray<JsonEncode<never>>
): JsonEncode<R> =>
  Object.freeze({
    encodeJson: (value) => {
      const entries: Array<readonly [string, Json]> = []
      for (let position = 0; position < names.length; position += 1) {
        const name = names[position] as string
        if (optional[position] && !Object.hasOwn(value, name)) continue
        entries.push([
          name,
          (
            (dictionaries[position] as JsonEncode<never>)
              .encodeJson as unknown as Encoder<unknown>
          )(value[name]),
        ])
      }
      return jsonObjectFromEntries(entries)
    },
  })

function strictObjectFields(
  value: Json,
  names: ReadonlyArray<string>
): Either<DecodeError, ReadonlyMap<string, Json>> {
  if (value.tag !== "JsonObject") return decodeError(ExpectedJsonType("object"))
  const expected = new Set(names)
  const entries = new Map<string, Json>()
  for (const [name, fieldValue] of maps.entries(value.value)) {
    if (!expected.has(name)) return decodeError(UnknownJsonField(name))
    if (!entries.has(name)) entries.set(name, fieldValue)
  }
  return Right(entries)
}

export const recordJsonDecode = <R extends Readonly<Record<string, unknown>>>(
  names: ReadonlyArray<string>,
  optional: ReadonlyArray<boolean>,
  ...dictionaries: ReadonlyArray<JsonDecode<unknown>>
): JsonDecode<R> =>
  Object.freeze({
    decodeJson: (value) => {
      const entries = strictObjectFields(value, names)
      if (entries.tag === "Left") return entries
      const result: Record<string, unknown> = {}
      for (let position = 0; position < names.length; position += 1) {
        const name = names[position] as string
        const fieldValue = entries.value.get(name)
        if (fieldValue === undefined && optional[position]) continue
        if (fieldValue === undefined) return decodeError(MissingJsonField(name))
        const decoded = (
          dictionaries[position] as JsonDecode<unknown>
        ).decodeJson(fieldValue)
        if (decoded.tag === "Left") return prependPath(JsonField(name), decoded)
        Object.defineProperty(result, name, {
          value: decoded.value,
          enumerable: true,
          configurable: true,
          writable: true,
        })
      }
      return Right(result as R)
    },
  })

type ErasedJsonEvidence = Readonly<
  Record<string, (...arguments_: any[]) => any>
>
type JsonEncodeThunk = () => JsonEncode<any> | ErasedJsonEvidence
type JsonDecodeThunk = () => JsonDecode<any> | ErasedJsonEvidence

function jsonEncodeEvidence(thunk: JsonEncodeThunk): JsonEncode<any> {
  return thunk() as JsonEncode<any>
}

function jsonDecodeEvidence(thunk: JsonDecodeThunk): JsonDecode<any> {
  return thunk() as JsonDecode<any>
}

/** Compiler support for declaration-ordered, strict named struct codecs. */
export const derivedStructJsonEncode = <A>(
  names: ReadonlyArray<string>,
  dictionaries: ReadonlyArray<JsonEncodeThunk>
): JsonEncode<A> =>
  Object.freeze({
    encodeJson: (value) => {
      const record = value as Readonly<Record<string, unknown>>
      return jsonObjectFromEntries(
        names.map((name, position) => [
          name,
          jsonEncodeEvidence(
            dictionaries[position] as JsonEncodeThunk
          ).encodeJson(record[name]),
        ])
      )
    },
  })

/** Compiler support for declaration-ordered, strict named struct codecs. */
export const derivedStructJsonDecode = <A>(
  names: ReadonlyArray<string>,
  dictionaries: ReadonlyArray<JsonDecodeThunk>
): JsonDecode<A> =>
  Object.freeze({
    decodeJson: (value) => {
      const entries = strictObjectFields(value, names)
      if (entries.tag === "Left") return entries
      const result: Record<string, unknown> = {}
      for (let position = 0; position < names.length; position += 1) {
        const name = names[position] as string
        const fieldValue = entries.value.get(name)
        if (fieldValue === undefined) return decodeError(MissingJsonField(name))
        const decoded = jsonDecodeEvidence(
          dictionaries[position] as JsonDecodeThunk
        ).decodeJson(fieldValue)
        if (decoded.tag === "Left") return prependPath(JsonField(name), decoded)
        Object.defineProperty(result, name, {
          value: decoded.value,
          enumerable: true,
          configurable: true,
          writable: true,
        })
      }
      return Right(result as A)
    },
  })

type DerivedAdtEncodeCase = readonly [string, JsonEncodeThunk | undefined]
type DerivedAdtDecodeCase = readonly [string, JsonDecodeThunk | undefined]

/** Compiler support for the canonical tagged nominal ADT wire contract. */
export const derivedAdtJsonEncode = <A>(
  cases: ReadonlyArray<DerivedAdtEncodeCase>
): JsonEncode<A> =>
  Object.freeze({
    encodeJson: (value) => {
      const tagged = value as Readonly<{ tag: string; value?: unknown }>
      const selected = cases.find(([tag]) => tag === tagged.tag)
      if (selected === undefined)
        throw new Error(`unknown derived JSON constructor: ${tagged.tag}`)
      const payload = selected[1]
      return jsonObjectFromEntries(
        payload === undefined
          ? [["tag", JsonString(tagged.tag)]]
          : [
              ["tag", JsonString(tagged.tag)],
              ["value", jsonEncodeEvidence(payload).encodeJson(tagged.value)],
            ]
      )
    },
  })

/** Compiler support for the canonical tagged nominal ADT wire contract. */
export const derivedAdtJsonDecode = <A>(
  cases: ReadonlyArray<DerivedAdtDecodeCase>
): JsonDecode<A> =>
  Object.freeze({
    decodeJson: (value) => {
      if (value.tag !== "JsonObject")
        return decodeError(ExpectedJsonType("object"))
      const tagEntry = maps
        .entries(value.value)
        .find(([name]) => name === "tag")
      if (tagEntry === undefined) return decodeError(MissingJsonField("tag"))
      const decodedTag = stringJsonDecode.decodeJson(tagEntry[1])
      if (decodedTag.tag === "Left")
        return prependPath(JsonField("tag"), decodedTag)
      const selected = cases.find(([tag]) => tag === decodedTag.value)
      if (selected === undefined)
        return prependPath(
          JsonField("tag"),
          decodeError(UnknownJsonTag(decodedTag.value))
        )
      const payload = selected[1]
      const expected =
        payload === undefined ? new Set(["tag"]) : new Set(["tag", "value"])
      const unknown = maps
        .entries(value.value)
        .find(([name]) => !expected.has(name))
      if (unknown !== undefined)
        return decodeError(UnknownJsonField(unknown[0]))
      if (payload === undefined) return Right({ tag: decodedTag.value } as A)
      const payloadEntry = maps
        .entries(value.value)
        .find(([name]) => name === "value")
      if (payloadEntry === undefined)
        return decodeError(MissingJsonField("value"))
      const decoded = jsonDecodeEvidence(payload).decodeJson(payloadEntry[1])
      return decoded.tag === "Left"
        ? prependPath(JsonField("value"), decoded)
        : Right({ tag: decodedTag.value, value: decoded.value } as A)
    },
  })

/** Compiler support for transparent newtype encoding. */
export const derivedNewtypeJsonEncode = <A>(
  dictionary: JsonEncodeThunk
): JsonEncode<A> =>
  Object.freeze({
    encodeJson: (value) =>
      jsonEncodeEvidence(dictionary).encodeJson(
        (value as Readonly<{ value: unknown }>).value
      ),
  })

/** Compiler support for transparent newtype decoding. */
export const derivedNewtypeJsonDecode = <A>(
  tag: string,
  dictionary: JsonDecodeThunk
): JsonDecode<A> =>
  Object.freeze({
    decodeJson: (value) => {
      const decoded = jsonDecodeEvidence(dictionary).decodeJson(value)
      return decoded.tag === "Left"
        ? decoded
        : Right({ tag, value: decoded.value } as A)
    },
  })
