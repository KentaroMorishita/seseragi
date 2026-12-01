import { stringFromPoints } from "./text-core"
import {
  FINAL_SIGMA,
  FULL_FOLD,
  LOWER,
  SIMPLE_FOLD,
  UPPER,
} from "./unicode-data"
import { cased, caseIgnorable } from "./unicode-properties"

export function simpleFold(scalar: string): string {
  const point = scalar.codePointAt(0)!
  return String.fromCodePoint(SIMPLE_FOLD[point]?.[0] ?? point)
}

const foldEquivalenceCache = new Map<number, readonly number[]>()
let foldAdjacency: ReadonlyMap<number, readonly number[]> | undefined

/** Equivalence class induced by the pinned default simple-case-fold table. */
export function simpleFoldEquivalents(point: number): readonly number[] {
  const cached = foldEquivalenceCache.get(point)
  if (cached !== undefined) return cached
  if (foldAdjacency === undefined) {
    const mutable = new Map<number, Set<number>>()
    const connect = (left: number, right: number): void => {
      const neighbors = mutable.get(left) ?? new Set<number>()
      neighbors.add(right)
      mutable.set(left, neighbors)
    }
    for (const [source, mapping] of Object.entries(SIMPLE_FOLD)) {
      const from = Number(source)
      const to = mapping[0]!
      connect(from, to)
      connect(to, from)
    }
    foldAdjacency = new Map(
      [...mutable].map(([value, neighbors]) => [
        value,
        Object.freeze([...neighbors]),
      ])
    )
  }
  const seen = new Set<number>([point])
  const pending = [point]
  while (pending.length > 0) {
    for (const neighbor of foldAdjacency.get(pending.pop()!) ?? []) {
      if (!seen.has(neighbor)) {
        seen.add(neighbor)
        pending.push(neighbor)
      }
    }
  }
  const result = Object.freeze([...seen])
  for (const member of result) foldEquivalenceCache.set(member, result)
  return result
}

const ASCII_CHUNK_SIZE = 1024
const asciiBuffer: number[] = []

function asciiConvert(text: string, toUpper: boolean): string | undefined {
  const length = text.length
  let changed = false
  for (let index = 0; index < length; index++) {
    const unit = text.charCodeAt(index)
    if (unit >= 0x80) return undefined
    if (toUpper ? unit >= 0x61 && unit <= 0x7a : unit >= 0x41 && unit <= 0x5a) {
      changed = true
    }
  }
  if (!changed) return text
  if (length <= ASCII_CHUNK_SIZE) {
    asciiBuffer.length = length
    for (let index = 0; index < length; index++) {
      const unit = text.charCodeAt(index)
      asciiBuffer[index] = toUpper
        ? unit >= 0x61 && unit <= 0x7a
          ? unit - 32
          : unit
        : unit >= 0x41 && unit <= 0x5a
          ? unit + 32
          : unit
    }
    return String.fromCharCode(...asciiBuffer)
  }
  const chunks: string[] = []
  for (let offset = 0; offset < length; offset += ASCII_CHUNK_SIZE) {
    const chunkLength = Math.min(ASCII_CHUNK_SIZE, length - offset)
    asciiBuffer.length = chunkLength
    for (let index = 0; index < chunkLength; index++) {
      const unit = text.charCodeAt(offset + index)
      asciiBuffer[index] = toUpper
        ? unit >= 0x61 && unit <= 0x7a
          ? unit - 32
          : unit
        : unit >= 0x41 && unit <= 0x5a
          ? unit + 32
          : unit
    }
    chunks.push(String.fromCharCode(...asciiBuffer))
  }
  return chunks.join("")
}

function mappedText(
  text: string,
  mapping: Readonly<Record<number, readonly number[]>>,
  toUpper: boolean
): string {
  const ascii = asciiConvert(text, toUpper)
  if (ascii !== undefined) return ascii
  const length = text.length
  const output: number[] = []
  let changed = false
  for (let index = 0; index < length; index++) {
    const unit = text.charCodeAt(index)
    if (unit <= 0x7f) {
      if (
        toUpper ? unit >= 0x61 && unit <= 0x7a : unit >= 0x41 && unit <= 0x5a
      ) {
        output.push(toUpper ? unit - 32 : unit + 32)
        changed = true
      } else {
        output.push(unit)
      }
      continue
    }
    let point = unit
    if (unit >= 0xd800 && unit <= 0xdbff && index + 1 < length) {
      const next = text.charCodeAt(index + 1)
      if (next >= 0xdc00 && next <= 0xdfff) {
        point = ((unit - 0xd800) << 10) + (next - 0xdc00) + 0x10000
        index++
      }
    }
    const mapped = mapping[point]
    if (mapped === undefined) {
      output.push(point)
    } else {
      changed = true
      for (let offset = 0; offset < mapped.length; offset++) {
        output.push(mapped[offset]!)
      }
    }
  }
  return changed ? stringFromPoints(output) : text
}

export const fullFold = (text: string): string =>
  mappedText(text, FULL_FOLD, false)
export const upperCase = (text: string): string => mappedText(text, UPPER, true)

export function lowerCase(text: string): string {
  const ascii = asciiConvert(text, false)
  if (ascii !== undefined) return ascii
  if (!text.includes("\u03a3")) return mappedText(text, LOWER, false)
  const points: number[] = []
  const length = text.length
  for (let index = 0; index < length; index++) {
    const unit = text.charCodeAt(index)
    if (unit >= 0xd800 && unit <= 0xdbff && index + 1 < length) {
      const next = text.charCodeAt(index + 1)
      if (next >= 0xdc00 && next <= 0xdfff) {
        points.push(((unit - 0xd800) << 10) + (next - 0xdc00) + 0x10000)
        index++
        continue
      }
    }
    points.push(unit)
  }
  // Default casing has one locale-independent context rule: Final_Sigma.
  // Precompute the suffix context to avoid repeatedly scanning ignorable runs.
  const followedByCased = new Uint8Array(points.length)
  let following = false
  for (let index = points.length - 1; index >= 0; index--) {
    followedByCased[index] = following ? 1 : 0
    if (!caseIgnorable(points[index]!)) following = cased(points[index]!)
  }
  const output: number[] = []
  let precededByCased = false
  for (let index = 0; index < points.length; index++) {
    const point = points[index]!
    const mapping =
      precededByCased && followedByCased[index] === 0
        ? (FINAL_SIGMA[point] ?? LOWER[point])
        : LOWER[point]
    if (mapping === undefined) {
      output.push(point)
    } else {
      for (let offset = 0; offset < mapping.length; offset++) {
        output.push(mapping[offset]!)
      }
    }
    if (!caseIgnorable(point)) precededByCased = cased(point)
  }
  return stringFromPoints(output)
}
