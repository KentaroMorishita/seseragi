import { type Either, Just, Left, type Maybe, Nothing, Right } from "./sum"
import { copySubstring, utf8Width } from "./text-core"
import {
  extendedPictographic,
  graphemeBreak,
  indicConjunctBreak,
} from "./unicode-properties"

export type GraphemeSliceError = {
  readonly tag: "InvalidGraphemeRange"
  readonly value: {
    readonly start: number
    readonly end: number
    readonly length: number
  }
}
export const InvalidGraphemeRange = (
  value: GraphemeSliceError["value"]
): GraphemeSliceError => ({ tag: "InvalidGraphemeRange", value })

export const graphemeSliceErrorEq = /* @__PURE__ */ Object.freeze({
  eq: (left: GraphemeSliceError) => (right: GraphemeSliceError) =>
    left.value.start === right.value.start &&
    left.value.end === right.value.end &&
    left.value.length === right.value.length,
})

// Indices match the pinned Grapheme_Cluster_Break projection. Never use ICU.
const CR = 1,
  LF = 2,
  CONTROL = 3,
  EXTEND = 4,
  ZWJ = 5,
  RI = 6,
  PREPEND = 7,
  SPACING_MARK = 8,
  L = 9,
  V = 10,
  T = 11,
  LV = 12,
  LVT = 13
const control = (value: number): boolean =>
  value === CR || value === LF || value === CONTROL

const asciiBreak = (code: number): number =>
  code === 0x0d
    ? CR
    : code === 0x0a
      ? LF
      : code < 0x20 || code === 0x7f
        ? CONTROL
        : 0

function isJoined(
  previous: number,
  current: number,
  conjunct: number,
  indic: number,
  pictographic: boolean,
  emoji: number,
  regionalRun: number
): boolean {
  if (previous === CR && current === LF) return true // GB3
  if (control(previous) || control(current)) return false // GB4/5
  if (
    previous === L &&
    (current === L || current === V || current === LV || current === LVT)
  ) {
    return true // GB6
  }
  if ((previous === LV || previous === V) && (current === V || current === T)) {
    return true // GB7
  }
  if ((previous === LVT || previous === T) && current === T) return true // GB8
  if (current === EXTEND || current === ZWJ || current === SPACING_MARK) {
    return true // GB9/9a
  }
  if (previous === PREPEND) return true // GB9b
  if (conjunct === 1 && indic === 2) return true // GB9c
  if (pictographic && emoji === 2) return true // GB11
  if (previous === RI && current === RI && (regionalRun & 1) === 1) {
    return true // GB12/13
  }
  return false
}

/** Streaming UAX #29 extended boundaries, including GB9c, GB11 and RI parity. */
export function* boundaries(
  text: string
): Generator<{ index: number; byte: number }> {
  const len = text.length
  let index = 0
  let byte = 0
  let previous = -1
  let regionalRun = 0
  let emoji = 0
  let indic = 0
  yield { index: 0, byte: 0 }
  while (index < len) {
    let point = text.charCodeAt(index)
    let step = 1
    if (point < 0x80) {
      const current = asciiBreak(point)
      const joined =
        previous === CR
          ? current === LF
          : previous === PREPEND && !control(current)
      if (index !== 0 && !joined) yield { index, byte }
      regionalRun = 0
      emoji = 0
      indic = 0
      previous = current
      index += 1
      byte += 1
      continue
    }
    if (point >= 0xd800 && point <= 0xdbff && index + 1 < len) {
      const low = text.charCodeAt(index + 1)
      if (low >= 0xdc00 && low <= 0xdfff) {
        point = 0x10000 + ((point - 0xd800) << 10) + (low - 0xdc00)
        step = 2
      }
    }
    const current = graphemeBreak(point)
    const conjunct = indicConjunctBreak(point)
    const pictographic = extendedPictographic(point)
    if (
      index !== 0 &&
      !isJoined(
        previous,
        current,
        conjunct,
        indic,
        pictographic,
        emoji,
        regionalRun
      )
    ) {
      yield { index, byte }
    }
    regionalRun = current === RI ? regionalRun + 1 : 0
    if (pictographic) emoji = 1
    else if (current === EXTEND && emoji === 1) {
      /* EP Extend* */
    } else if (current === ZWJ && emoji === 1) emoji = 2
    else emoji = 0
    if (conjunct === 1) indic = 1
    else if (conjunct === 3 && indic !== 0) indic = 2
    else if (conjunct !== 2) indic = 0
    previous = current
    index += step
    byte += utf8Width(point)
  }
  if (index !== 0) yield { index, byte }
}

function scanBoundaries(
  text: string,
  trackBytes: boolean,
  onBoundary: (index: number, byte: number) => boolean | undefined
): void {
  const len = text.length
  if (onBoundary(0, 0)) return
  if (len === 0) return
  let index = 0
  let byte = 0
  let previous = -1
  let regionalRun = 0
  let emoji = 0
  let indic = 0
  while (index < len) {
    let point = text.charCodeAt(index)
    if (point < 0x80) {
      const current = asciiBreak(point)
      const joined =
        previous === CR
          ? current === LF
          : previous === PREPEND && !control(current)
      if (index !== 0 && !joined && onBoundary(index, byte)) return
      regionalRun = 0
      emoji = 0
      indic = 0
      previous = current
      index += 1
      byte += 1
      continue
    }
    let step = 1
    if (point >= 0xd800 && point <= 0xdbff && index + 1 < len) {
      const low = text.charCodeAt(index + 1)
      if (low >= 0xdc00 && low <= 0xdfff) {
        point = 0x10000 + ((point - 0xd800) << 10) + (low - 0xdc00)
        step = 2
      }
    }
    const current = graphemeBreak(point)
    const conjunct = indicConjunctBreak(point)
    const pictographic = extendedPictographic(point)
    if (
      index !== 0 &&
      !isJoined(
        previous,
        current,
        conjunct,
        indic,
        pictographic,
        emoji,
        regionalRun
      ) &&
      onBoundary(index, byte)
    ) {
      return
    }
    regionalRun = current === RI ? regionalRun + 1 : 0
    if (pictographic) emoji = 1
    else if (current === EXTEND && emoji === 1) {
      /* EP Extend* */
    } else if (current === ZWJ && emoji === 1) emoji = 2
    else emoji = 0
    if (conjunct === 1) indic = 1
    else if (conjunct === 3 && indic !== 0) indic = 2
    else if (conjunct !== 2) indic = 0
    previous = current
    index += step
    if (trackBytes) byte += utf8Width(point)
  }
  onBoundary(index, byte)
}

export function length(text: string): number {
  const len = text.length
  if (len === 0) return 0
  let count = 0
  let previous = -1
  let regionalRun = 0
  let emoji = 0
  let indic = 0
  let index = 0
  while (index < len) {
    let point = text.charCodeAt(index)
    if (point < 0x80) {
      const current = asciiBreak(point)
      const joined =
        previous === CR
          ? current === LF
          : previous === PREPEND && !control(current)
      if (!joined) count += 1
      regionalRun = 0
      emoji = 0
      indic = 0
      previous = current
      index += 1
      continue
    }
    let step = 1
    if (point >= 0xd800 && point <= 0xdbff && index + 1 < len) {
      const low = text.charCodeAt(index + 1)
      if (low >= 0xdc00 && low <= 0xdfff) {
        point = 0x10000 + ((point - 0xd800) << 10) + (low - 0xdc00)
        step = 2
      }
    }
    const current = graphemeBreak(point)
    const conjunct = indicConjunctBreak(point)
    const pictographic = extendedPictographic(point)
    if (
      index === 0 ||
      !isJoined(
        previous,
        current,
        conjunct,
        indic,
        pictographic,
        emoji,
        regionalRun
      )
    ) {
      count += 1
    }
    regionalRun = current === RI ? regionalRun + 1 : 0
    if (pictographic) emoji = 1
    else if (current === EXTEND && emoji === 1) {
      /* EP Extend* */
    } else if (current === ZWJ && emoji === 1) emoji = 2
    else emoji = 0
    if (conjunct === 1) indic = 1
    else if (conjunct === 3 && indic !== 0) indic = 2
    else if (conjunct !== 2) indic = 0
    previous = current
    index += step
  }
  return count
}

export function clusters(text: string): ReadonlyArray<string> {
  const output: string[] = []
  let previous = 0
  scanBoundaries(text, false, (index) => {
    if (index !== 0) {
      output.push(
        index - previous === 1
          ? String.fromCharCode(text.charCodeAt(previous))
          : copySubstring(text, previous, index)
      )
    }
    previous = index
    return undefined
  })
  return output
}

export function byteBoundaries(text: string): ReadonlyArray<number> {
  const output: number[] = []
  scanBoundaries(text, true, (_index, byte) => {
    output.push(byte)
    return undefined
  })
  return output
}

export function at(index: number, text: string): Maybe<string> {
  if (!Number.isInteger(index) || index < 0) return Nothing
  let cluster = -1
  let previous = 0
  let found: Maybe<string> = Nothing
  scanBoundaries(text, false, (boundaryIndex) => {
    if (cluster === index) {
      found = Just(copySubstring(text, previous, boundaryIndex))
      return true
    }
    previous = boundaryIndex
    cluster += 1
    return undefined
  })
  return found
}

export function slice(
  start: number,
  end: number,
  text: string
): Either<GraphemeSliceError, string> {
  let size = -1
  let first = 0
  let last = 0
  scanBoundaries(text, false, (boundaryIndex) => {
    size += 1
    if (size === start) first = boundaryIndex
    if (size === end) last = boundaryIndex
    return undefined
  })
  return !Number.isInteger(start) ||
    !Number.isInteger(end) ||
    start < 0 ||
    start > end ||
    end > size
    ? Left(InvalidGraphemeRange({ start, end, length: size }))
    : Right(copySubstring(text, first, last))
}
