import { type BigInt as BigIntValue, bigIntHash, bigIntOrd } from "./big-int"
import type { Bytes } from "./bytes"
import {
  type Duration,
  durationNanoseconds,
  type Instant,
  instantNanoseconds,
} from "./clock-value"
import type { ReduceStep } from "./collection"
import type { DomError, DomOptions, DomRuntimeError } from "./dom"
import type { EffectExit, FiberExit } from "./effect"
import type { Hash } from "./hash"
import type { Headers } from "./http-client"
import type { List, NonEmptyList } from "./list"
import { type Path, render as renderPath } from "./path"
import type { Ord } from "./sequence"
import type { StorageError } from "./storage"
import {
  type Either,
  Equal,
  Greater,
  Less,
  type Maybe,
  type Ordering,
  type Product,
  type Sum,
} from "./sum"

export type { Ord } from "./sequence"

export type Eq<Value> = Readonly<{
  eq: (left: Value) => (right: Value) => boolean
}>

const strictEq = <Value>(): Eq<Value> =>
  Object.freeze({
    eq:
      (left: Value) =>
      (right: Value): boolean =>
        left === right,
  })

/** Standard `Eq<Int>` dictionary. */
export const intEq = /* @__PURE__ */ strictEq<number>()

/** Standard `Eq<Bool>` dictionary. */
export const boolEq = /* @__PURE__ */ strictEq<boolean>()

/** Standard `Eq<String>` dictionary. */
export const stringEq = /* @__PURE__ */ strictEq<string>()

/** Standard `Eq<Char>` dictionary. */
export const charEq = /* @__PURE__ */ strictEq<string>()

/** Standard `Eq<Unit>` dictionary. */
export const unitEq = /* @__PURE__ */ strictEq<undefined>()

// Equality of standard error types whose variants carry nothing, one Int or
// String, or a record of Int and String fields. It compares the tag, then the
// payload; for a record payload it compares only the fields the variant
// declares, as a derived Eq does, so fields a wider record brought along
// through width subtyping are ignored.
type PlainErrorValue = { readonly tag: string; readonly value?: unknown }

const plainErrorEq = (
  recordFields: Readonly<Record<string, readonly string[]>>
): Eq<unknown> =>
  Object.freeze({
    eq:
      (left: unknown) =>
      (right: unknown): boolean => {
        const a = left as PlainErrorValue
        const b = right as PlainErrorValue
        if (a.tag !== b.tag) return false
        const fields = recordFields[a.tag]
        if (fields === undefined) return a.value === b.value
        const x = a.value as Readonly<Record<string, unknown>>
        const y = b.value as Readonly<Record<string, unknown>>
        return fields.every((field) => x[field] === y[field])
      },
  })

const plainDomErrorEq = /* @__PURE__ */ plainErrorEq({})

/** Standard `Eq<IntParseError>` dictionary. */
export const intParseErrorEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq({
  InvalidIntDigit: ["offset", "radix"],
})

/** Standard `Eq<ByteError>` dictionary. */
export const byteErrorEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq({})

/** Standard `Eq<BytesSliceError>` dictionary. */
export const bytesSliceErrorEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq({
  InvalidByteRange: ["start", "end", "length"],
})

/** Standard `Eq<Utf8DecodeError>` dictionary. */
export const utf8DecodeErrorEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq({
  InvalidUtf8: ["offset"],
})

/** Standard `Eq<DateTimeError>` dictionary. */
export const dateTimeErrorEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq({
  InvalidDate: ["year", "month", "day"],
  InvalidTime: ["hour", "minute", "second", "nanosecond"],
  InvalidDateTimeText: ["offset"],
})

/** Standard `Eq<DurationError>` dictionary. */
export const durationErrorEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq({})

/** Standard `Eq<TimeZoneError>` dictionary. */
export const timeZoneErrorEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq({
  TimeZoneDatabaseVersionMismatch: ["required", "actual"],
})

/** Standard `Eq<RandomConfigError>` dictionary. */
export const randomConfigErrorEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq({})

/** Standard `Eq<EntropyConfigError>` dictionary. */
export const entropyConfigErrorEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq(
  {}
)

/** Standard `Eq<EntropyError>` dictionary. */
export const entropyErrorEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq({})

/** Standard `Eq<ScheduleError>` dictionary. */
export const scheduleErrorEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq({})

/** Standard `Eq<ParallelismError>` dictionary. */
export const parallelismErrorEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq({})

/** Standard `Eq<QueueCreateError>` dictionary. */
export const queueCreateErrorEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq({})

/** Standard `Eq<QueueClosed>` dictionary. */
export const queueClosedEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq({})

/** Standard `Eq<SemaphoreCreateError>` dictionary. */
export const semaphoreCreateErrorEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq(
  {}
)

/** Standard `Eq<BufferCapacityError>` dictionary. */
export const bufferCapacityErrorEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq(
  {}
)

/** Standard `Eq<DropStrategy>` dictionary. */
export const dropStrategyEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq({})

/** Standard `Eq<LinkTarget>` dictionary. */
export const linkTargetEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq({})

/** Standard `Eq<HtmlBuildError>` dictionary. */
export const htmlBuildErrorEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq({})

/** Standard `Eq<Ordering>` dictionary. */
export const orderingEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq({})

/** Standard `Eq<LoopControl>` dictionary. */
export const loopControlEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq({})

/** Standard `Eq<LogLevel>` dictionary. */
export const logLevelEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq({})

/** Standard `Eq<SseBuildError>` dictionary. */
export const sseBuildErrorEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq({})

/** Standard `Eq<WebSocketError>` dictionary. */
export const webSocketErrorEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq({})

/** Standard `Eq<SseParseError>` dictionary. */
export const sseParseErrorEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq({})

/** Standard `Eq<MultipartBuildError>` dictionary. */
export const multipartBuildErrorEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq(
  {}
)

/** Standard `Eq<BlobBuildError>` dictionary. */
export const blobBuildErrorEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq({})

/** Standard `Eq<BlobReadError>` dictionary. */
export const blobReadErrorEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq({
  BlobReadLimitExceeded: ["limitBytes", "sizeBytes"],
})

/** Standard `Eq<UrlBuildError>` dictionary. */
export const urlBuildErrorEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq({
  InvalidUrl: ["offset"],
  InvalidPercentEncoding: ["offset"],
})

/** Standard `Eq<NavigationError>` dictionary. */
export const navigationErrorEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq({
  CrossOriginNavigation: ["expected", "actual"],
})

/** Standard `Eq<StorageArea>` dictionary. */
export const storageAreaEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq({})

/** Standard `Eq<StorageError>` dictionary. */
export const storageErrorEq: Eq<unknown> = /* @__PURE__ */ Object.freeze({
  eq:
    (left: unknown) =>
    (right: unknown): boolean => {
      const a = left as StorageError
      const b = right as StorageError
      if (a.tag !== b.tag) return false
      const x: Readonly<Record<string, unknown>> = a.value
      const y: Readonly<Record<string, unknown>> = b.value
      return (
        a.value.area.tag === b.value.area.tag &&
        x["key"] === y["key"] &&
        x["message"] === y["message"]
      )
    },
})

/** Standard `Eq<HydrationMode>` dictionary. */
export const hydrationModeEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq({})

/** Standard `Eq<CleanupMode>` dictionary. */
export const cleanupModeEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq({})

/** Standard `Eq<DomOptions>` dictionary. */
export const domOptionsEq: Eq<DomOptions> = /* @__PURE__ */ Object.freeze({
  eq: (left: DomOptions) => (right: DomOptions) =>
    left.eventCapacity === right.eventCapacity &&
    left.hydration.tag === right.hydration.tag &&
    left.cleanup.tag === right.cleanup.tag,
})

/** Standard `Eq<DomError>` dictionary. */
export const domErrorEq: Eq<DomError> = /* @__PURE__ */ Object.freeze({
  eq: (left: DomError) => (right: DomError) => {
    if (left.tag !== "HydrationMismatch" || right.tag !== "HydrationMismatch") {
      return plainDomErrorEq.eq(left)(right)
    }
    const a = left.value
    const b = right.value
    return (
      a.expected === b.expected &&
      a.actual === b.actual &&
      a.path.length === b.path.length &&
      a.path.every((step, index) => step === b.path[index])
    )
  },
})

/** Standard `Eq<SignalStart>` dictionary. */
export const signalStartEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq({})

/** Standard `Eq<BufferOverflowError>` dictionary. */
export const bufferOverflowErrorEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq(
  {}
)

/** Standard `Eq<StdinConfigError>` dictionary. */
export const stdinConfigErrorEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq({})

/** Standard `Eq<StdinError>` dictionary. */
export const stdinErrorEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq({
  InvalidStdinUtf8: ["offset"],
  StdinLineTooLong: ["limitBytes"],
})

/** Standard `Eq<PathError>` dictionary. */
export const pathErrorEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq({
  PathContainsNul: ["offset"],
  PathContainsBackslash: ["offset"],
})

/** Standard `Eq<FileSystemErrorKind>` dictionary. */
export const fileSystemErrorKindEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq(
  {}
)

/** Standard `Eq<ChildProcessConfigError>` dictionary. */
export const childProcessConfigErrorEq: Eq<unknown> =
  /* @__PURE__ */ plainErrorEq({ ArgumentContainsNul: ["index", "offset"] })

/** Standard `Eq<HttpBuildError>` dictionary. */
export const httpBuildErrorEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq({
  InvalidHttpUrl: ["offset"],
  InvalidHeaderValue: ["name", "offset"],
})

/** Standard `Eq<HttpError>` dictionary. */
export const httpErrorEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq({
  HttpRequestLengthMismatch: ["declared", "actual"],
  HttpResponseBodyLimitExceeded: ["limitBytes"],
})

/** Standard `Eq<RoundingMode>` dictionary. */
export const roundingModeEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq({})

/** Standard `Eq<IntDivisionError>` dictionary. */
export const intDivisionErrorEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq({})

/** Standard `Eq<IntPowerError>` dictionary. */
export const intPowerErrorEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq({})

/** Standard `Eq<FloatParseError>` dictionary. */
export const floatParseErrorEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq({
  InvalidFloat: ["offset"],
})

/** Standard `Eq<FloatConversionError>` dictionary. */
export const floatConversionErrorEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq(
  {}
)

/** Standard `Eq<ChildOutputChannel>` dictionary. */
export const childOutputChannelEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq(
  {}
)

/** Standard `Eq<HttpVersion>` dictionary. */
export const httpVersionEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq({})

type AssertionFields = Readonly<{
  message: string
  expected: Maybe<string>
  actual: Maybe<string>
}>

/** Standard `Eq<TestFailure>` dictionary. */
export const testFailureEq: Eq<unknown> = /* @__PURE__ */ Object.freeze({
  eq:
    (left: unknown) =>
    (right: unknown): boolean => {
      const a = left as PlainErrorValue
      const b = right as PlainErrorValue
      if (a.tag !== b.tag) return false
      if (a.tag !== "AssertionFailed") return a.value === b.value
      const x = a.value as AssertionFields
      const y = b.value as AssertionFields
      const text = maybeEq(stringEq)
      return (
        x.message === y.message &&
        text.eq(x.expected)(y.expected) &&
        text.eq(x.actual)(y.actual)
      )
    },
})

/** Standard `Eq<JsonPathSegment>` dictionary. */
export const jsonPathSegmentEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq({})

/** Standard `Eq<DecodeErrorKind>` dictionary. */
export const decodeErrorKindEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq({})

type JsonPath = readonly PlainErrorValue[]

const jsonPathEqual = (left: JsonPath, right: JsonPath): boolean =>
  left.length === right.length &&
  left.every((segment, index) => jsonPathSegmentEq.eq(segment)(right[index]))

type DecodeErrorFields = Readonly<{
  path: JsonPath
  kind: PlainErrorValue
}>

const decodeErrorEqual = (
  left: DecodeErrorFields,
  right: DecodeErrorFields
): boolean =>
  jsonPathEqual(left.path, right.path) &&
  decodeErrorKindEq.eq(left.kind)(right.kind)

/** Standard `Eq<DecodeError>` dictionary. It compares the declared fields. */
export const decodeErrorEq: Eq<unknown> = /* @__PURE__ */ Object.freeze({
  eq:
    (left: unknown) =>
    (right: unknown): boolean =>
      decodeErrorEqual(left as DecodeErrorFields, right as DecodeErrorFields),
})

type JsonParseErrorFields = Readonly<{
  offset: number
  message: string
  path: JsonPath
  field: string
}>

const jsonParseErrorEqual = (
  left: PlainErrorValue,
  right: PlainErrorValue
): boolean => {
  if (left.tag !== right.tag) return false
  const x = left.value as JsonParseErrorFields
  const y = right.value as JsonParseErrorFields
  return left.tag === "InvalidJsonSyntax"
    ? x.offset === y.offset && x.message === y.message
    : jsonPathEqual(x.path, y.path) && x.field === y.field
}

/** Standard `Eq<JsonParseError>` dictionary. */
export const jsonParseErrorEq: Eq<unknown> = /* @__PURE__ */ Object.freeze({
  eq:
    (left: unknown) =>
    (right: unknown): boolean =>
      jsonParseErrorEqual(left as PlainErrorValue, right as PlainErrorValue),
})

/** Standard `Eq<JsonReadError>` dictionary. */
export const jsonReadErrorEq: Eq<unknown> = /* @__PURE__ */ Object.freeze({
  eq:
    (left: unknown) =>
    (right: unknown): boolean => {
      const a = left as PlainErrorValue
      const b = right as PlainErrorValue
      if (a.tag !== b.tag) return false
      return a.tag === "JsonSyntaxFailure"
        ? jsonParseErrorEqual(
            a.value as PlainErrorValue,
            b.value as PlainErrorValue
          )
        : decodeErrorEqual(
            a.value as DecodeErrorFields,
            b.value as DecodeErrorFields
          )
    },
})

// Ord of an enumeration: constructors compare in their declaration order.
const declarationOrd = (tags: readonly string[]): Ord<unknown> & Eq<unknown> =>
  Object.freeze({
    ...plainErrorEq({}),
    compare: (left: unknown) => (right: unknown) => {
      const a = tags.indexOf((left as PlainErrorValue).tag)
      const b = tags.indexOf((right as PlainErrorValue).tag)
      return a < b ? Less : a > b ? Greater : Equal
    },
  })

/** Standard `Ord<ChildOutputChannel>` dictionary. */
export const childOutputChannelOrd: Ord<unknown> & Eq<unknown> =
  /* @__PURE__ */ declarationOrd(["ChildStdout", "ChildStderr"])

/** Standard `Ord<HttpVersion>` dictionary. */
export const httpVersionOrd: Ord<unknown> & Eq<unknown> =
  /* @__PURE__ */ declarationOrd([
    "HttpVersionUnknown",
    "Http1_0",
    "Http1_1",
    "Http2",
    "Http3",
  ])

/** Standard `Ord<FileType>` dictionary. */
export const fileTypeOrd: Ord<unknown> & Eq<unknown> =
  /* @__PURE__ */ declarationOrd([
    "RegularFile",
    "Directory",
    "SymbolicLink",
    "OtherFileType",
  ])

/** Standard `Eq<FileType>` dictionary. */
export const fileTypeEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq({})

/** Standard `Ord<FileSystemOperation>` dictionary. */
export const fileSystemOperationOrd: Ord<unknown> & Eq<unknown> =
  /* @__PURE__ */ declarationOrd([
    "ReadFile",
    "WriteFile",
    "OpenDirectory",
    "ReadMetadata",
    "CreateDirectory",
    "RemovePath",
    "MovePath",
    "CanonicalizePath",
    "CreateTemporary",
  ])

/** Standard `Eq<FileSystemOperation>` dictionary. */
export const fileSystemOperationEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq(
  {}
)

/** Standard `Eq<WriteMode>` dictionary. */
export const writeModeEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq({})

/** Standard `Ord<ProcessSignal>` dictionary. */
export const processSignalOrd: Ord<unknown> & Eq<unknown> =
  /* @__PURE__ */ declarationOrd([
    "Interrupt",
    "Terminate",
    "Hangup",
    "Quit",
    "User1",
    "User2",
  ])

/** Standard `Eq<ProcessSignal>` dictionary. */
export const processSignalEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq({})

// Equality of a variant whose payload is nothing, an Int, a String or a
// ProcessSignal. A ProcessSignal payload compares by its tag.
const signalPayloadEq: Eq<unknown> = /* @__PURE__ */ Object.freeze({
  eq:
    (left: unknown) =>
    (right: unknown): boolean => {
      const a = left as PlainErrorValue
      const b = right as PlainErrorValue
      if (a.tag !== b.tag) return false
      const x = a.value
      const y = b.value
      return typeof x === "object" && x !== null
        ? processSignalEq.eq(x)(y)
        : x === y
    },
})

/** Standard `Eq<ProcessError>` dictionary. */
export const processErrorEq: Eq<unknown> = signalPayloadEq

/** Standard `Eq<ChildExitStatus>` dictionary. */
export const childExitStatusEq: Eq<unknown> = signalPayloadEq

const ordLessOrEqualSymbol = /* @__PURE__ */ Symbol.for(
  "seseragi.runtime.ord.le"
)

export const intOrd: Ord<number> & Eq<number> = /* @__PURE__ */ (() =>
  Object.freeze({
    ...intEq,
    compare:
      (left: number) =>
      (right: number): Ordering =>
        left < right ? Less : left > right ? Greater : Equal,
    [ordLessOrEqualSymbol]: (left: number, right: number): boolean =>
      !(left > right),
  }))()

export const boolOrd: Ord<boolean> & Eq<boolean> = /* @__PURE__ */ (() =>
  Object.freeze({
    ...boolEq,
    compare:
      (left: boolean) =>
      (right: boolean): Ordering =>
        left === right ? Equal : left ? Greater : Less,
    [ordLessOrEqualSymbol]: (left: boolean, right: boolean): boolean =>
      !(left > right),
  }))()

export const charOrd: Ord<string> & Eq<string> = /* @__PURE__ */ (() =>
  Object.freeze({
    ...charEq,
    compare:
      (left: string) =>
      (right: string): Ordering =>
        intOrd.compare(left.codePointAt(0)!)(right.codePointAt(0)!),
    [ordLessOrEqualSymbol]: (left: string, right: string): boolean =>
      left.codePointAt(0)! <= right.codePointAt(0)!,
  }))()

/** Unicode scalar lexicographic comparison, deliberately not UTF-16 code-unit order. */
export function compareStringScalars(left: string, right: string): number {
  const leftLen = left.length
  const rightLen = right.length
  let a = 0
  let b = 0
  while (a < leftLen && b < rightLen) {
    const c1 = left.charCodeAt(a)
    const c2 = right.charCodeAt(b)
    if (c1 < 0xd800 && c2 < 0xd800) {
      if (c1 !== c2) return c1 - c2
      a += 1
      b += 1
    } else {
      const x = left.codePointAt(a)!
      const y = right.codePointAt(b)!
      if (x !== y) return x - y
      a += x > 0xffff ? 2 : 1
      b += y > 0xffff ? 2 : 1
    }
  }
  return a < leftLen ? 1 : b < rightLen ? -1 : 0
}

/** Unicode scalar lexicographic order, deliberately not UTF-16 code-unit order. */
export const stringOrd: Ord<string> & Eq<string> = /* @__PURE__ */ (() =>
  Object.freeze({
    ...stringEq,
    compare:
      (left: string) =>
      (right: string): Ordering => {
        const diff = compareStringScalars(left, right)
        return diff < 0 ? Less : diff > 0 ? Greater : Equal
      },
    [ordLessOrEqualSymbol]: (left: string, right: string): boolean =>
      compareStringScalars(left, right) <= 0,
  }))()

export const unitOrd: Ord<undefined> & Eq<undefined> = /* @__PURE__ */ (() =>
  Object.freeze({
    ...unitEq,
    compare:
      (_left: undefined) =>
      (_right: undefined): Ordering =>
        Equal,
  }))()

export const arrayEq = <Value>(element: Eq<Value>): Eq<ReadonlyArray<Value>> =>
  Object.freeze({
    eq:
      (left: ReadonlyArray<Value>) =>
      (right: ReadonlyArray<Value>): boolean => {
        if (left.length !== right.length) return false
        for (let index = 0; index < left.length; index += 1) {
          if (!element.eq(left[index] as Value)(right[index] as Value)) {
            return false
          }
        }
        return true
      },
  })

export const listEq = <Value>(element: Eq<Value>): Eq<List<Value>> =>
  Object.freeze({
    eq:
      (left: List<Value>) =>
      (right: List<Value>): boolean => {
        let leftCursor = left
        let rightCursor = right
        while (leftCursor.tag === "Cons" && rightCursor.tag === "Cons") {
          if (!element.eq(leftCursor.head)(rightCursor.head)) return false
          leftCursor = leftCursor.tail
          rightCursor = rightCursor.tail
        }
        return leftCursor.tag === "Empty" && rightCursor.tag === "Empty"
      },
  })

export const nonEmptyListEq = <Value>(
  element: Eq<Value>
): Eq<NonEmptyList<Value>> =>
  Object.freeze({
    eq:
      (left: NonEmptyList<Value>) =>
      (right: NonEmptyList<Value>): boolean =>
        element.eq(left.head)(right.head) &&
        listEq(element).eq(left.tail)(right.tail),
  })

export const tupleEq = <Value extends readonly unknown[]>(
  ...elements: { readonly [Index in keyof Value]: Eq<Value[Index]> }
): Eq<Value> =>
  Object.freeze({
    eq:
      (left: Value) =>
      (right: Value): boolean =>
        left.length === right.length &&
        elements.length === left.length &&
        elements.every((element, index) =>
          element.eq(left[index])(right[index])
        ),
  })

export const recordEq = <Value extends object>(
  names: ReadonlyArray<string>,
  optional: ReadonlyArray<boolean>,
  // Each dictionary takes the type of its own field.
  ...fields: ReadonlyArray<Eq<never>>
): Eq<Value> => {
  if (names.length !== optional.length || names.length !== fields.length) {
    throw new Error("record Eq metadata length mismatch")
  }
  return Object.freeze({
    eq:
      (left: Value) =>
      (right: Value): boolean => {
        const leftRecord = left as Readonly<Record<string, unknown>>
        const rightRecord = right as Readonly<Record<string, unknown>>
        for (let index = 0; index < names.length; index += 1) {
          const name = names[index] as string
          const leftHas = Object.hasOwn(leftRecord, name)
          const rightHas = Object.hasOwn(rightRecord, name)
          if (!(optional[index] as boolean) && (!leftHas || !rightHas)) {
            return false
          }
          if (leftHas !== rightHas) return false
          if (
            leftHas &&
            !(fields[index] as Eq<unknown>).eq(leftRecord[name])(
              rightRecord[name]
            )
          ) {
            return false
          }
        }
        return true
      },
  })
}

export const maybeEq = <Value>(element: Eq<Value>): Eq<Maybe<Value>> =>
  Object.freeze({
    eq:
      (left: Maybe<Value>) =>
      (right: Maybe<Value>): boolean =>
        left.tag === "Nothing"
          ? right.tag === "Nothing"
          : right.tag === "Just" && element.eq(left.value)(right.value),
  })

export const eitherEq = <Error, Value>(
  error: Eq<Error>,
  element: Eq<Value>
): Eq<Either<Error, Value>> =>
  Object.freeze({
    eq:
      (left: Either<Error, Value>) =>
      (right: Either<Error, Value>): boolean =>
        left.tag === "Left"
          ? right.tag === "Left" && error.eq(left.value)(right.value)
          : right.tag === "Right" && element.eq(left.value)(right.value),
  })

/** Compares constructors, then the payload with the evidence for its tag. */
function payloadEq<Value extends Readonly<{ tag: string }>>(
  payloads: Readonly<Record<string, Eq<never>>>
): Eq<Value> {
  return Object.freeze({
    eq: (left: Value) => (right: Value) => {
      if (left.tag !== right.tag) return false
      const payload = payloads[left.tag] as Eq<unknown> | undefined
      return (
        payload === undefined ||
        payload.eq((left as { value?: unknown }).value)(
          (right as { value?: unknown }).value
        )
      )
    },
  })
}

/** Standard `Eq<Sum<A>>` dictionary. */
export const sumEq = <A>(element: Eq<A>): Eq<Sum<A>> =>
  payloadEq({ Sum: element })

/** Standard `Eq<Product<A>>` dictionary. */
export const productEq = <A>(element: Eq<A>): Eq<Product<A>> =>
  payloadEq({ Product: element })

/** Standard `Eq<ReduceStep<A>>` dictionary. */
export const reduceStepEq = <A>(element: Eq<A>): Eq<ReduceStep<A>> =>
  payloadEq({ Next: element, Done: element })

/** Standard `Eq<EffectExit<E, A>>` dictionary. */
export const effectExitEq = <E, A>(
  failure: Eq<E>,
  success: Eq<A>
): Eq<EffectExit<E, A>> =>
  payloadEq({ EffectSucceeded: success, EffectFailed: failure })

/** Standard `Eq<FiberExit<E, A>>` dictionary. */
export const fiberExitEq = <E, A>(
  failure: Eq<E>,
  success: Eq<A>
): Eq<FiberExit<E, A>> =>
  payloadEq({ FiberSucceeded: success, FiberFailed: failure })

/** Standard `Eq<DomRuntimeError<E>>` dictionary. */
export const domRuntimeErrorEq = <E>(failure: Eq<E>): Eq<DomRuntimeError<E>> =>
  payloadEq({ DomFailure: domErrorEq, DispatchFailure: failure })

export const tupleOrd = <Value extends readonly unknown[]>(
  ...elements: {
    readonly [Index in keyof Value]: Ord<Value[Index]> & Eq<Value[Index]>
  }
): Ord<Value> & Eq<Value> =>
  Object.freeze({
    ...tupleEq<Value>(...elements),
    compare:
      (left: Value) =>
      (right: Value): Ordering => {
        for (let index = 0; index < elements.length; index += 1) {
          const order = elements[index]!.compare(left[index])(right[index])
          if (order.tag !== "Equal") return order
        }
        return Equal
      },
  })

/**
 * Standard `Eq<Path>` dictionary. Two paths are equal when their text is the
 * same; it does not normalize them or resolve them on the file system.
 */
export const pathEq: Eq<unknown> = /* @__PURE__ */ Object.freeze({
  eq:
    (left: unknown) =>
    (right: unknown): boolean =>
      renderPath(left as Path) === renderPath(right as Path),
})

/** Standard `Eq<Instant>` dictionary. It compares the nanosecond counts. */
export const instantEq: Eq<unknown> = /* @__PURE__ */ Object.freeze({
  eq:
    (left: unknown) =>
    (right: unknown): boolean =>
      instantNanoseconds(left as Instant) ===
      instantNanoseconds(right as Instant),
})

type Fields = Readonly<Record<string, unknown>>

// Equality of a struct: every declared field compares with its own Eq.
const structEq = (fields: Readonly<Record<string, Eq<never>>>): Eq<unknown> =>
  Object.freeze({
    eq:
      (left: unknown) =>
      (right: unknown): boolean => {
        const a = left as Fields
        const b = right as Fields
        return Object.entries(fields).every(([field, eq]) =>
          eq.eq(a[field] as never)(b[field] as never)
        )
      },
  })

const tagEq: Eq<unknown> = /* @__PURE__ */ plainErrorEq({})

// Nullary constructors compare by tag. Each other constructor supplies its
// own payload dictionary, including the declared fields of record payloads.
const variantEq = (
  payloads: Readonly<Record<string, Eq<never>>>
): Eq<unknown> =>
  Object.freeze({
    eq: (left: unknown) => (right: unknown) => {
      const a = left as PlainErrorValue
      const b = right as PlainErrorValue
      if (a.tag !== b.tag) return false
      const payload = payloads[a.tag]
      return payload === undefined
        ? a.value === b.value
        : payload.eq(a.value as never)(b.value as never)
    },
  })

// Object.is agrees with totalCompare on equality, including NaN and signed
// zero. This rule belongs to InvalidProbability alone, not to Float.
const probabilityEq: Eq<number> = {
  eq: (a) => (b) => Object.is(a, b),
}
export const randomRangeErrorEq = /* @__PURE__ */ variantEq({
  EmptyRandomIntRange: /* @__PURE__ */ structEq({
    lower: intEq,
    upperExclusive: intEq,
  }),
  InvalidProbability: probabilityEq,
})

export const durationEq: Eq<Duration> = /* @__PURE__ */ Object.freeze({
  eq: (a: Duration) => (b: Duration) =>
    durationNanoseconds(a) === durationNanoseconds(b),
})
const durationInteger = (value: Duration): BigIntValue =>
  durationNanoseconds(value) as BigIntValue
/** Orders durations by length. */
export const durationOrd: Ord<Duration> & Eq<Duration> =
  /* @__PURE__ */ Object.freeze({
    eq: (a: Duration) => (b: Duration) =>
      durationNanoseconds(a) === durationNanoseconds(b),
    compare: (a: Duration) => (b: Duration) =>
      bigIntOrd.compare(durationInteger(a))(durationInteger(b)),
  })
/** The hash of the nanoseconds, by the rule of `Hash<BigInt>`. */
export const durationHash: Hash<Duration> = /* @__PURE__ */ Object.freeze({
  hash: (value: Duration) => bigIntHash.hash(durationInteger(value)),
})
export const scheduleDecisionEq = /* @__PURE__ */ variantEq({
  ScheduleContinue: durationEq,
})

const equalBytes = (left: Bytes, right: Bytes): boolean => {
  if (left.length !== right.length) return false
  for (let index = 0; index < left.length; index += 1) {
    if (left[index] !== right[index]) return false
  }
  return true
}

/** Standard `Eq<Bytes>` dictionary: equal length and equal bytes. */
export const bytesEq: Eq<Bytes> = /* @__PURE__ */ Object.freeze({
  eq:
    (left) =>
    (right): boolean =>
      equalBytes(left, right),
})

export const childInputEq = /* @__PURE__ */ variantEq({
  WriteChildStdin: bytesEq,
  SignalChild: processSignalEq,
})
export const childEventEq = /* @__PURE__ */ variantEq({
  ChildStdoutChunk: bytesEq,
  ChildStderrChunk: bytesEq,
  ChildExitedWith: childExitStatusEq,
})
export const capturedProcessEq = /* @__PURE__ */ structEq({
  status: childExitStatusEq,
  stdout: bytesEq,
  stderr: bytesEq,
})

export const statusEq = intEq
// The runtime stores lower-case names and preserves duplicate entries.
export const headersEq: Eq<Headers> = /* @__PURE__ */ Object.freeze({
  eq: (a: Headers) => (b: Headers) =>
    a.length === b.length &&
    a.every(({ name, value }, index) => {
      const other = b[index]
      return other?.name === name && other.value === value
    }),
})
export const responseHeadEq = /* @__PURE__ */ structEq({
  version: httpVersionEq,
  status: statusEq,
  headers: headersEq,
})
export const responseEq = /* @__PURE__ */ structEq({
  head: responseHeadEq,
  body: bytesEq,
  trailers: headersEq,
})
export const httpEventEq = /* @__PURE__ */ variantEq({
  InformationalResponse: responseHeadEq,
  ResponseStarted: responseHeadEq,
  ResponseBodyChunk: bytesEq,
  ResponseTrailers: headersEq,
})

/** Standard `Eq<FileSystemError>` dictionary. */
export const fileSystemErrorEq: Eq<unknown> = /* @__PURE__ */ structEq({
  operation: tagEq,
  path: pathEq,
  otherPath: /* @__PURE__ */ maybeEq(pathEq),
  kind: fileSystemErrorKindEq,
})

/** Standard `Eq<FileMetadata>` dictionary. */
export const fileMetadataEq: Eq<unknown> = /* @__PURE__ */ structEq({
  fileType: tagEq,
  sizeBytes: intEq,
  modified: /* @__PURE__ */ maybeEq(instantEq),
  created: /* @__PURE__ */ maybeEq(instantEq),
})

/** Standard `Eq<DirectoryEntry>` dictionary. */
export const directoryEntryEq: Eq<unknown> = /* @__PURE__ */ structEq({
  name: stringEq,
  path: pathEq,
  fileType: /* @__PURE__ */ maybeEq(tagEq),
})

/** Standard `Eq<FileTextError>` dictionary. */
export const fileTextErrorEq: Eq<unknown> = /* @__PURE__ */ Object.freeze({
  eq:
    (left: unknown) =>
    (right: unknown): boolean => {
      const a = left as PlainErrorValue
      const b = right as PlainErrorValue
      if (a.tag !== b.tag) return false
      const payload =
        a.tag === "FileAccessFailure" ? fileSystemErrorEq : utf8DecodeErrorEq
      return payload.eq(a.value)(b.value)
    },
})

/** Standard `Eq<Executable>` dictionary. */
export const executableEq: Eq<unknown> = /* @__PURE__ */ Object.freeze({
  eq:
    (left: unknown) =>
    (right: unknown): boolean => {
      const a = left as PlainErrorValue
      const b = right as PlainErrorValue
      if (a.tag !== b.tag) return false
      return a.tag === "ExecutablePath"
        ? pathEq.eq(a.value)(b.value)
        : a.value === b.value
    },
})

// The record payloads of ChildProcessError, each with its declared fields.
const childProcessErrorPayloads: Readonly<Record<string, Eq<unknown>>> =
  /* @__PURE__ */ Object.freeze({
    ChildSpawnFailed: /* @__PURE__ */ structEq({
      executable: executableEq,
      detail: stringEq,
    }),
    ChildOutputReadFailed: /* @__PURE__ */ structEq({
      channel: tagEq,
      detail: stringEq,
    }),
    ChildOutputLimitExceeded: /* @__PURE__ */ structEq({
      channel: tagEq,
      limitBytes: intEq,
    }),
    UnsupportedChildSignal: tagEq,
  })

/** Standard `Eq<ChildProcessError>` dictionary. */
export const childProcessErrorEq: Eq<unknown> = /* @__PURE__ */ Object.freeze({
  eq:
    (left: unknown) =>
    (right: unknown): boolean => {
      const a = left as PlainErrorValue
      const b = right as PlainErrorValue
      if (a.tag !== b.tag) return false
      const payload = childProcessErrorPayloads[a.tag]
      return payload === undefined
        ? a.value === b.value
        : payload.eq(a.value)(b.value)
    },
})
