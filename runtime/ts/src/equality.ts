import type { List, NonEmptyList } from "./list"
import type { Ord } from "./sequence"
import {
  type Either,
  Equal,
  Greater,
  Less,
  type Maybe,
  type Ordering,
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
export const intEq = strictEq<number>()

/** Standard `Eq<Bool>` dictionary. */
export const boolEq = strictEq<boolean>()

/** Standard `Eq<String>` dictionary. */
export const stringEq = strictEq<string>()

/** Standard `Eq<Char>` dictionary. */
export const charEq = strictEq<string>()

/** Standard `Eq<Unit>` dictionary. */
export const unitEq = strictEq<undefined>()

// Equality of standard values built only from tags, Int, String and records
// of them, such as most standard error types. It compares their structure, as
// a derived Eq does.
const plainDataEqual = (left: unknown, right: unknown): boolean => {
  if (left === right) return true
  if (
    typeof left !== "object" ||
    typeof right !== "object" ||
    left === null ||
    right === null
  ) {
    return false
  }
  const leftKeys = Object.keys(left)
  if (leftKeys.length !== Object.keys(right).length) return false
  for (const key of leftKeys) {
    if (!Object.hasOwn(right, key)) return false
    if (
      !plainDataEqual(
        (left as Record<string, unknown>)[key],
        (right as Record<string, unknown>)[key]
      )
    ) {
      return false
    }
  }
  return true
}

const plainDataEq: Eq<unknown> = /* @__PURE__ */ Object.freeze({
  eq:
    (left: unknown) =>
    (right: unknown): boolean =>
      plainDataEqual(left, right),
})

/** Standard `Eq<IntParseError>` dictionary. */
export const intParseErrorEq: Eq<unknown> = plainDataEq

/** Standard `Eq<ByteError>` dictionary. */
export const byteErrorEq: Eq<unknown> = plainDataEq

/** Standard `Eq<BytesSliceError>` dictionary. */
export const bytesSliceErrorEq: Eq<unknown> = plainDataEq

/** Standard `Eq<Utf8DecodeError>` dictionary. */
export const utf8DecodeErrorEq: Eq<unknown> = plainDataEq

/** Standard `Eq<DateTimeError>` dictionary. */
export const dateTimeErrorEq: Eq<unknown> = plainDataEq

/** Standard `Eq<DurationError>` dictionary. */
export const durationErrorEq: Eq<unknown> = plainDataEq

/** Standard `Eq<TimeZoneError>` dictionary. */
export const timeZoneErrorEq: Eq<unknown> = plainDataEq

/** Standard `Eq<RandomConfigError>` dictionary. */
export const randomConfigErrorEq: Eq<unknown> = plainDataEq

/** Standard `Eq<EntropyConfigError>` dictionary. */
export const entropyConfigErrorEq: Eq<unknown> = plainDataEq

/** Standard `Eq<EntropyError>` dictionary. */
export const entropyErrorEq: Eq<unknown> = plainDataEq

/** Standard `Eq<ScheduleError>` dictionary. */
export const scheduleErrorEq: Eq<unknown> = plainDataEq

/** Standard `Eq<ParallelismError>` dictionary. */
export const parallelismErrorEq: Eq<unknown> = plainDataEq

/** Standard `Eq<QueueCreateError>` dictionary. */
export const queueCreateErrorEq: Eq<unknown> = plainDataEq

/** Standard `Eq<QueueClosed>` dictionary. */
export const queueClosedEq: Eq<unknown> = plainDataEq

/** Standard `Eq<SemaphoreCreateError>` dictionary. */
export const semaphoreCreateErrorEq: Eq<unknown> = plainDataEq

/** Standard `Eq<BufferCapacityError>` dictionary. */
export const bufferCapacityErrorEq: Eq<unknown> = plainDataEq

/** Standard `Eq<StdinConfigError>` dictionary. */
export const stdinConfigErrorEq: Eq<unknown> = plainDataEq

/** Standard `Eq<StdinError>` dictionary. */
export const stdinErrorEq: Eq<unknown> = plainDataEq

/** Standard `Eq<PathError>` dictionary. */
export const pathErrorEq: Eq<unknown> = plainDataEq

/** Standard `Eq<FileSystemErrorKind>` dictionary. */
export const fileSystemErrorKindEq: Eq<unknown> = plainDataEq

/** Standard `Eq<ChildProcessConfigError>` dictionary. */
export const childProcessConfigErrorEq: Eq<unknown> = plainDataEq

/** Standard `Eq<HttpBuildError>` dictionary. */
export const httpBuildErrorEq: Eq<unknown> = plainDataEq

/** Standard `Eq<HttpError>` dictionary. */
export const httpErrorEq: Eq<unknown> = plainDataEq

const ordLessOrEqualSymbol = /* @__PURE__ */ Symbol.for(
  "seseragi.runtime.ord.le"
)

export const intOrd: Ord<number> & Eq<number> = /* @__PURE__ */ Object.freeze({
  ...intEq,
  compare:
    (left: number) =>
    (right: number): Ordering =>
      left < right ? Less : left > right ? Greater : Equal,
  [ordLessOrEqualSymbol]: (left: number, right: number): boolean =>
    !(left > right),
})

export const boolOrd: Ord<boolean> & Eq<boolean> =
  /* @__PURE__ */ Object.freeze({
    ...boolEq,
    compare:
      (left: boolean) =>
      (right: boolean): Ordering =>
        left === right ? Equal : left ? Greater : Less,
    [ordLessOrEqualSymbol]: (left: boolean, right: boolean): boolean =>
      !(left > right),
  })

export const charOrd: Ord<string> & Eq<string> = /* @__PURE__ */ Object.freeze({
  ...charEq,
  compare:
    (left: string) =>
    (right: string): Ordering =>
      intOrd.compare(left.codePointAt(0)!)(right.codePointAt(0)!),
  [ordLessOrEqualSymbol]: (left: string, right: string): boolean =>
    left.codePointAt(0)! <= right.codePointAt(0)!,
})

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
export const stringOrd: Ord<string> & Eq<string> =
  /* @__PURE__ */ Object.freeze({
    ...stringEq,
    compare:
      (left: string) =>
      (right: string): Ordering => {
        const diff = compareStringScalars(left, right)
        return diff < 0 ? Less : diff > 0 ? Greater : Equal
      },
    [ordLessOrEqualSymbol]: (left: string, right: string): boolean =>
      compareStringScalars(left, right) <= 0,
  })

export const unitOrd: Ord<undefined> & Eq<undefined> =
  /* @__PURE__ */ Object.freeze({
    ...unitEq,
    compare:
      (_left: undefined) =>
      (_right: undefined): Ordering =>
        Equal,
  })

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
  ...fields: ReadonlyArray<Eq<unknown>>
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
