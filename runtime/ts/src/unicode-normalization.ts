import { stringFromPoints } from "./text-core"
import {
  CANONICAL_DECOMPOSITION,
  COMPATIBILITY_DECOMPOSITION,
  COMPOSITIONS,
} from "./unicode-data"
import { combiningClass } from "./unicode-properties"

const UNICODE_PLANE_STRIDE = 0x110000
let compositionTable: Map<number, number> | null = null

function getCompositionTable(): Map<number, number> {
  if (compositionTable !== null) return compositionTable
  const table = new Map<number, number>()
  for (const [key, value] of Object.entries(COMPOSITIONS)) {
    const comma = key.indexOf(",")
    const first = Number(key.slice(0, comma))
    const second = Number(key.slice(comma + 1))
    table.set(first * UNICODE_PLANE_STRIDE + second, value)
  }
  compositionTable = table
  return table
}

function decompose(point: number, compatibility: boolean, output: number[]) {
  if (point < (compatibility ? 0xa0 : 0xc0)) {
    output.push(point)
    return
  }
  const syllable = point - 0xac00
  if (syllable >= 0 && syllable < 11172) {
    output.push(0x1100 + ((syllable / 588) | 0))
    output.push(0x1161 + (((syllable % 588) / 28) | 0))
    const trail = syllable % 28
    if (trail !== 0) output.push(0x11a7 + trail)
    return
  }
  const mapping =
    (compatibility ? COMPATIBILITY_DECOMPOSITION[point] : undefined) ??
    CANONICAL_DECOMPOSITION[point]
  if (mapping !== undefined) {
    for (let i = 0; i < mapping.length; i += 1) {
      decompose(mapping[i]!, compatibility, output)
    }
  } else {
    output.push(point)
  }
}

/** Stable in-place CCC ordering: O(1) for short runs and linear bucket sort for long runs. */
function orderInPlace(points: number[]): void {
  const len = points.length
  let i = 0
  while (i < len) {
    let ccc = combiningClass(points[i]!)
    if (ccc === 0) {
      i += 1
      continue
    }
    const start = i
    i += 1
    while (i < len) {
      const nextCcc = combiningClass(points[i]!)
      if (nextCcc === 0) break
      i += 1
    }
    const runLen = i - start
    if (runLen === 1) continue
    if (runLen <= 16) {
      for (let j = start + 1; j < i; j += 1) {
        const point = points[j]!
        ccc = combiningClass(point)
        let k = j - 1
        while (k >= start && combiningClass(points[k]!) > ccc) {
          points[k + 1] = points[k]!
          k -= 1
        }
        points[k + 1] = point
      }
    } else {
      const buckets: (number[] | undefined)[] = new Array(256)
      for (let j = start; j < i; j += 1) {
        const point = points[j]!
        const c = combiningClass(point)
        const bucket = buckets[c]
        if (bucket !== undefined) bucket.push(point)
        else buckets[c] = [point]
      }
      let write = start
      for (let c = 1; c < 256; c += 1) {
        const bucket = buckets[c]
        if (bucket === undefined) continue
        for (let b = 0; b < bucket.length; b += 1) {
          points[write] = bucket[b]!
          write += 1
        }
      }
    }
  }
}

function composite(first: number, second: number): number | undefined {
  if (second < 0x300) return undefined
  if (
    first >= 0x1100 &&
    first < 0x1113 &&
    second >= 0x1161 &&
    second < 0x1176
  ) {
    return 0xac00 + (first - 0x1100) * 588 + (second - 0x1161) * 28
  }
  if (
    first >= 0xac00 &&
    first < 0xd7a4 &&
    (first - 0xac00) % 28 === 0 &&
    second > 0x11a7 &&
    second < 0x11c3
  ) {
    return first + second - 0x11a7
  }
  return getCompositionTable().get(first * UNICODE_PLANE_STRIDE + second)
}

function composeInPlace(points: number[]): void {
  let write = 0
  let starter = -1
  let lastClass = 0
  for (let i = 0; i < points.length; i += 1) {
    const point = points[i]!
    const ccc = combiningClass(point)
    const combined =
      starter >= 0 && (lastClass === 0 || lastClass < ccc)
        ? composite(points[starter]!, point)
        : undefined
    if (combined !== undefined) {
      points[starter] = combined
    } else {
      if (ccc === 0) starter = write
      points[write] = point
      write += 1
      lastClass = ccc
    }
  }
  points.length = write
}

export function normalizeText(
  form: "NFC" | "NFD" | "NFKC" | "NFKD",
  text: string
): string {
  const len = text.length
  let index = 0
  while (index < len && text.charCodeAt(index) < 0x80) index += 1
  if (index === len) return text

  const decomposed: number[] = []
  for (let prefix = 0; prefix < index; prefix += 1) {
    decomposed.push(text.charCodeAt(prefix))
  }
  const compatibility = form === "NFKC" || form === "NFKD"
  while (index < len) {
    const unit = text.charCodeAt(index)
    let point = unit
    if (unit >= 0xd800 && unit <= 0xdbff && index + 1 < len) {
      const low = text.charCodeAt(index + 1)
      if (low >= 0xdc00 && low <= 0xdfff) {
        point = 0x10000 + ((unit - 0xd800) << 10) + (low - 0xdc00)
        index += 2
      } else {
        index += 1
      }
    } else {
      index += 1
    }
    decompose(point, compatibility, decomposed)
  }
  orderInPlace(decomposed)
  if (form === "NFC" || form === "NFKC") {
    composeInPlace(decomposed)
  }
  return stringFromPoints(decomposed)
}
