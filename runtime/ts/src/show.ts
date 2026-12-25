import type {
  BigIntConversionError,
  BigIntDivisionError,
  BigIntParseError,
  BigIntPowerError,
  BigInt as SeseragiBigInt,
} from "./big-int"
import type { ByteError, Bytes, BytesSliceError } from "./bytes"
import type { Base64DecodeError } from "./bytes-base64"
import type { HexDecodeError } from "./bytes-hex"
import type {
  CapturedProcess,
  ChildEvent,
  ChildExitStatus,
  ChildInput,
  ChildOutputChannel,
  ChildProcessConfigError,
  ChildProcessError,
  Executable,
} from "./child-process"
import type { DurationError } from "./clock"
import {
  type Duration,
  durationNanoseconds,
  type Instant,
  instantNanoseconds,
} from "./clock-value"
import type { ReduceStep, SizeError } from "./collection"
import type { ConsoleError } from "./console-service"
import {
  type Decimal,
  type DecimalArithmeticError,
  type DecimalContextError,
  type DecimalConversionError,
  type DecimalParseError,
  format as formatDecimal,
} from "./decimal"
import type {
  CleanupMode,
  DomError,
  DomOptions,
  DomRuntimeError,
  HydrationMode,
} from "./dom"
import type {
  EffectExit,
  FiberExit,
  LoopControl,
  ParallelismError,
  ScheduleDecision,
  ScheduleError,
} from "./effect"
import type { EntropyConfigError, EntropyError } from "./entropy"
import type {
  DirectoryEntry,
  FileMetadata,
  FileSystemError,
  FileSystemErrorKind,
  FileSystemOperation,
  FileTextError,
  FileType,
  WriteMode,
} from "./filesystem"
import type { FloatConversionError, FloatParseError } from "./float"
import type { JsError } from "./foreign"
import type { GraphemeSliceError } from "./grapheme"
import type { HtmlBuildError, LinkTarget } from "./html"
import type {
  Headers,
  HttpBuildError,
  HttpError,
  HttpEvent,
  HttpVersion,
  Response,
  ResponseHead,
  Status,
} from "./http-client"
import type { IntDivisionError, IntParseError, IntPowerError } from "./int"
import type {
  DecodeError,
  DecodeErrorKind,
  JsonParseError,
  JsonPathSegment,
  JsonReadError,
} from "./json"
import type { List, NonEmptyList } from "./list"
import type { LogError, LogEvent, LogLevel, LogValue } from "./logger-service"
import { entries as mapEntries, type Map as PersistentMap } from "./map"
import type { MultipartBuildError } from "./multipart"
import type { NavigationError, UrlBuildError } from "./navigation"
import type { RoundingMode } from "./number"
import { type Path, type PathError, render as renderPath } from "./path"
import type { ProcessError, ProcessSignal } from "./process"
import type { QueueClosed, QueueCreateError } from "./queue"
import type { RandomConfigError, RandomRangeError } from "./random"
import type {
  RegexCapture,
  RegexCompileError,
  RegexCompileErrorKind,
  RegexMatch,
  RegexOptions,
  RegexSpan,
} from "./regex"
import type { SemaphoreCreateError } from "./semaphore"
import { type Set as PersistentSet, toArray as setValues } from "./set"
import type { SseBuildError, SseParseError } from "./sse"
import type { StdinConfigError, StdinError } from "./stdin-service"
import type { StorageArea, StorageError } from "./storage"
import type {
  BufferCapacityError,
  BufferOverflowError,
  DropStrategy,
  SignalStart,
} from "./stream"
import type { Either, Maybe, Ordering, Product, Sum } from "./sum"
import type { TestFailure } from "./test"
import type { TextSliceError, Utf8DecodeError } from "./text"
import type { DateTimeError, TimeZoneError } from "./time"
import type { NormalizationForm, UnicodeGeneralCategory } from "./unicode"
import type { Validation } from "./validation"
import type { BlobBuildError, BlobReadError } from "./web-file"
import type { WebSocketError } from "./websocket"

export type RenderLayout = "compact" | "multiline" | "auto"

export type RenderOptions = {
  readonly layout?: RenderLayout
  readonly indentWidth?: number
  readonly maxWidth?: number
}

export type RenderDocument =
  | {
      readonly kind: "text"
      readonly value: string
    }
  | {
      readonly kind: "line"
    }
  | {
      readonly kind: "concat"
      readonly documents: readonly RenderDocument[]
    }
  | {
      readonly kind: "indent"
      readonly document: RenderDocument
    }
  | {
      readonly kind: "delimited"
      readonly open: string
      readonly close: string
      readonly separator: string
      readonly compactPadding: boolean
      readonly items: readonly RenderDocument[]
    }
  | {
      /**
       * Marks a value that needs parentheses in a constructor payload, such
       * as `Just 1` or `-5`. It renders as its document everywhere else.
       * `atomic` values stay on one line inside their parentheses.
       */
      readonly kind: "grouped"
      readonly atomic: boolean
      readonly document: RenderDocument
    }

type DocumentBacked<Value> = {
  readonly document?: (value: Value) => RenderDocument
  /**
   * Whether a dictionary without a document renders `value` as a constructor
   * application that needs parentheses in a constructor payload.
   */
  readonly grouped?: (value: Value) => boolean
}

/** Renders a constructor payload, adding parentheses when it needs them. */
export type PayloadRenderer = <Payload>(
  evidence: ShowEvidence<Payload> | DebugEvidence<Payload>,
  value: Payload
) => string

/**
 * The runtime dictionary representation of Seseragi's pure `Show<A>` trait.
 *
 * Compiler-generated dictionaries use this same shape. The dictionary does
 * not perform I/O and must not expose host error objects or stack traces.
 */
export type Show<Value> = DocumentBacked<Value> & {
  readonly show: (value: Value) => string
}

/** The runtime dictionary representation of Seseragi's pure `Debug<A>` trait. */
export type Debug<Value> = DocumentBacked<Value> & {
  readonly debug: (value: Value) => string
}

type ErasedEvidence = Readonly<Record<string, (...arguments_: any[]) => any>>
type ShowEvidence<Value> = Show<Value> | ErasedEvidence
type DebugEvidence<Value> = Debug<Value> | ErasedEvidence

type DisplayRange<Value> = Readonly<{
  start: Value
  end: Value
  inclusive: boolean
}>

export const displayDepthLimit = 128
const depthLimitDocument = text("…")
let displayDepth = 0

export function text(value: string): RenderDocument {
  return Object.freeze({ kind: "text", value })
}

export const line: RenderDocument = /* @__PURE__ */ Object.freeze({
  kind: "line",
})

export function concat(documents: readonly RenderDocument[]): RenderDocument {
  return Object.freeze({
    kind: "concat",
    documents: Object.freeze([...documents]),
  })
}

export function indent(document: RenderDocument): RenderDocument {
  return Object.freeze({ kind: "indent", document })
}

/** Marks a document that needs parentheses in a constructor payload. */
export function grouped(
  document: RenderDocument,
  atomic = false
): RenderDocument {
  return Object.freeze({ kind: "grouped", atomic, document })
}

export function delimited(
  open: string,
  items: readonly RenderDocument[],
  close: string,
  separator = ",",
  compactPadding = false
): RenderDocument {
  return Object.freeze({
    kind: "delimited",
    open,
    close,
    separator,
    compactPadding,
    items: Object.freeze([...items]),
  })
}

export function renderDocument(
  document: RenderDocument,
  options: RenderOptions = {}
): string {
  const indentWidth = naturalOption(options.indentWidth, 2, "indentWidth")
  const maxWidth = naturalOption(options.maxWidth, 80, "maxWidth")
  const layout = options.layout ?? "compact"
  if (layout === "auto") {
    const compact = renderWithLayout(document, "compact", indentWidth)
    return scalarLength(compact) <= maxWidth && !compact.includes("\n")
      ? compact
      : renderWithLayout(document, "multiline", indentWidth)
  }
  return renderWithLayout(document, layout, indentWidth)
}

export function renderShow<Value>(
  instance: Show<Value>,
  value: Value,
  options: RenderOptions = {}
): string {
  const document = instance.document?.(value)
  return document === undefined
    ? instance.show(value)
    : renderDocument(document, options)
}

export function renderDebug<Value>(
  instance: Debug<Value>,
  value: Value,
  options: RenderOptions = {}
): string {
  const document = instance.document?.(value)
  return document === undefined
    ? instance.debug(value)
    : renderDocument(document, options)
}

/** Show gives a String as it is; Debug quotes and escapes it. */
type StringDisplay = (value: string) => string
const shown: StringDisplay = (value) => value
const quoted: StringDisplay = (value) => JSON.stringify(value)

export function defineShow<Value>(
  document: (value: Value) => RenderDocument,
  compact?: (value: Value) => string
): Show<Value> {
  const boundedDocument = (value: Value): RenderDocument =>
    callWithDisplayDepth(document, value, depthLimitDocument)
  return Object.freeze({
    document: boundedDocument,
    show:
      compact === undefined
        ? (value: Value): string => renderDocument(boundedDocument(value))
        : (value: Value): string => callWithDisplayDepth(compact, value, "…"),
  })
}

function defineDebug<Value>(
  document: (value: Value) => RenderDocument,
  compact?: (value: Value) => string
): Debug<Value> {
  const boundedDocument = (value: Value): RenderDocument =>
    callWithDisplayDepth(document, value, depthLimitDocument)
  return Object.freeze({
    document: boundedDocument,
    debug:
      compact === undefined
        ? (value: Value): string => renderDocument(boundedDocument(value))
        : (value: Value): string => callWithDisplayDepth(compact, value, "…"),
  })
}

/**
 * Wraps compiler-derived Show implementations with the shared recursion bound.
 * User-defined instances remain responsible for their own recursion policy.
 */
export function boundedShow<Value>(
  show: (value: Value, payload: PayloadRenderer) => string,
  grouped?: (value: Value) => boolean
): Show<Value> {
  return Object.freeze({
    show(value: Value): string {
      return withDisplayDepth(() => show(value, showPayload), "…")
    },
    ...(grouped === undefined ? {} : { grouped }),
  })
}

/** Wraps compiler-derived Debug implementations with the shared depth bound. */
export function boundedDebug<Value>(
  debug: (value: Value, payload: PayloadRenderer) => string,
  grouped?: (value: Value) => boolean
): Debug<Value> {
  return Object.freeze({
    debug(value: Value): string {
      return withDisplayDepth(() => debug(value, debugPayload), "…")
    },
    ...(grouped === undefined ? {} : { grouped }),
  })
}

/** String Show is identity: user-facing output does not add quotes. */
export const stringShow = /* @__PURE__ */ defineShow(
  (value: string) => text(value),
  (value: string) => value
)

/** Int Show uses the canonical signed base-10 spelling without separators. */
export const intShow = /* @__PURE__ */ defineShow(
  (value: number) => numberDocument(value.toString(10)),
  (value: number) => value.toString(10)
)

/** Int Debug uses the same canonical spelling as Show. */
export const intDebug = /* @__PURE__ */ defineDebug(
  (value: number) => numberDocument(value.toString(10)),
  (value: number) => value.toString(10)
)

/** The standard Int parse error keeps its constructor and field order. */
export const intParseErrorShow = /* @__PURE__ */ defineShow(
  (error: IntParseError) => {
    switch (error.tag) {
      case "EmptyInt":
      case "IntOutsideRange":
        return text(error.tag)
      case "InvalidIntRadix":
        return constructorDocument(
          error.tag,
          showDocument(intShow, error.value)
        )
      case "InvalidIntDigit":
        return recordConstructorDocument(error.tag, [
          ["offset", String(error.value.offset)],
          ["radix", String(error.value.radix)],
        ])
    }
  }
)

/** A rounding mode shows its constructor, such as `HalfEven`. */
export const roundingModeShow = /* @__PURE__ */ defineShow(
  (mode: RoundingMode) => text(mode.tag)
)

export const intDivisionErrorShow = /* @__PURE__ */ defineShow(
  (error: IntDivisionError) => text(error.tag)
)

export const intPowerErrorShow = /* @__PURE__ */ defineShow(
  (error: IntPowerError) =>
    error.tag === "NegativeIntExponent"
      ? constructorDocument(error.tag, showDocument(intShow, error.value))
      : text(error.tag)
)

export const floatParseErrorShow = /* @__PURE__ */ defineShow(
  (error: FloatParseError) =>
    error.tag === "InvalidFloat"
      ? recordConstructorDocument(error.tag, [
          ["offset", String(error.value.offset)],
        ])
      : text(error.tag)
)

export const floatConversionErrorShow = /* @__PURE__ */ defineShow(
  (error: FloatConversionError) => text(error.tag)
)

export const childOutputChannelShow = /* @__PURE__ */ defineShow(
  (channel: ChildOutputChannel) => text(channel.tag)
)

export const httpVersionShow = /* @__PURE__ */ defineShow(
  (version: HttpVersion) => text(version.tag)
)

function maybeText(value: Maybe<string>): string {
  return value.tag === "Just" ? `Just ${value.value}` : "Nothing"
}

export const testFailureShow = /* @__PURE__ */ defineShow(
  (failure: TestFailure) => {
    switch (failure.tag) {
      case "AssertionFailed":
        return recordConstructorDocument(failure.tag, [
          ["message", failure.value.message],
          ["expected", maybeText(failure.value.expected)],
          ["actual", maybeText(failure.value.actual)],
        ])
      case "ExpectedTypedFailure":
        return text(failure.tag)
      case "TypedFailureDidNotMatch":
      case "ExplicitTestFailure":
        return constructorDocument(failure.tag, text(failure.value))
    }
  }
)

// A path is an Array, so its segments are not parenthesized; a negative index
// is.
const jsonPathSegmentDocument = (segment: JsonPathSegment): RenderDocument =>
  segment.tag === "JsonField"
    ? constructorDocument(segment.tag, text(segment.value))
    : constructorDocument(segment.tag, numberDocument(String(segment.value)))

const jsonPathDocument = (
  path: ReadonlyArray<JsonPathSegment>
): RenderDocument => delimited("[", path.map(jsonPathSegmentDocument), "]")

const decodeErrorKindDocument = (kind: DecodeErrorKind): RenderDocument =>
  constructorDocument(kind.tag, text(kind.value))

// DecodeError is a struct, so it is not parenthesized as a payload.
const decodeErrorDocument = (error: DecodeError): RenderDocument =>
  delimited(
    "DecodeError {",
    [
      concat([text("path: "), jsonPathDocument(error.path)]),
      concat([text("kind: "), decodeErrorKindDocument(error.kind)]),
    ],
    "}",
    ",",
    true
  )

const jsonParseErrorDocument = (error: JsonParseError): RenderDocument =>
  grouped(
    error.tag === "InvalidJsonSyntax"
      ? delimited(
          `${error.tag} {`,
          [
            text(`offset: ${error.value.offset}`),
            text(`message: ${error.value.message}`),
          ],
          "}",
          ",",
          true
        )
      : delimited(
          `${error.tag} {`,
          [
            concat([text("path: "), jsonPathDocument(error.value.path)]),
            text(`field: ${error.value.field}`),
          ],
          "}",
          ",",
          true
        )
  )

export const jsonPathSegmentShow = /* @__PURE__ */ defineShow(
  jsonPathSegmentDocument
)

export const decodeErrorKindShow = /* @__PURE__ */ defineShow(
  decodeErrorKindDocument
)

export const decodeErrorShow = /* @__PURE__ */ defineShow(decodeErrorDocument)

export const jsonParseErrorShow = /* @__PURE__ */ defineShow(
  jsonParseErrorDocument
)

export const jsonReadErrorShow = /* @__PURE__ */ defineShow(
  (error: JsonReadError) =>
    error.tag === "JsonSyntaxFailure"
      ? constructorDocument(error.tag, jsonParseErrorDocument(error.value))
      : constructorDocument(error.tag, decodeErrorDocument(error.value))
)

/** BigInt Show uses the canonical signed base-10 spelling. */
export const bigIntShow = /* @__PURE__ */ defineShow(
  (value: SeseragiBigInt) => numberDocument(value.toString(10)),
  (value: SeseragiBigInt) => value.toString(10)
)

/** BigInt Debug deliberately matches its canonical Show spelling. */
export const bigIntDebug = /* @__PURE__ */ defineDebug(
  (value: SeseragiBigInt) => numberDocument(value.toString(10)),
  (value: SeseragiBigInt) => value.toString(10)
)

function bigIntParseErrorDocument(error: BigIntParseError): RenderDocument {
  switch (error.tag) {
    case "EmptyBigInt":
      return text(error.tag)
    case "InvalidBigIntRadix":
      return constructorDocument(error.tag, showDocument(intShow, error.value))
    case "InvalidBigIntDigit":
      return recordConstructorDocument(error.tag, [
        ["offset", String(error.value.offset)],
        ["radix", String(error.value.radix)],
      ])
  }
}

export const bigIntParseErrorShow = /* @__PURE__ */ defineShow(
  bigIntParseErrorDocument
)
export const bigIntParseErrorDebug = /* @__PURE__ */ defineDebug(
  bigIntParseErrorDocument
)

export const bigIntDivisionErrorShow = /* @__PURE__ */ defineShow(
  (error: BigIntDivisionError) => text(error.tag)
)
export const bigIntDivisionErrorDebug = /* @__PURE__ */ defineDebug(
  (error: BigIntDivisionError) => text(error.tag)
)

const bigIntPowerErrorDocument = (error: BigIntPowerError): RenderDocument =>
  constructorDocument(error.tag, showDocument(intShow, error.value))

export const bigIntPowerErrorShow = /* @__PURE__ */ defineShow(
  bigIntPowerErrorDocument
)
export const bigIntPowerErrorDebug = /* @__PURE__ */ defineDebug(
  bigIntPowerErrorDocument
)

export const bigIntConversionErrorShow = /* @__PURE__ */ defineShow(
  (error: BigIntConversionError) => text(error.tag)
)
export const bigIntConversionErrorDebug = /* @__PURE__ */ defineDebug(
  (error: BigIntConversionError) => text(error.tag)
)

/** Decimal Show uses the canonical exact non-exponent spelling. */
export const decimalShow: Show<Decimal> = /* @__PURE__ */ defineShow(
  (value: Decimal) => numberDocument(formatDecimal(value))
)

/** Decimal Debug deliberately matches its canonical Show spelling. */
export const decimalDebug: Debug<Decimal> = /* @__PURE__ */ defineDebug(
  (value: Decimal) => numberDocument(formatDecimal(value))
)

const decimalParseErrorDocument = (error: DecimalParseError): RenderDocument =>
  recordConstructorDocument(error.tag, [["offset", String(error.value.offset)]])

export const decimalParseErrorShow = /* @__PURE__ */ defineShow(
  decimalParseErrorDocument
)
export const decimalParseErrorDebug = /* @__PURE__ */ defineDebug(
  decimalParseErrorDocument
)

const decimalContextErrorDocument = (
  error: DecimalContextError
): RenderDocument =>
  constructorDocument(error.tag, showDocument(intShow, error.value))

export const decimalContextErrorShow = /* @__PURE__ */ defineShow(
  decimalContextErrorDocument
)
export const decimalContextErrorDebug = /* @__PURE__ */ defineDebug(
  decimalContextErrorDocument
)

export const decimalArithmeticErrorShow = /* @__PURE__ */ defineShow(
  (error: DecimalArithmeticError) => text(error.tag)
)
export const decimalArithmeticErrorDebug = /* @__PURE__ */ defineDebug(
  (error: DecimalArithmeticError) => text(error.tag)
)

export const decimalConversionErrorShow = /* @__PURE__ */ defineShow(
  (error: DecimalConversionError) => text(error.tag)
)
export const decimalConversionErrorDebug = /* @__PURE__ */ defineDebug(
  (error: DecimalConversionError) => text(error.tag)
)

/**
 * Float display is the shortest decimal spelling that round-trips to the same
 * binary64 value while retaining an unambiguous Float spelling.
 */
export const floatShow = /* @__PURE__ */ defineShow(
  (value: number) => numberDocument(canonicalFloat(value)),
  canonicalFloat
)

export const floatDebug = /* @__PURE__ */ defineDebug(
  (value: number) => numberDocument(canonicalFloat(value)),
  canonicalFloat
)

/**
 * Never has no runtime inhabitants. These dictionaries exist so conditional
 * evidence such as Show<Maybe<Never>> can still be materialized.
 */
export const neverShow = /* @__PURE__ */ defineShow((value: never) =>
  unreachableNever(value)
)

export const neverDebug = /* @__PURE__ */ defineDebug((value: never) =>
  unreachableNever(value)
)

/** Bool uses Seseragi's canonical constructor spelling. */
export const boolShow = /* @__PURE__ */ defineShow(
  (value: boolean) => text(value ? "True" : "False"),
  (value: boolean) => (value ? "True" : "False")
)

export const boolDebug = /* @__PURE__ */ defineDebug(
  (value: boolean) => text(value ? "True" : "False"),
  (value: boolean) => (value ? "True" : "False")
)

/** Unit has one source-level spelling in both user and developer output. */
export const unitShow = /* @__PURE__ */ defineShow(
  (_value: undefined) => text("()"),
  () => "()"
)

export const unitDebug = /* @__PURE__ */ defineDebug(
  (_value: undefined) => text("()"),
  () => "()"
)

/** Char Show emits the scalar; Char Debug emits a quoted, escaped literal. */
export const charShow = /* @__PURE__ */ defineShow(
  (value: string) => text(requireScalar(value)),
  requireScalar
)

export const charDebug = /* @__PURE__ */ defineDebug(
  (value: string) => text(`'${escapeCharacter(requireScalar(value), "'")}'`),
  (value: string) => `'${escapeCharacter(requireScalar(value), "'")}'`
)

/** String Debug is a quoted Seseragi literal with deterministic escapes. */
export const stringDebug = /* @__PURE__ */ defineDebug(
  (value: string) => text(`"${escapeText(value, '"')}"`),
  (value: string) => `"${escapeText(value, '"')}"`
)

/** Ordered, recursively composed display dictionaries for standard containers. */
export function arrayShow<Value>(
  element: ShowEvidence<Value>
): Show<ReadonlyArray<Value>> {
  const instance = element as Show<Value>
  return defineShow(
    (values) =>
      delimited(
        "[",
        values.map((value) => showDocument(element, value)),
        "]"
      ),
    (values) => {
      const length = values.length
      if (length === 0) {
        return "[]"
      }
      let output = `[${instance.show(values[0]!)}`
      for (let index = 1; index < length; index += 1) {
        output += `, ${instance.show(values[index]!)}`
      }
      return `${output}]`
    }
  )
}

export function arrayDebug<Value>(
  element: DebugEvidence<Value>
): Debug<ReadonlyArray<Value>> {
  const instance = element as Debug<Value>
  return defineDebug(
    (values) =>
      delimited(
        "[",
        values.map((value) => debugDocument(element, value)),
        "]"
      ),
    (values) => {
      const length = values.length
      if (length === 0) {
        return "[]"
      }
      let output = `[${instance.debug(values[0]!)}`
      for (let index = 1; index < length; index += 1) {
        output += `, ${instance.debug(values[index]!)}`
      }
      return `${output}]`
    }
  )
}

export function listShow<Value>(
  element: ShowEvidence<Value>
): Show<List<Value>> {
  const instance = element as Show<Value>
  return defineShow(
    (values) =>
      delimited("`[", listDocuments(values, element, showDocument), "]"),
    (values) => {
      if (values.tag !== "Cons") {
        return "`[]"
      }
      let output = `\`[${instance.show(values.head)}`
      let cursor = values.tail
      while (cursor.tag === "Cons") {
        output += `, ${instance.show(cursor.head)}`
        cursor = cursor.tail
      }
      return `${output}]`
    }
  )
}

export function listDebug<Value>(
  element: DebugEvidence<Value>
): Debug<List<Value>> {
  const instance = element as Debug<Value>
  return defineDebug(
    (values) =>
      delimited("`[", listDocuments(values, element, debugDocument), "]"),
    (values) => {
      if (values.tag !== "Cons") {
        return "`[]"
      }
      let output = `\`[${instance.debug(values.head)}`
      let cursor = values.tail
      while (cursor.tag === "Cons") {
        output += `, ${instance.debug(cursor.head)}`
        cursor = cursor.tail
      }
      return `${output}]`
    }
  )
}

export function nonEmptyListShow<Value>(
  element: ShowEvidence<Value>
): Show<NonEmptyList<Value>> {
  const instance = element as Show<Value>
  return defineShow(
    (values) =>
      delimited(
        "`[",
        [
          showDocument(element, values.head),
          ...listDocuments(values.tail, element, showDocument),
        ],
        "]"
      ),
    (values) => {
      let output = `\`[${instance.show(values.head)}`
      let cursor = values.tail
      while (cursor.tag === "Cons") {
        output += `, ${instance.show(cursor.head)}`
        cursor = cursor.tail
      }
      return `${output}]`
    }
  )
}

export function nonEmptyListDebug<Value>(
  element: DebugEvidence<Value>
): Debug<NonEmptyList<Value>> {
  const instance = element as Debug<Value>
  return defineDebug(
    (values) =>
      delimited(
        "`[",
        [
          debugDocument(element, values.head),
          ...listDocuments(values.tail, element, debugDocument),
        ],
        "]"
      ),
    (values) => {
      let output = `\`[${instance.debug(values.head)}`
      let cursor = values.tail
      while (cursor.tag === "Cons") {
        output += `, ${instance.debug(cursor.head)}`
        cursor = cursor.tail
      }
      return `${output}]`
    }
  )
}

export function mapShow<K, V>(
  key: ShowEvidence<K>,
  value: ShowEvidence<V>
): Show<PersistentMap<K, V>> {
  return defineShow((values) =>
    constructorDocument(
      "Map",
      delimited(
        "[",
        mapEntries(values).map(([k, v]) =>
          delimited("(", [showDocument(key, k), showDocument(value, v)], ")")
        ),
        "]"
      )
    )
  )
}

export function mapDebug<K, V>(
  key: DebugEvidence<K>,
  value: DebugEvidence<V>
): Debug<PersistentMap<K, V>> {
  return defineDebug((values) =>
    constructorDocument(
      "Map",
      delimited(
        "[",
        mapEntries(values).map(([k, v]) =>
          delimited("(", [debugDocument(key, k), debugDocument(value, v)], ")")
        ),
        "]"
      )
    )
  )
}

export function setShow<A>(element: ShowEvidence<A>): Show<PersistentSet<A>> {
  return defineShow((values) =>
    constructorDocument(
      "Set",
      delimited(
        "[",
        setValues(values).map((value) => showDocument(element, value)),
        "]"
      )
    )
  )
}

export function setDebug<A>(
  element: DebugEvidence<A>
): Debug<PersistentSet<A>> {
  return defineDebug((values) =>
    constructorDocument(
      "Set",
      delimited(
        "[",
        setValues(values).map((value) => debugDocument(element, value)),
        "]"
      )
    )
  )
}

export function maybeShow<Value>(
  element: ShowEvidence<Value>
): Show<Maybe<Value>> {
  return defineShow((value) =>
    value.tag === "Nothing"
      ? text("Nothing")
      : constructorDocument("Just", showDocument(element, value.value))
  )
}

export function maybeDebug<Value>(
  element: DebugEvidence<Value>
): Debug<Maybe<Value>> {
  return defineDebug((value) =>
    value.tag === "Nothing"
      ? text("Nothing")
      : constructorDocument("Just", debugDocument(element, value.value))
  )
}

export function validationShow<E, A>(
  error: ShowEvidence<E>,
  value: ShowEvidence<A>
): Show<Validation<E, A>> {
  const errors = nonEmptyListShow(error)
  return defineShow((validation) =>
    validation.tag === "Invalid"
      ? constructorDocument("Invalid", showDocument(errors, validation.value))
      : constructorDocument("Valid", showDocument(value, validation.value))
  )
}

export function validationDebug<E, A>(
  error: DebugEvidence<E>,
  value: DebugEvidence<A>
): Debug<Validation<E, A>> {
  const errors = nonEmptyListDebug(error)
  return defineDebug((validation) =>
    validation.tag === "Invalid"
      ? constructorDocument("Invalid", debugDocument(errors, validation.value))
      : constructorDocument("Valid", debugDocument(value, validation.value))
  )
}

export function eitherShow<Error, Value>(
  error: ShowEvidence<Error>,
  value: ShowEvidence<Value>
): Show<Either<Error, Value>> {
  return defineShow((either) =>
    either.tag === "Left"
      ? constructorDocument("Left", showDocument(error, either.value))
      : constructorDocument("Right", showDocument(value, either.value))
  )
}

export function eitherDebug<Error, Value>(
  error: DebugEvidence<Error>,
  value: DebugEvidence<Value>
): Debug<Either<Error, Value>> {
  return defineDebug((either) =>
    either.tag === "Left"
      ? constructorDocument("Left", debugDocument(error, either.value))
      : constructorDocument("Right", debugDocument(value, either.value))
  )
}

/**
 * Range renders its bounds and inclusivity directly. It never iterates or
 * expands the values between the bounds.
 */
export function rangeShow<Value>(
  bound: ShowEvidence<Value>
): Show<DisplayRange<Value>> {
  return defineShow((range) =>
    grouped(
      concat([
        showDocument(bound, range.start),
        text(range.inclusive ? "..=" : ".."),
        showDocument(bound, range.end),
      ]),
      true
    )
  )
}

export function rangeDebug<Value>(
  bound: DebugEvidence<Value>
): Debug<DisplayRange<Value>> {
  return defineDebug((range) =>
    grouped(
      concat([
        debugDocument(bound, range.start),
        text(range.inclusive ? "..=" : ".."),
        debugDocument(bound, range.end),
      ]),
      true
    )
  )
}

/**
 * Tuple dictionaries are compiler-provided from the tuple's ordered element
 * types. Runtime values never supply their own inspection policy.
 */
export function tupleShow<Value extends readonly unknown[]>(
  ...elements: ShowEvidence<any>[]
): Show<Value> {
  return defineShow((value) =>
    delimited(
      "(",
      elements.map((element, index) => showDocument(element, value[index])),
      ")"
    )
  )
}

export function tupleDebug<Value extends readonly unknown[]>(
  ...elements: DebugEvidence<any>[]
): Debug<Value> {
  return defineDebug((value) =>
    delimited(
      "(",
      elements.map((element, index) => debugDocument(element, value[index])),
      ")"
    )
  )
}

/**
 * Record field names, order, and optionality come from the compiler's closed
 * structural type. The runtime never enumerates host object keys.
 */
export function recordShow<Value extends object>(
  fieldNames: readonly string[],
  optionalFields: readonly boolean[],
  ...fields: ShowEvidence<any>[]
): Show<Value> {
  requireRecordDescriptor(fieldNames, optionalFields, fields)
  return defineShow((value) => {
    const record = value as Readonly<Record<string, unknown>>
    return delimited(
      "{",
      fieldNames.map((name, index) => {
        const optional = optionalFields[index] === true
        if (optional && !hasOwn(record, name)) {
          return text(`${name}?: Nothing`)
        }
        const field = fields[index]
        if (field === undefined) {
          throw new RangeError("record Show descriptor is incomplete")
        }
        const rendered = showDocument(field, record[name])
        return concat(
          optional
            ? [text(`${name}?: `), constructorDocument("Just", rendered)]
            : [text(`${name}: `), rendered]
        )
      }),
      "}",
      ",",
      true
    )
  })
}

export function recordDebug<Value extends object>(
  fieldNames: readonly string[],
  optionalFields: readonly boolean[],
  ...fields: DebugEvidence<any>[]
): Debug<Value> {
  requireRecordDescriptor(fieldNames, optionalFields, fields)
  return defineDebug((value) => {
    const record = value as Readonly<Record<string, unknown>>
    return delimited(
      "{",
      fieldNames.map((name, index) => {
        const optional = optionalFields[index] === true
        if (optional && !hasOwn(record, name)) {
          return text(`${name}?: Nothing`)
        }
        const field = fields[index]
        if (field === undefined) {
          throw new RangeError("record Debug descriptor is incomplete")
        }
        const rendered = debugDocument(field, record[name])
        return concat(
          optional
            ? [text(`${name}?: `), constructorDocument("Just", rendered)]
            : [text(`${name}: `), rendered]
        )
      }),
      "}",
      ",",
      true
    )
  })
}

/** Stable, user-facing rendering for the opaque Console failure boundary. */
export const consoleErrorShow = /* @__PURE__ */ defineShow(
  (error: ConsoleError) => text(`ConsoleError: ${error.message}`)
)

export const jsErrorShow = /* @__PURE__ */ defineShow((error: JsError) =>
  text(`Js.Error(${error.phase}): ${error.message}`)
)

/**
 * Console failures cross a host boundary. Debug preserves the failure kind but
 * redacts the host-provided message so it cannot become an accidental secret
 * or stack-trace channel.
 */
export const consoleErrorDebug = /* @__PURE__ */ defineDebug(
  (_error: ConsoleError) => text('ConsoleError { message: "<redacted>" }')
)

/** Source-like rendering for the standard Stdin failure ADT. */
export const stdinErrorShow = /* @__PURE__ */ defineShow((error: StdinError) =>
  stdinErrorDocument(error)
)

export const stdinErrorDebug = /* @__PURE__ */ defineDebug(
  (error: StdinError) => stdinErrorDocument(error)
)

export const stdinConfigErrorShow = /* @__PURE__ */ defineShow(
  (error: StdinConfigError) =>
    constructorDocument(error.tag, numberDocument(String(error.value)))
)

export const stdinConfigErrorDebug = /* @__PURE__ */ defineDebug(
  (error: StdinConfigError) =>
    constructorDocument(error.tag, numberDocument(String(error.value)))
)

export const logErrorShow = /* @__PURE__ */ defineShow((error: LogError) =>
  text(`LogError: ${error.message}`)
)

export const logErrorDebug = /* @__PURE__ */ defineDebug((_error: LogError) =>
  text('LogError { message: "<redacted>" }')
)

export const processSignalShow = /* @__PURE__ */ defineShow(
  (signal: ProcessSignal) => text(signal.tag)
)

export const processSignalDebug = /* @__PURE__ */ defineDebug(
  (signal: ProcessSignal) => text(signal.tag)
)

export const processErrorShow = /* @__PURE__ */ defineShow(
  (error: ProcessError) =>
    error.tag === "UnsupportedProcessSignal" ||
    error.tag === "ReservedProcessSignal"
      ? constructorDocument(
          error.tag,
          showDocument(processSignalShow, error.value)
        )
      : error.tag === "InvalidArgumentEncoding"
        ? constructorDocument(error.tag, showDocument(intShow, error.value))
        : error.tag === "InvalidEnvironmentName" ||
            error.tag === "InvalidEnvironmentEncoding"
          ? constructorDocument(
              error.tag,
              showDocument(stringShow, error.value)
            )
          : text(error.tag)
)

export const processErrorDebug = /* @__PURE__ */ defineDebug(
  (error: ProcessError) =>
    error.tag === "UnsupportedProcessSignal" ||
    error.tag === "ReservedProcessSignal"
      ? constructorDocument(
          error.tag,
          debugDocument(processSignalDebug, error.value)
        )
      : error.tag === "InvalidArgumentEncoding"
        ? constructorDocument(error.tag, debugDocument(intDebug, error.value))
        : error.tag === "InvalidEnvironmentName" ||
            error.tag === "InvalidEnvironmentEncoding"
          ? constructorDocument(
              error.tag,
              debugDocument(stringDebug, error.value)
            )
          : text(error.tag)
)

export const childProcessConfigErrorShow = /* @__PURE__ */ defineShow(
  (value: ChildProcessConfigError) =>
    childProcessConfigErrorDocument(value, shown)
)
export const childProcessConfigErrorDebug = /* @__PURE__ */ defineDebug(
  (value: ChildProcessConfigError) =>
    childProcessConfigErrorDocument(value, quoted)
)
export const childProcessErrorShow = /* @__PURE__ */ defineShow(
  (value: ChildProcessError) => childProcessErrorDocument(value, shown)
)
export const childProcessErrorDebug = /* @__PURE__ */ defineDebug(
  (value: ChildProcessError) => childProcessErrorDocument(value, quoted)
)
export const childExitStatusShow = /* @__PURE__ */ defineShow(
  (value: ChildExitStatus) => childExitStatusDocument(value, shown)
)
export const childExitStatusDebug = /* @__PURE__ */ defineDebug(
  (value: ChildExitStatus) => childExitStatusDocument(value, quoted)
)

const randomRangeErrorDocument = (error: RandomRangeError): RenderDocument =>
  error.tag === "InvalidProbability"
    ? constructorDocument(error.tag, showDocument(floatShow, error.value))
    : recordConstructorDocument(error.tag, [
        ["lower", String(error.value.lower)],
        ["upperExclusive", String(error.value.upperExclusive)],
      ])
const randomConfigErrorDocument = (error: RandomConfigError): RenderDocument =>
  constructorDocument(error.tag, showDocument(intShow, error.value))
const entropyConfigErrorDocument = (
  error: EntropyConfigError
): RenderDocument =>
  constructorDocument(error.tag, showDocument(intShow, error.value))
const entropyErrorDocument = (error: EntropyError): RenderDocument =>
  text(error.tag)

export const randomRangeErrorShow = /* @__PURE__ */ defineShow(
  randomRangeErrorDocument
)
export const randomRangeErrorDebug = /* @__PURE__ */ defineDebug(
  randomRangeErrorDocument
)
export const randomConfigErrorShow = /* @__PURE__ */ defineShow(
  randomConfigErrorDocument
)
export const randomConfigErrorDebug = /* @__PURE__ */ defineDebug(
  randomConfigErrorDocument
)
export const entropyConfigErrorShow = /* @__PURE__ */ defineShow(
  entropyConfigErrorDocument
)
export const entropyConfigErrorDebug = /* @__PURE__ */ defineDebug(
  entropyConfigErrorDocument
)
export const entropyErrorShow = /* @__PURE__ */ defineShow(entropyErrorDocument)
export const entropyErrorDebug =
  /* @__PURE__ */ defineDebug(entropyErrorDocument)

function childProcessConfigErrorDocument(
  error: ChildProcessConfigError,
  string: StringDisplay
): RenderDocument {
  switch (error.tag) {
    case "EmptyExecutableName":
      return text(error.tag)
    case "ArgumentContainsNul":
      return recordConstructorDocument(error.tag, [
        ["index", String(error.value.index)],
        ["offset", String(error.value.offset)],
      ])
    default:
      return constructorDocument(
        error.tag,
        typeof error.value === "string"
          ? text(string(error.value))
          : numberDocument(String(error.value))
      )
  }
}

// Show never embeds the body or header entries, even in a nested value.
export const bytesShow = /* @__PURE__ */ defineShow((value: Bytes) =>
  text(String(value.length))
)
export const headersShow = /* @__PURE__ */ defineShow((value: Headers) =>
  text(String(value.length))
)
export const statusShow = /* @__PURE__ */ defineShow((value: Status) =>
  text(String(value))
)
export const pathShow: Show<Path> = /* @__PURE__ */ defineShow((value: Path) =>
  text(renderPath(value))
)
export const durationShow: Show<Duration> = /* @__PURE__ */ defineShow(
  (value: Duration) => text(String(durationNanoseconds(value)))
)
export const instantShow: Show<Instant> = /* @__PURE__ */ defineShow(
  (value: Instant) => numberDocument(String(instantNanoseconds(value)))
)

export const scheduleDecisionShow = /* @__PURE__ */ defineShow(
  (value: ScheduleDecision) =>
    value.tag === "ScheduleStop"
      ? text(value.tag)
      : constructorDocument(value.tag, showDocument(durationShow, value.value))
)

export const executableShow = /* @__PURE__ */ defineShow((value: Executable) =>
  constructorDocument(
    value.tag,
    value.tag === "SearchPath"
      ? text(value.value)
      : showDocument(pathShow, value.value)
  )
)
export const childInputShow = /* @__PURE__ */ defineShow(
  (value: ChildInput) => {
    switch (value.tag) {
      case "WriteChildStdin":
        return constructorDocument(
          value.tag,
          showDocument(bytesShow, value.value)
        )
      case "SignalChild":
        return constructorDocument(value.tag, text(value.value.tag))
      default:
        return text(value.tag)
    }
  }
)
export const childEventShow = /* @__PURE__ */ defineShow((value: ChildEvent) =>
  constructorDocument(
    value.tag,
    value.tag === "ChildExitedWith"
      ? childExitStatusDocument(value.value, shown)
      : showDocument(bytesShow, value.value)
  )
)
export const capturedProcessShow = /* @__PURE__ */ defineShow(
  (value: CapturedProcess) =>
    structDocument("CapturedProcess", [
      ["status", childExitStatusDocument(value.status, shown)],
      ["stdout", showDocument(bytesShow, value.stdout)],
      ["stderr", showDocument(bytesShow, value.stderr)],
    ])
)

function responseHeadDocument(head: ResponseHead): RenderDocument {
  return structDocument("ResponseHead", [
    ["version", head.version.tag],
    ["status", showDocument(statusShow, head.status)],
    ["headers", showDocument(headersShow, head.headers)],
  ])
}
export const responseHeadShow = /* @__PURE__ */ defineShow(responseHeadDocument)
export const responseShow = /* @__PURE__ */ defineShow((value: Response) =>
  structDocument("Response", [
    ["head", responseHeadDocument(value.head)],
    ["body", showDocument(bytesShow, value.body)],
    ["trailers", showDocument(headersShow, value.trailers)],
  ])
)
export const httpEventShow = /* @__PURE__ */ defineShow((value: HttpEvent) => {
  switch (value.tag) {
    case "ResponseStarted":
    case "InformationalResponse":
      return constructorDocument(value.tag, responseHeadDocument(value.value))
    case "ResponseTrailers":
      return constructorDocument(
        value.tag,
        showDocument(headersShow, value.value)
      )
    case "ResponseBodyChunk":
      return constructorDocument(
        value.tag,
        showDocument(bytesShow, value.value)
      )
  }
})

function childProcessErrorDocument(
  error: ChildProcessError,
  string: StringDisplay
): RenderDocument {
  switch (error.tag) {
    case "ChildInputAfterClose":
      return text(error.tag)
    case "UnsupportedChildSignal":
      return constructorDocument(error.tag, text(error.value.tag))
    case "ChildInputFailed":
    case "ChildWaitFailed":
    case "ChildTerminationFailed":
      return constructorDocument(error.tag, text(string(error.value)))
    case "ChildSpawnFailed":
      return recordConstructorDocument(error.tag, [
        [
          "executable",
          error.value.executable.tag === "SearchPath"
            ? `SearchPath ${string(error.value.executable.value)}`
            : `ExecutablePath ${string(
                renderPath(error.value.executable.value)
              )}`,
        ],
        ["detail", string(error.value.detail)],
      ])
    case "ChildOutputReadFailed":
      return recordConstructorDocument(error.tag, [
        ["channel", error.value.channel.tag],
        ["detail", string(error.value.detail)],
      ])
    case "ChildOutputLimitExceeded":
      return recordConstructorDocument(error.tag, [
        ["channel", error.value.channel.tag],
        ["limitBytes", String(error.value.limitBytes)],
      ])
  }
}

function childExitStatusDocument(
  status: ChildExitStatus,
  string: StringDisplay
): RenderDocument {
  switch (status.tag) {
    case "ChildExited":
      return constructorDocument(
        status.tag,
        numberDocument(String(status.value))
      )
    case "ChildSignaled":
      return constructorDocument(status.tag, text(status.value.tag))
    case "ChildHostTerminated":
      return constructorDocument(status.tag, text(string(status.value)))
  }
}

export const byteErrorShow = /* @__PURE__ */ defineShow((error: ByteError) =>
  constructorDocument("ByteOutOfRange", numberDocument(String(error.value)))
)

export const byteErrorDebug = /* @__PURE__ */ defineDebug((error: ByteError) =>
  constructorDocument("ByteOutOfRange", numberDocument(String(error.value)))
)

export const bytesSliceErrorShow = /* @__PURE__ */ defineShow(
  (error: BytesSliceError) => bytesSliceErrorDocument(error)
)

export const bytesSliceErrorDebug = /* @__PURE__ */ defineDebug(
  (error: BytesSliceError) => bytesSliceErrorDocument(error)
)

function bytesSliceErrorDocument(error: BytesSliceError): RenderDocument {
  return recordConstructorDocument("InvalidByteRange", [
    ["start", String(error.value.start)],
    ["end", String(error.value.end)],
    ["length", String(error.value.length)],
  ])
}

function offsetErrorDocument(tag: string, offset: number): RenderDocument {
  return recordConstructorDocument(tag, [["offset", String(offset)]])
}

function hexDecodeErrorDocument(error: HexDecodeError): RenderDocument {
  return error.tag === "OddHexLength"
    ? constructorDocument(error.tag, numberDocument(String(error.value)))
    : offsetErrorDocument(error.tag, error.value.offset)
}

export const hexDecodeErrorShow = /* @__PURE__ */ defineShow(
  (error: HexDecodeError) => hexDecodeErrorDocument(error)
)

export const hexDecodeErrorDebug = /* @__PURE__ */ defineDebug(
  (error: HexDecodeError) => hexDecodeErrorDocument(error)
)

function base64DecodeErrorDocument(error: Base64DecodeError): RenderDocument {
  return error.tag === "InvalidBase64Length"
    ? constructorDocument(error.tag, numberDocument(String(error.value)))
    : offsetErrorDocument(error.tag, error.value.offset)
}

export const base64DecodeErrorShow = /* @__PURE__ */ defineShow(
  (error: Base64DecodeError) => base64DecodeErrorDocument(error)
)

export const base64DecodeErrorDebug = /* @__PURE__ */ defineDebug(
  (error: Base64DecodeError) => base64DecodeErrorDocument(error)
)

export const utf8DecodeErrorShow = /* @__PURE__ */ defineShow(
  (error: Utf8DecodeError) => utf8DecodeErrorDocument(error)
)

export const utf8DecodeErrorDebug = /* @__PURE__ */ defineDebug(
  (error: Utf8DecodeError) => utf8DecodeErrorDocument(error)
)

export const scheduleErrorShow = /* @__PURE__ */ defineShow(
  (error: ScheduleError) =>
    constructorDocument(error.tag, showDocument(intShow, error.value))
)

export const scheduleErrorDebug = /* @__PURE__ */ defineDebug(
  (error: ScheduleError) =>
    constructorDocument(error.tag, debugDocument(intDebug, error.value))
)

export const parallelismErrorShow = /* @__PURE__ */ defineShow(
  (error: ParallelismError) =>
    constructorDocument(error.tag, showDocument(intShow, error.value))
)

export const parallelismErrorDebug = /* @__PURE__ */ defineDebug(
  (error: ParallelismError) =>
    constructorDocument(error.tag, debugDocument(intDebug, error.value))
)

export const sizeErrorShow = /* @__PURE__ */ defineShow((error: SizeError) =>
  constructorDocument(error.tag, showDocument(intShow, error.value))
)

export const sizeErrorDebug = /* @__PURE__ */ defineDebug((error: SizeError) =>
  constructorDocument(error.tag, debugDocument(intDebug, error.value))
)

export const bufferCapacityErrorShow = /* @__PURE__ */ defineShow(
  (error: BufferCapacityError) =>
    constructorDocument(error.tag, showDocument(intShow, error.value))
)

export const bufferCapacityErrorDebug = /* @__PURE__ */ defineDebug(
  (error: BufferCapacityError) =>
    constructorDocument(error.tag, debugDocument(intDebug, error.value))
)

export const dropStrategyShow = /* @__PURE__ */ defineShow(
  (strategy: DropStrategy) => text(strategy.tag)
)

export const signalStartShow = /* @__PURE__ */ defineShow(
  (start: SignalStart) => text(start.tag)
)

export const bufferOverflowErrorShow = /* @__PURE__ */ defineShow(
  (error: BufferOverflowError) =>
    constructorDocument(error.tag, showDocument(intShow, error.value))
)

export const queueCreateErrorShow = /* @__PURE__ */ defineShow(
  (error: QueueCreateError) =>
    constructorDocument(error.tag, showDocument(intShow, error.value))
)

export const queueCreateErrorDebug = /* @__PURE__ */ defineDebug(
  (error: QueueCreateError) =>
    constructorDocument(error.tag, debugDocument(intDebug, error.value))
)

export const queueClosedShow = /* @__PURE__ */ defineShow(
  (error: QueueClosed) => text(error.tag)
)

export const queueClosedDebug = /* @__PURE__ */ defineDebug(
  (error: QueueClosed) => text(error.tag)
)

export const semaphoreCreateErrorShow = /* @__PURE__ */ defineShow(
  (error: SemaphoreCreateError) =>
    constructorDocument(error.tag, showDocument(intShow, error.value))
)

export const semaphoreCreateErrorDebug = /* @__PURE__ */ defineDebug(
  (error: SemaphoreCreateError) =>
    constructorDocument(error.tag, debugDocument(intDebug, error.value))
)

export const durationErrorShow = /* @__PURE__ */ defineShow(
  (error: DurationError) =>
    error.tag === "NegativeDuration"
      ? constructorDocument(error.tag, showDocument(intShow, error.value))
      : text(error.tag)
)

export const durationErrorDebug = /* @__PURE__ */ defineDebug(
  (error: DurationError) =>
    error.tag === "NegativeDuration"
      ? constructorDocument(error.tag, debugDocument(intDebug, error.value))
      : text(error.tag)
)

function dateTimeErrorDocument(error: DateTimeError): RenderDocument {
  switch (error.tag) {
    case "InvalidDate":
      return grouped(
        text(
          `InvalidDate { year: ${error.value.year}, month: ${error.value.month}, day: ${error.value.day} }`
        )
      )
    case "InvalidTime":
      return grouped(
        text(
          `InvalidTime { hour: ${error.value.hour}, minute: ${error.value.minute}, second: ${error.value.second}, nanosecond: ${error.value.nanosecond} }`
        )
      )
    case "InvalidUtcOffsetSeconds":
      return constructorDocument(
        "InvalidUtcOffsetSeconds",
        numberDocument(String(error.value))
      )
    case "InvalidDateTimeText":
      return grouped(
        text(`InvalidDateTimeText { offset: ${error.value.offset} }`)
      )
  }
}

function timeZoneErrorDocument(
  error: TimeZoneError,
  string: StringDisplay
): RenderDocument {
  switch (error.tag) {
    case "UnknownTimeZone":
      return grouped(text(`UnknownTimeZone ${string(error.value)}`))
    case "TimeZoneDatabaseUnavailable":
      return grouped(text(`TimeZoneDatabaseUnavailable ${string(error.value)}`))
    case "TimeZoneDatabaseVersionMismatch":
      return grouped(
        text(
          `TimeZoneDatabaseVersionMismatch { required: ${string(error.value.required)}, actual: ${string(error.value.actual)} }`
        )
      )
  }
}

export const dateTimeErrorShow = /* @__PURE__ */ defineShow(
  dateTimeErrorDocument
)
export const dateTimeErrorDebug = /* @__PURE__ */ defineDebug(
  dateTimeErrorDocument
)
export const timeZoneErrorShow = /* @__PURE__ */ defineShow(
  (value: TimeZoneError) => timeZoneErrorDocument(value, shown)
)
export const timeZoneErrorDebug = /* @__PURE__ */ defineDebug(
  (value: TimeZoneError) => timeZoneErrorDocument(value, quoted)
)

export const pathErrorShow = /* @__PURE__ */ defineShow((value: PathError) =>
  pathErrorDocument(value, shown)
)
export const pathErrorDebug = /* @__PURE__ */ defineDebug((value: PathError) =>
  pathErrorDocument(value, quoted)
)
export const fileTypeShow = /* @__PURE__ */ defineShow((value: FileType) =>
  text(value.tag)
)
export const fileTypeDebug = /* @__PURE__ */ defineDebug((value: FileType) =>
  text(value.tag)
)
export const fileSystemOperationShow = /* @__PURE__ */ defineShow(
  (value: FileSystemOperation) => text(value.tag)
)
export const fileSystemOperationDebug = /* @__PURE__ */ defineDebug(
  (value: FileSystemOperation) => text(value.tag)
)
export const fileSystemErrorKindShow = /* @__PURE__ */ defineShow(
  (value: FileSystemErrorKind) => fileSystemErrorKindDocument(value, shown)
)
export const fileSystemErrorKindDebug = /* @__PURE__ */ defineDebug(
  (value: FileSystemErrorKind) => fileSystemErrorKindDocument(value, quoted)
)
export const fileSystemErrorShow = /* @__PURE__ */ defineShow(
  (value: FileSystemError) => fileSystemErrorDocument(value, shown)
)
export const fileSystemErrorDebug = /* @__PURE__ */ defineDebug(
  (value: FileSystemError) => fileSystemErrorDocument(value, quoted)
)
export const fileMetadataShow = /* @__PURE__ */ defineShow(fileMetadataDocument)
export const fileMetadataDebug =
  /* @__PURE__ */ defineDebug(fileMetadataDocument)
export const directoryEntryShow = /* @__PURE__ */ defineShow(
  (value: DirectoryEntry) => directoryEntryDocument(value, shown)
)
export const directoryEntryDebug = /* @__PURE__ */ defineDebug(
  (value: DirectoryEntry) => directoryEntryDocument(value, quoted)
)
export const writeModeShow = /* @__PURE__ */ defineShow((value: WriteMode) =>
  text(value.tag)
)
export const writeModeDebug = /* @__PURE__ */ defineDebug((value: WriteMode) =>
  text(value.tag)
)
export const fileTextErrorShow = /* @__PURE__ */ defineShow(
  (value: FileTextError) => fileTextErrorDocument(value, shown)
)
export const fileTextErrorDebug = /* @__PURE__ */ defineDebug(
  (value: FileTextError) => fileTextErrorDocument(value, quoted)
)

function pathErrorDocument(
  error: PathError,
  string: StringDisplay
): RenderDocument {
  switch (error.tag) {
    case "PathContainsNul":
    case "PathContainsBackslash":
      return recordConstructorDocument(error.tag, [
        ["offset", String(error.value.offset)],
      ])
    case "InvalidPathSegment":
      return constructorDocument(error.tag, text(string(error.value)))
    default:
      return text(error.tag)
  }
}

function fileSystemErrorKindDocument(
  value: FileSystemErrorKind,
  string: StringDisplay
): RenderDocument {
  return value.tag === "OtherFileSystemError"
    ? constructorDocument(value.tag, text(string(value.value)))
    : text(value.tag)
}

function fileSystemErrorDocument(
  value: FileSystemError,
  string: StringDisplay
): RenderDocument {
  return structDocument("FileSystemError", [
    ["operation", value.operation.tag],
    ["path", string(renderPath(value.path))],
    [
      "otherPath",
      value.otherPath.tag === "Nothing"
        ? "Nothing"
        : `Just ${string(renderPath(value.otherPath.value))}`,
    ],
    [
      "kind",
      value.kind.tag === "OtherFileSystemError"
        ? `${value.kind.tag} ${string(value.kind.value)}`
        : value.kind.tag,
    ],
  ])
}

function fileMetadataDocument(value: FileMetadata): RenderDocument {
  return structDocument("FileMetadata", [
    ["fileType", value.fileType.tag],
    ["sizeBytes", String(value.sizeBytes)],
    ["modified", value.modified.tag],
    ["created", value.created.tag],
  ])
}

function directoryEntryDocument(
  value: DirectoryEntry,
  string: StringDisplay
): RenderDocument {
  return structDocument("DirectoryEntry", [
    ["name", string(value.name)],
    ["path", string(renderPath(value.path))],
    [
      "fileType",
      value.fileType.tag === "Nothing"
        ? "Nothing"
        : `Just ${value.fileType.value.tag}`,
    ],
  ])
}

function fileTextErrorDocument(
  value: FileTextError,
  string: StringDisplay
): RenderDocument {
  return value.tag === "FileAccessFailure"
    ? constructorDocument(
        value.tag,
        fileSystemErrorDocument(value.value, string)
      )
    : constructorDocument(value.tag, utf8DecodeErrorDocument(value.value))
}

export const httpBuildErrorShow = /* @__PURE__ */ defineShow(
  (error: HttpBuildError) => httpBuildErrorDocument(error, shown)
)

export const httpBuildErrorDebug = /* @__PURE__ */ defineDebug(
  (error: HttpBuildError) => httpBuildErrorDocument(error, quoted)
)

export const httpErrorShow = /* @__PURE__ */ defineShow((error: HttpError) =>
  httpErrorDocument(error, shown)
)

export const httpErrorDebug = /* @__PURE__ */ defineDebug((error: HttpError) =>
  httpErrorDocument(error, quoted)
)

export const urlBuildErrorShow = /* @__PURE__ */ defineShow(
  (error: UrlBuildError) => urlBuildErrorDocument(error, shown)
)

export const urlBuildErrorDebug = /* @__PURE__ */ defineDebug(
  (error: UrlBuildError) => urlBuildErrorDocument(error, quoted)
)

export const navigationErrorShow = /* @__PURE__ */ defineShow(
  (error: NavigationError) => navigationErrorDocument(error, shown)
)

export const navigationErrorDebug = /* @__PURE__ */ defineDebug(
  (error: NavigationError) => navigationErrorDocument(error, quoted)
)

export const storageAreaShow = /* @__PURE__ */ defineShow((area: StorageArea) =>
  text(area.tag)
)

export const storageAreaDebug = /* @__PURE__ */ defineDebug(
  (area: StorageArea) => text(area.tag)
)

export const storageErrorShow = /* @__PURE__ */ defineShow(
  (error: StorageError) => storageErrorDocument(error, shown)
)

export const storageErrorDebug = /* @__PURE__ */ defineDebug(
  (error: StorageError) => storageErrorDocument(error, quoted)
)

function urlBuildErrorDocument(
  error: UrlBuildError,
  string: StringDisplay
): RenderDocument {
  switch (error.tag) {
    case "UrlContainsUserInfo":
      return text(error.tag)
    case "InvalidUrl":
    case "InvalidPercentEncoding":
      return recordConstructorDocument(error.tag, [
        ["offset", String(error.value.offset)],
      ])
    case "UnsupportedUrlScheme":
      return constructorDocument(error.tag, text(string(error.value)))
  }
}

function navigationErrorDocument(
  error: NavigationError,
  string: StringDisplay
): RenderDocument {
  switch (error.tag) {
    case "CrossOriginNavigation":
      return recordConstructorDocument(error.tag, [
        ["expected", string(error.value.expected)],
        ["actual", string(error.value.actual)],
      ])
    case "NavigationUnavailable":
    case "NavigationSecurityFailure":
      return constructorDocument(error.tag, text(string(error.value)))
  }
}

function storageErrorDocument(
  error: StorageError,
  string: StringDisplay
): RenderDocument {
  const area = error.value.area.tag
  switch (error.tag) {
    case "StorageQuotaExceeded":
      return recordConstructorDocument(error.tag, [
        ["area", area],
        ["key", string(error.value.key)],
        ["message", string(error.value.message)],
      ])
    case "StorageSecurityFailure":
    case "StorageUnavailable":
      return recordConstructorDocument(error.tag, [
        ["area", area],
        ["message", string(error.value.message)],
      ])
  }
}

function httpBuildErrorDocument(
  error: HttpBuildError,
  string: StringDisplay
): RenderDocument {
  switch (error.tag) {
    case "HttpUrlContainsUserInfo":
    case "HttpUrlContainsFragment":
      return text(error.tag)
    case "InvalidHttpUrl":
      return recordConstructorDocument(error.tag, [
        ["offset", String(error.value.offset)],
      ])
    case "InvalidHeaderValue":
      return recordConstructorDocument(error.tag, [
        ["name", string(error.value.name)],
        ["offset", String(error.value.offset)],
      ])
    case "InvalidHttpStatus":
    case "InvalidHttpBodyLimit":
      return constructorDocument(error.tag, numberDocument(String(error.value)))
    case "UnsupportedHttpScheme":
    case "InvalidHttpMethod":
    case "InvalidHeaderName":
    case "ManagedHttpHeader":
      return constructorDocument(error.tag, text(string(error.value)))
  }
}

function httpErrorDocument(
  error: HttpError,
  string: StringDisplay
): RenderDocument {
  switch (error.tag) {
    case "HttpClientUnavailable":
      return text(error.tag)
    case "HttpRequestLengthMismatch":
      return recordConstructorDocument(error.tag, [
        ["declared", String(error.value.declared)],
        ["actual", String(error.value.actual)],
      ])
    case "HttpResponseBodyLimitExceeded":
      return recordConstructorDocument(error.tag, [
        ["limitBytes", String(error.value.limitBytes)],
      ])
    case "HttpDnsFailure":
    case "HttpConnectionFailure":
    case "HttpTlsFailure":
    case "HttpProtocolFailure":
    case "HttpRequestBodyFailure":
      return constructorDocument(error.tag, text(string(error.value)))
  }
}

/** A variant whose payload is a record, such as `InvalidUrl { offset: 3 }`. */
export function recordConstructorDocument(
  name: string,
  fields: ReadonlyArray<readonly [string, string]>
): RenderDocument {
  return grouped(structDocument(name, fields))
}

/** A struct value, such as `FileMetadata { ... }`. */
function structDocument(
  name: string,
  fields: ReadonlyArray<readonly [string, string | RenderDocument]>
): RenderDocument {
  return delimited(
    `${name} {`,
    fields.map(([field, value]) =>
      typeof value === "string"
        ? text(`${field}: ${value}`)
        : concat([text(`${field}: `), value])
    ),
    "}",
    ",",
    true
  )
}

function textRangeErrorDocument(
  error: TextSliceError | GraphemeSliceError
): RenderDocument {
  return recordConstructorDocument(error.tag, [
    ["start", String(error.value.start)],
    ["end", String(error.value.end)],
    ["length", String(error.value.length)],
  ])
}

export const textSliceErrorShow = /* @__PURE__ */ defineShow<TextSliceError>(
  textRangeErrorDocument
)
export const textSliceErrorDebug = /* @__PURE__ */ defineDebug<TextSliceError>(
  textRangeErrorDocument
)
export const graphemeSliceErrorShow =
  /* @__PURE__ */ defineShow<GraphemeSliceError>(textRangeErrorDocument)
export const graphemeSliceErrorDebug =
  /* @__PURE__ */ defineDebug<GraphemeSliceError>(textRangeErrorDocument)
export const normalizationFormShow = /* @__PURE__ */ defineShow(
  (value: NormalizationForm) => text(value.tag)
)
export const normalizationFormDebug = /* @__PURE__ */ defineDebug(
  (value: NormalizationForm) => text(value.tag)
)
export const unicodeGeneralCategoryShow = /* @__PURE__ */ defineShow(
  (value: UnicodeGeneralCategory) => text(value.tag)
)
export const unicodeGeneralCategoryDebug = /* @__PURE__ */ defineDebug(
  (value: UnicodeGeneralCategory) => text(value.tag)
)

function recordFieldsDocument(
  name: string,
  fields: ReadonlyArray<readonly [string, RenderDocument]>
): RenderDocument {
  return delimited(
    `${name} {`,
    fields.map(([field, value]) => concat([text(`${field}: `), value])),
    "}",
    ",",
    true
  )
}

function regexCompileErrorKindDocument(
  value: RegexCompileErrorKind,
  debug: boolean
): RenderDocument {
  switch (value.tag) {
    case "UnexpectedRegexEnd":
    case "InvalidRegexEscape":
    case "InvalidRegexRange":
    case "InvalidRegexQuantifier":
      return text(value.tag)
    case "UnexpectedRegexToken":
      return constructorDocument(
        value.tag,
        debug
          ? debugDocument(charDebug, value.value)
          : showDocument(charShow, value.value)
      )
    case "DuplicateCaptureName":
    case "UnsupportedRegexFeature":
      return constructorDocument(
        value.tag,
        debug
          ? debugDocument(stringDebug, value.value)
          : showDocument(stringShow, value.value)
      )
  }
}

export const regexCompileErrorKindShow = /* @__PURE__ */ defineShow(
  (value: RegexCompileErrorKind) => regexCompileErrorKindDocument(value, false)
)
export const regexCompileErrorKindDebug = /* @__PURE__ */ defineDebug(
  (value: RegexCompileErrorKind) => regexCompileErrorKindDocument(value, true)
)

function regexCompileErrorDocument(
  value: RegexCompileError,
  debug: boolean
): RenderDocument {
  return recordFieldsDocument("RegexCompileError", [
    ["kind", regexCompileErrorKindDocument(value.kind, debug)],
    ["offset", text(String(value.offset))],
  ])
}

export const regexCompileErrorShow = /* @__PURE__ */ defineShow(
  (value: RegexCompileError) => regexCompileErrorDocument(value, false)
)
export const regexCompileErrorDebug = /* @__PURE__ */ defineDebug(
  (value: RegexCompileError) => regexCompileErrorDocument(value, true)
)

function regexOptionsDocument(value: RegexOptions): RenderDocument {
  return recordFieldsDocument("RegexOptions", [
    ["caseInsensitive", text(value.caseInsensitive ? "True" : "False")],
    ["multiline", text(value.multiline ? "True" : "False")],
    ["dotMatchesNewline", text(value.dotMatchesNewline ? "True" : "False")],
  ])
}

export const regexOptionsShow = /* @__PURE__ */ defineShow(regexOptionsDocument)
export const regexOptionsDebug =
  /* @__PURE__ */ defineDebug(regexOptionsDocument)

function regexSpanDocument(value: RegexSpan): RenderDocument {
  return recordFieldsDocument("RegexSpan", [
    ["start", text(String(value.start))],
    ["end", text(String(value.end))],
  ])
}

export const regexSpanShow = /* @__PURE__ */ defineShow(regexSpanDocument)
export const regexSpanDebug = /* @__PURE__ */ defineDebug(regexSpanDocument)

function regexCaptureDocument(
  value: RegexCapture,
  debug: boolean
): RenderDocument {
  return recordFieldsDocument("RegexCapture", [
    ["span", regexSpanDocument(value.span)],
    [
      "text",
      debug
        ? debugDocument(stringDebug, value.text)
        : showDocument(stringShow, value.text),
    ],
  ])
}

export const regexCaptureShow = /* @__PURE__ */ defineShow(
  (value: RegexCapture) => regexCaptureDocument(value, false)
)
export const regexCaptureDebug = /* @__PURE__ */ defineDebug(
  (value: RegexCapture) => regexCaptureDocument(value, true)
)

function regexMatchDocument(value: RegexMatch, debug: boolean): RenderDocument {
  const capture = debug ? regexCaptureDebug : regexCaptureShow
  const maybeCapture = debug ? maybeDebug(capture) : maybeShow(capture)
  const captures = debug ? arrayDebug(maybeCapture) : arrayShow(maybeCapture)
  const named = debug
    ? mapDebug(stringDebug, maybeCapture)
    : mapShow(stringShow, maybeCapture)
  return recordFieldsDocument("RegexMatch", [
    ["span", regexSpanDocument(value.span)],
    [
      "text",
      debug
        ? debugDocument(stringDebug, value.text)
        : showDocument(stringShow, value.text),
    ],
    [
      "captures",
      debug
        ? debugDocument(
            captures as Debug<ReadonlyArray<Maybe<RegexCapture>>>,
            value.captures
          )
        : showDocument(
            captures as Show<ReadonlyArray<Maybe<RegexCapture>>>,
            value.captures
          ),
    ],
    [
      "named",
      debug
        ? debugDocument(
            named as Debug<PersistentMap<string, Maybe<RegexCapture>>>,
            value.named
          )
        : showDocument(
            named as Show<PersistentMap<string, Maybe<RegexCapture>>>,
            value.named
          ),
    ],
  ])
}

export const regexMatchShow = /* @__PURE__ */ defineShow((value: RegexMatch) =>
  regexMatchDocument(value, false)
)
export const regexMatchDebug = /* @__PURE__ */ defineDebug(
  (value: RegexMatch) => regexMatchDocument(value, true)
)

function utf8DecodeErrorDocument(error: Utf8DecodeError): RenderDocument {
  return grouped(
    delimited(
      "InvalidUtf8 {",
      [text(`offset: ${error.value.offset}`)],
      "}",
      ",",
      true
    )
  )
}

function stdinErrorDocument(error: StdinError): RenderDocument {
  switch (error.tag) {
    case "StdinUnavailable":
    case "StdinReadFailure":
    case "ConcurrentStdinRead":
    case "StdinPositionOverflow":
      return text(error.tag)
    case "InvalidStdinUtf8":
      return recordConstructorDocument(error.tag, [
        ["offset", String(error.value.offset)],
      ])
    case "StdinLineTooLong":
      return recordConstructorDocument(error.tag, [
        ["limitBytes", String(error.value.limitBytes)],
      ])
  }
}

export const domErrorShow = /* @__PURE__ */ defineShow((error: DomError) =>
  domErrorDocument(error, (value) => showDocument(stringShow, value))
)

export const domErrorDebug = /* @__PURE__ */ defineDebug((error: DomError) =>
  domErrorDocument(error, (value) => debugDocument(stringDebug, value))
)

export function domRuntimeErrorShow<Failure>(
  failure: ShowEvidence<Failure>
): Show<DomRuntimeError<Failure>> {
  return defineShow((error) =>
    error.tag === "DomFailure"
      ? constructorDocument(
          "DomFailure",
          showDocument(domErrorShow, error.value)
        )
      : constructorDocument(
          "DispatchFailure",
          showDocument(failure, error.value)
        )
  )
}

export function domRuntimeErrorDebug<Failure>(
  failure: DebugEvidence<Failure>
): Debug<DomRuntimeError<Failure>> {
  return defineDebug((error) =>
    error.tag === "DomFailure"
      ? constructorDocument(
          "DomFailure",
          debugDocument(domErrorDebug, error.value)
        )
      : constructorDocument(
          "DispatchFailure",
          debugDocument(failure, error.value)
        )
  )
}

export const orderingShow = /* @__PURE__ */ defineShow((value: Ordering) =>
  text(value.tag)
)

export const orderingDebug = /* @__PURE__ */ defineDebug((value: Ordering) =>
  text(value.tag)
)

export const loopControlShow = /* @__PURE__ */ defineShow(
  (value: LoopControl) => text(value.tag)
)

export const loopControlDebug = /* @__PURE__ */ defineDebug(
  (value: LoopControl) => text(value.tag)
)

export const logLevelShow = /* @__PURE__ */ defineShow((value: LogLevel) =>
  text(value.tag)
)

export const logLevelDebug = /* @__PURE__ */ defineDebug((value: LogLevel) =>
  text(value.tag)
)

export const logValueShow: Show<LogValue> = /* @__PURE__ */ defineShow(
  (value: LogValue) => {
    switch (value.tag) {
      case "LogString":
        return constructorDocument(
          value.tag,
          showDocument(stringShow, value.value)
        )
      case "LogInt":
        return constructorDocument(
          value.tag,
          showDocument(intShow, value.value)
        )
      case "LogFloat":
        return constructorDocument(
          value.tag,
          showDocument(floatShow, value.value)
        )
      case "LogBool":
        return constructorDocument(
          value.tag,
          showDocument(boolShow, value.value)
        )
    }
  }
)

export const logValueDebug: Debug<LogValue> = /* @__PURE__ */ defineDebug(
  (value: LogValue) => {
    switch (value.tag) {
      case "LogString":
        return constructorDocument(
          value.tag,
          debugDocument(stringDebug, value.value)
        )
      case "LogInt":
        return constructorDocument(
          value.tag,
          debugDocument(intDebug, value.value)
        )
      case "LogFloat":
        return constructorDocument(
          value.tag,
          debugDocument(floatDebug, value.value)
        )
      case "LogBool":
        return constructorDocument(
          value.tag,
          debugDocument(boolDebug, value.value)
        )
    }
  }
)

const logFieldsShow = /* @__PURE__ */ listShow(
  /* @__PURE__ */ tupleShow<readonly [string, LogValue]>(
    stringShow,
    logValueShow
  )
)

const logFieldsDebug = /* @__PURE__ */ listDebug(
  /* @__PURE__ */ tupleDebug<readonly [string, LogValue]>(
    stringDebug,
    logValueDebug
  )
)

/** Shows every field as it is: nothing in a LogEvent is redacted. */
export const logEventShow = /* @__PURE__ */ defineShow((event: LogEvent) =>
  structDocument("LogEvent", [
    ["level", event.level.tag],
    ["message", showDocument(stringShow, event.message)],
    ["fields", showDocument(logFieldsShow, event.fields)],
  ])
)

export const logEventDebug = /* @__PURE__ */ defineDebug((event: LogEvent) =>
  structDocument("LogEvent", [
    ["level", event.level.tag],
    ["message", debugDocument(stringDebug, event.message)],
    ["fields", debugDocument(logFieldsDebug, event.fields)],
  ])
)

/** A constructor with no payload, or with one String or Int. */
function scalarErrorDocument(
  error: Readonly<{ tag: string; value?: string | number }>,
  string: ShowEvidence<string>
): RenderDocument {
  if (error.value === undefined) return text(error.tag)
  return constructorDocument(
    error.tag,
    typeof error.value === "string"
      ? showDocument(string, error.value)
      : showDocument(intShow, error.value)
  )
}

function blobReadErrorDocument(
  error: BlobReadError,
  string: ShowEvidence<string>
): RenderDocument {
  return error.tag === "BlobReadLimitExceeded"
    ? recordConstructorDocument(error.tag, [
        ["limitBytes", String(error.value.limitBytes)],
        ["sizeBytes", String(error.value.sizeBytes)],
      ])
    : scalarErrorDocument(error, string)
}

export function sumShow<A>(element: ShowEvidence<A>): Show<Sum<A>> {
  return defineShow((value: Sum<A>) => {
    return constructorDocument("Sum", showDocument(element, value.value))
  })
}

export function sumDebug<A>(element: DebugEvidence<A>): Debug<Sum<A>> {
  return defineDebug((value: Sum<A>) => {
    return constructorDocument("Sum", debugDocument(element, value.value))
  })
}

export function productShow<A>(element: ShowEvidence<A>): Show<Product<A>> {
  return defineShow((value: Product<A>) => {
    return constructorDocument("Product", showDocument(element, value.value))
  })
}

export function productDebug<A>(element: DebugEvidence<A>): Debug<Product<A>> {
  return defineDebug((value: Product<A>) => {
    return constructorDocument("Product", debugDocument(element, value.value))
  })
}

export function reduceStepShow<A>(
  element: ShowEvidence<A>
): Show<ReduceStep<A>> {
  return defineShow((value: ReduceStep<A>) => {
    switch (value.tag) {
      case "Next":
        return constructorDocument("Next", showDocument(element, value.value))
      case "Done":
        return constructorDocument("Done", showDocument(element, value.value))
    }
  })
}

export function reduceStepDebug<A>(
  element: DebugEvidence<A>
): Debug<ReduceStep<A>> {
  return defineDebug((value: ReduceStep<A>) => {
    switch (value.tag) {
      case "Next":
        return constructorDocument("Next", debugDocument(element, value.value))
      case "Done":
        return constructorDocument("Done", debugDocument(element, value.value))
    }
  })
}

export function effectExitShow<E, A>(
  failure: ShowEvidence<E>,
  success: ShowEvidence<A>
): Show<EffectExit<E, A>> {
  return defineShow((value: EffectExit<E, A>) => {
    switch (value.tag) {
      case "EffectSucceeded":
        return constructorDocument(
          "EffectSucceeded",
          showDocument(success, value.value)
        )
      case "EffectFailed":
        return constructorDocument(
          "EffectFailed",
          showDocument(failure, value.value)
        )
      case "EffectCancelled":
        return text("EffectCancelled")
    }
  })
}

export function effectExitDebug<E, A>(
  failure: DebugEvidence<E>,
  success: DebugEvidence<A>
): Debug<EffectExit<E, A>> {
  return defineDebug((value: EffectExit<E, A>) => {
    switch (value.tag) {
      case "EffectSucceeded":
        return constructorDocument(
          "EffectSucceeded",
          debugDocument(success, value.value)
        )
      case "EffectFailed":
        return constructorDocument(
          "EffectFailed",
          debugDocument(failure, value.value)
        )
      case "EffectCancelled":
        return text("EffectCancelled")
    }
  })
}

export function fiberExitShow<E, A>(
  failure: ShowEvidence<E>,
  success: ShowEvidence<A>
): Show<FiberExit<E, A>> {
  return defineShow((value: FiberExit<E, A>) => {
    switch (value.tag) {
      case "FiberSucceeded":
        return constructorDocument(
          "FiberSucceeded",
          showDocument(success, value.value)
        )
      case "FiberFailed":
        return constructorDocument(
          "FiberFailed",
          showDocument(failure, value.value)
        )
      case "FiberCancelled":
        return text("FiberCancelled")
    }
  })
}

export function fiberExitDebug<E, A>(
  failure: DebugEvidence<E>,
  success: DebugEvidence<A>
): Debug<FiberExit<E, A>> {
  return defineDebug((value: FiberExit<E, A>) => {
    switch (value.tag) {
      case "FiberSucceeded":
        return constructorDocument(
          "FiberSucceeded",
          debugDocument(success, value.value)
        )
      case "FiberFailed":
        return constructorDocument(
          "FiberFailed",
          debugDocument(failure, value.value)
        )
      case "FiberCancelled":
        return text("FiberCancelled")
    }
  })
}

export const webSocketErrorShow = /* @__PURE__ */ defineShow(
  (error: WebSocketError) => scalarErrorDocument(error, stringShow)
)

export const webSocketErrorDebug = /* @__PURE__ */ defineDebug(
  (error: WebSocketError) => scalarErrorDocument(error, stringDebug)
)

export const sseBuildErrorShow = /* @__PURE__ */ defineShow(
  (error: SseBuildError) => scalarErrorDocument(error, stringShow)
)

export const sseBuildErrorDebug = /* @__PURE__ */ defineDebug(
  (error: SseBuildError) => scalarErrorDocument(error, stringDebug)
)

export const sseParseErrorShow = /* @__PURE__ */ defineShow(
  (error: SseParseError) => scalarErrorDocument(error, stringShow)
)

export const sseParseErrorDebug = /* @__PURE__ */ defineDebug(
  (error: SseParseError) => scalarErrorDocument(error, stringDebug)
)

export const multipartBuildErrorShow = /* @__PURE__ */ defineShow(
  (error: MultipartBuildError) => scalarErrorDocument(error, stringShow)
)

export const multipartBuildErrorDebug = /* @__PURE__ */ defineDebug(
  (error: MultipartBuildError) => scalarErrorDocument(error, stringDebug)
)

export const blobBuildErrorShow = /* @__PURE__ */ defineShow(
  (error: BlobBuildError) => scalarErrorDocument(error, stringShow)
)

export const blobBuildErrorDebug = /* @__PURE__ */ defineDebug(
  (error: BlobBuildError) => scalarErrorDocument(error, stringDebug)
)

export const blobReadErrorShow = /* @__PURE__ */ defineShow(
  (error: BlobReadError) => blobReadErrorDocument(error, stringShow)
)

export const blobReadErrorDebug = /* @__PURE__ */ defineDebug(
  (error: BlobReadError) => blobReadErrorDocument(error, stringDebug)
)

export const hydrationModeShow = /* @__PURE__ */ defineShow(
  (mode: HydrationMode) => text(mode.tag)
)

export const cleanupModeShow = /* @__PURE__ */ defineShow((mode: CleanupMode) =>
  text(mode.tag)
)

export const domOptionsShow = /* @__PURE__ */ defineShow(
  (options: DomOptions) =>
    recordConstructorDocument("DomOptions", [
      ["eventCapacity", String(options.eventCapacity)],
      ["hydration", options.hydration.tag],
      ["cleanup", options.cleanup.tag],
    ])
)

export const linkTargetShow = /* @__PURE__ */ defineShow((target: LinkTarget) =>
  text(target.tag)
)

export const htmlBuildErrorShow = /* @__PURE__ */ defineShow(
  (error: HtmlBuildError) =>
    constructorDocument(error.tag, showDocument(stringShow, error.value))
)

export const htmlBuildErrorDebug = /* @__PURE__ */ defineDebug(
  (error: HtmlBuildError) =>
    constructorDocument(error.tag, debugDocument(stringDebug, error.value))
)

function domErrorDocument(
  error: DomError,
  renderString: (value: string) => RenderDocument
): RenderDocument {
  switch (error.tag) {
    case "DomTargetAlreadyMounted":
    case "DomTargetRemoved":
      return text(error.tag)
    case "InvalidSelector":
    case "DomTargetNotFound":
    case "DomOperationFailed":
      return constructorDocument(error.tag, renderString(error.value))
    case "HydrationMismatch":
      return constructorDocument(
        error.tag,
        delimited(
          "{",
          [
            concat([text("path: "), text(`[${error.value.path.join(", ")}]`)]),
            concat([text("expected: "), renderString(error.value.expected)]),
            concat([text("actual: "), renderString(error.value.actual)]),
          ],
          "}",
          ",",
          true
        )
      )
    case "DomEventQueueOverflow":
      return constructorDocument(error.tag, showDocument(intShow, error.value))
  }
}

function showDocument<Value>(
  evidence: ShowEvidence<Value>,
  value: Value
): RenderDocument {
  const instance = evidence as Show<Value>
  return (
    instance.document?.(value) ??
    textDocument(instance.show(value), groupedText(instance, value))
  )
}

function callWithDisplayDepth<Value, Result>(
  render: (value: Value) => Result,
  value: Value,
  fallback: Result
): Result {
  if (displayDepth >= displayDepthLimit) {
    return fallback
  }
  displayDepth += 1
  try {
    return render(value)
  } finally {
    displayDepth -= 1
  }
}

function withDisplayDepth<Value>(render: () => Value, fallback: Value): Value {
  if (displayDepth >= displayDepthLimit) {
    return fallback
  }
  displayDepth += 1
  try {
    return render()
  } finally {
    displayDepth -= 1
  }
}

function debugDocument<Value>(
  evidence: DebugEvidence<Value>,
  value: Value
): RenderDocument {
  const instance = evidence as Debug<Value>
  return (
    instance.document?.(value) ??
    textDocument(instance.debug(value), groupedText(instance, value))
  )
}

// A derived payload elided at the depth limit renders as a bare "…", like
// the standard documents, so it is not parenthesized.
function groupedText<Value>(
  instance: { grouped?: (value: Value) => boolean },
  value: Value
): boolean {
  return displayDepth < displayDepthLimit && instance.grouped?.(value) === true
}

function textDocument(
  value: string,
  isGrouped: boolean | undefined
): RenderDocument {
  return isGrouped === true ? grouped(text(value)) : text(value)
}

/** Negative numbers need parentheses in a constructor payload. */
function numberDocument(value: string): RenderDocument {
  return value.startsWith("-") ? grouped(text(value), true) : text(value)
}

function showPayload<Value>(
  evidence: ShowEvidence<Value> | DebugEvidence<Value>,
  value: Value
): string {
  return renderPayload(showDocument(evidence as ShowEvidence<Value>, value))
}

function debugPayload<Value>(
  evidence: ShowEvidence<Value> | DebugEvidence<Value>,
  value: Value
): string {
  return renderPayload(debugDocument(evidence as DebugEvidence<Value>, value))
}

function renderPayload(document: RenderDocument): string {
  const rendered = renderDocument(document)
  return document.kind === "grouped" ? `(${rendered})` : rendered
}

function requireRecordDescriptor(
  fieldNames: readonly string[],
  optionalFields: readonly boolean[],
  fields: readonly unknown[]
): void {
  if (
    fieldNames.length !== optionalFields.length ||
    fieldNames.length !== fields.length
  ) {
    throw new RangeError("record display descriptor length mismatch")
  }
}

function hasOwn(
  record: Readonly<Record<string, unknown>>,
  field: string
): boolean {
  return Object.hasOwn(record, field)
}

export function canonicalFloat(value: number): string {
  if (Number.isNaN(value)) {
    return "NaN"
  }
  if (value === Number.POSITIVE_INFINITY) {
    return "Infinity"
  }
  if (value === Number.NEGATIVE_INFINITY) {
    return "-Infinity"
  }
  if (Object.is(value, -0)) {
    return "-0.0"
  }

  const rendered = value.toString()
  if (rendered.includes("e")) {
    return rendered.replace("e+", "e").replace(/e(-?)0+(\d+)/, "e$1$2")
  }
  return rendered.includes(".") ? rendered : `${rendered}.0`
}

function unreachableNever(_value: never): never {
  throw new TypeError("Never display dictionary received a runtime value")
}

function listDocuments<
  Value,
  Dictionary extends ShowEvidence<Value> | DebugEvidence<Value>,
>(
  values: List<Value>,
  element: Dictionary,
  document: (instance: Dictionary, value: Value) => RenderDocument
): RenderDocument[] {
  const documents: RenderDocument[] = []
  let cursor = values
  while (cursor.tag === "Cons") {
    documents.push(document(element, cursor.head))
    cursor = cursor.tail
  }
  return documents
}

/**
 * A constructor applied to its payload. The application itself needs
 * parentheses when it is another constructor's payload, and so does a
 * payload that is an application, a negative number, or a Range.
 */
export function constructorDocument(
  name: string,
  payload: RenderDocument
): RenderDocument {
  if (payload.kind !== "grouped") {
    return grouped(concat([text(name), indent(concat([line, payload]))]))
  }
  if (payload.atomic) {
    return grouped(
      concat([
        text(name),
        indent(concat([line, text("("), payload.document, text(")")])),
      ])
    )
  }
  return grouped(
    concat([text(`${name} `), delimited("(", [payload.document], ")")])
  )
}

function renderWithLayout(
  document: RenderDocument,
  layout: Exclude<RenderLayout, "auto">,
  indentWidth: number
): string {
  let output = ""

  function append(current: RenderDocument, depth: number): void {
    switch (current.kind) {
      case "text":
        output += current.value
        break
      case "line":
        output +=
          layout === "compact" ? " " : `\n${" ".repeat(depth * indentWidth)}`
        break
      case "concat":
        for (const child of current.documents) {
          append(child, depth)
        }
        break
      case "indent":
        append(current.document, depth + 1)
        break
      case "grouped":
        append(current.document, depth)
        break
      case "delimited":
        output += current.open
        if (current.items.length === 0) {
          output += current.close
          break
        }
        if (layout === "compact") {
          if (current.compactPadding) {
            output += " "
          }
          for (const [index, item] of current.items.entries()) {
            if (index > 0) {
              output += `${current.separator} `
            }
            append(item, depth + 1)
          }
          if (current.compactPadding) {
            output += " "
          }
          output += current.close
          break
        }
        output += `\n${" ".repeat((depth + 1) * indentWidth)}`
        for (const [index, item] of current.items.entries()) {
          if (index > 0) {
            output += `${current.separator}\n${" ".repeat(
              (depth + 1) * indentWidth
            )}`
          }
          append(item, depth + 1)
        }
        output += `\n${" ".repeat(depth * indentWidth)}${current.close}`
        break
    }
  }

  append(document, 0)
  return output
}

function naturalOption(
  value: number | undefined,
  fallback: number,
  name: string
): number {
  if (value === undefined) {
    return fallback
  }
  if (!Number.isSafeInteger(value) || value < 0) {
    throw new RangeError(`${name} must be a non-negative safe integer`)
  }
  return value
}

function scalarLength(value: string): number {
  return Array.from(value).length
}

function requireScalar(value: string): string {
  const scalars = Array.from(value)
  if (scalars.length !== 1) {
    throw new RangeError("Char runtime value must contain exactly one scalar")
  }
  const scalar = scalars[0]
  if (scalar === undefined) {
    throw new RangeError("Char runtime value must contain exactly one scalar")
  }
  const codePoint = scalar.codePointAt(0)
  if (codePoint === undefined || (codePoint >= 0xd800 && codePoint <= 0xdfff)) {
    throw new RangeError("Char runtime value must be a Unicode scalar")
  }
  return scalar
}

function escapeText(value: string, quote: '"' | "'"): string {
  let escaped = ""
  for (const character of value) {
    escaped += escapeCharacter(character, quote)
  }
  return escaped
}

function escapeCharacter(character: string, quote: '"' | "'"): string {
  switch (character) {
    case "\\":
      return "\\\\"
    case "\0":
      return "\\0"
    case "\b":
      return "\\b"
    case "\t":
      return "\\t"
    case "\n":
      return "\\n"
    case "\f":
      return "\\f"
    case "\r":
      return "\\r"
    default: {
      if (character === quote) {
        return `\\${quote}`
      }
      const codePoint = character.codePointAt(0)
      if (
        codePoint === undefined ||
        codePoint < 0x20 ||
        (codePoint >= 0x7f && codePoint <= 0x9f)
      ) {
        return `\\u{${(codePoint ?? 0).toString(16).toUpperCase()}}`
      }
      return character
    }
  }
}
