import type { Unit } from "./effect"
import {
  activeIndexSeed,
  hashForIndex,
  type IndexSeed,
  seededHash,
  seededInt,
} from "./index-seed"
import { assertInt } from "./int"
import type { NonEmptyList } from "./list"

export type Hash<Value> = Readonly<{
  hash: (value: Value) => number
}>

const FNV_OFFSET = 0x811c9dc5
const FNV_PRIME = 0x01000193
const MAX_SEED_HIGH = 0x1fffff
const TWO_TO_32 = 0x1_0000_0000

/** Internal seed, distinct from the safe-integer user-level Hash result. */
export type HashSeed = number | bigint

type HashSeedGlobal = typeof globalThis & {
  __SESERAGI_HASH_SEED__?: HashSeed
  process?: Readonly<{
    env?: Readonly<Record<string, string | undefined>>
  }>
}

let cachedProcessSeed: HashSeed | undefined

const finishHash = (value: number): number => value | 0

const hashScalarSequence = (value: string): number => {
  let state = FNV_OFFSET
  const len = value.length
  for (let index = 0; index < len; index += 1) {
    let code = value.charCodeAt(index)
    if (code >= 0xd800 && code <= 0xdbff && index + 1 < len) {
      const low = value.charCodeAt(index + 1)
      if (low >= 0xdc00 && low <= 0xdfff) {
        code = 0x10000 + ((code - 0xd800) << 10) + (low - 0xdc00)
        index += 1
      }
    }
    state = Math.imul(state ^ code, FNV_PRIME)
  }
  return finishHash(state)
}

// The two UTF-16 code units of a word. A unit past the end counts as zero.
const stringWord = (value: string, index: number): number =>
  value.charCodeAt(index * 2) | (value.charCodeAt(index * 2 + 1) << 16)

const seededString = (seed: IndexSeed, value: string): number =>
  seededHash(seed, value, (value.length + 1) >> 1, stringWord, value.length)

function hashString(value: string): number {
  const seed = activeIndexSeed()
  return seed === undefined
    ? hashScalarSequence(value)
    : seededString(seed, value)
}

const requireScalar = (value: string): string => {
  const scalars = [...value]
  if (scalars.length !== 1) {
    throw new RangeError(
      "Char hash value must contain exactly one Unicode scalar"
    )
  }
  const scalar = scalars[0]
  const codePoint = scalar?.codePointAt(0)
  if (
    scalar === undefined ||
    codePoint === undefined ||
    (codePoint >= 0xd800 && codePoint <= 0xdfff)
  ) {
    throw new RangeError(
      "Char hash value must contain exactly one Unicode scalar"
    )
  }
  return scalar
}

/** Standard `Hash<Int>` dictionary. */
export const intHash: Hash<number> = /* @__PURE__ */ Object.freeze({
  hash: (value: number): number => {
    const seed = activeIndexSeed()
    const checked = assertInt(value)
    return seed === undefined ? checked : seededInt(seed, checked)
  },
})

/** Standard `Hash<Bool>` dictionary. */
export const boolHash: Hash<boolean> = /* @__PURE__ */ Object.freeze({
  hash: (value: boolean): number => {
    const seed = activeIndexSeed()
    const number = value ? 1 : 0
    return seed === undefined ? number : seededInt(seed, number)
  },
})

/** Standard `Hash<Char>` dictionary. */
export const charHash: Hash<string> = /* @__PURE__ */ Object.freeze({
  hash: (value: string): number => hashString(requireScalar(value)),
})

/** Standard `Hash<String>` dictionary. */
export const stringHash: Hash<string> = /* @__PURE__ */ Object.freeze({
  hash: hashString,
})

/** Standard `Hash<Unit>` dictionary. */
export const unitHash: Hash<Unit> = /* @__PURE__ */ Object.freeze({
  hash: (_value: Unit): number => 0,
})

/** Ordered structural hash for the standard `Hash<NonEmptyList<A>>` instance. */
export const nonEmptyListHash = <Value>(
  element: Hash<Value>
): Hash<NonEmptyList<Value>> =>
  Object.freeze({
    hash: (values: NonEmptyList<Value>): number => {
      let state = mixInt(FNV_OFFSET, element.hash(values.head))
      let cursor = values.tail
      while (cursor.tag === "Cons") {
        state = mixInt(state, element.hash(cursor.head))
        cursor = cursor.tail
      }
      return finishHash(state)
    },
  })

/**
 * Mixes both 32-bit halves of a hash into the state, one after the other. One
 * folded half would make different Ints collide whatever the seed is.
 */
const mixInt = (state: number, value: number): number => {
  const checked = assertInt(value)
  const high =
    (checked | 0) === checked ? checked >> 31 : Math.floor(checked / TWO_TO_32)
  return Math.imul(Math.imul(state ^ checked, FNV_PRIME) ^ high, FNV_PRIME)
}

const foldInt = (value: number): number => {
  const checked = assertInt(value)
  if ((checked | 0) === checked) {
    return checked < 0 ? ~checked >>> 0 : checked >>> 0
  }
  const high = Math.floor(checked / TWO_TO_32)
  const low = checked - high * TWO_TO_32
  return ((low >>> 0) ^ (high | 0)) >>> 0
}

/** Validates and folds a hash seed into its 32-bit FNV mix input once. */
export function foldHashSeed(seed: HashSeed): number {
  if (typeof seed === "number") return foldInt(seed)
  const seedBits = BigInt.asUintN(64, validateSeed(seed) as bigint)
  return Number(BigInt.asUintN(32, seedBits ^ (seedBits >> 32n)))
}

/** Splits a hash seed once for all the hashes of an index. */
export function indexSeed(seed: HashSeed): IndexSeed {
  const bits = BigInt(seed)
  return Object.freeze({
    folded: foldHashSeed(seed),
    low: Number(BigInt.asIntN(32, bits)),
    high: Number(BigInt.asIntN(32, bits >> 32n)),
  })
}

/**
 * The place of a key in a Map or Set index. It is backend-internal, and only
 * calls the dictionary once.
 */
export function indexHash<Value>(
  dictionary: Hash<Value>,
  value: Value,
  seed: IndexSeed
): number {
  const own: unknown = dictionary
  let hash: number
  if (own === stringHash) hash = seededString(seed, value as string)
  // A key that is an Int is mixed with the seed whole.
  else if (own === intHash) hash = dictionary.hash(value)
  else hash = hashForIndex(dictionary.hash, value, seed)
  return mixFoldedHash(hash, seed.folded)
}

/** Mixes a pure user-level hash with an already validated and folded seed. */
export function mixFoldedHash(hash: number, foldedSeed: number): number {
  let state = Math.imul(FNV_OFFSET ^ foldedSeed, FNV_PRIME)
  state = mixInt(state, hash)
  state ^= state >>> 16
  return state >>> 0
}

/**
 * Mixes a pure user-level hash with a process-local seed for a hash index.
 * The result is backend-internal and must never be serialized or observed as
 * the value returned by `Hash.hash`.
 */
export function mixHash(hash: number, seed: HashSeed): number {
  return mixFoldedHash(hash, foldHashSeed(seed))
}

function validateSeed(seed: HashSeed): HashSeed {
  if (typeof seed === "number") return assertInt(seed)
  if (seed < -(1n << 63n) || seed >= 1n << 63n) {
    throw new RangeError("hash seed must be a signed 64-bit integer")
  }
  return seed
}

const fixedSeed = (): HashSeed | undefined => {
  const host = globalThis as HashSeedGlobal
  if (host.__SESERAGI_HASH_SEED__ !== undefined) {
    return validateSeed(host.__SESERAGI_HASH_SEED__)
  }
  const configured = host.process?.env?.SESERAGI_HASH_SEED
  if (configured === undefined) return undefined
  if (!/^[+-]?\d+$/.test(configured)) {
    throw new RangeError("SESERAGI_HASH_SEED must be a signed 64-bit integer")
  }
  const seed = validateSeed(BigInt(configured)) as bigint
  return seed >= BigInt(Number.MIN_SAFE_INTEGER) &&
    seed <= BigInt(Number.MAX_SAFE_INTEGER)
    ? Number(seed)
    : seed
}

const entropySeed = (): number => {
  const crypto = globalThis.crypto
  if (crypto === undefined || typeof crypto.getRandomValues !== "function") {
    throw new Error(
      "secure entropy is unavailable for the process-local hash seed"
    )
  }
  const words = new Uint32Array(2)
  crypto.getRandomValues(words)
  return (
    ((words[1] as number) & MAX_SEED_HIGH) * TWO_TO_32 + (words[0] as number)
  )
}

/** Resolves and caches the one process-local seed used by Map and Set indexes. */
export function processHashSeed(): HashSeed {
  if (cachedProcessSeed === undefined) {
    cachedProcessSeed = fixedSeed() ?? entropySeed()
  }
  return cachedProcessSeed
}

/** Canonical lookup adapter reserved for the persistent Map / Set runtime. */
export const hashIndex =
  <Value>(dictionary: Hash<Value>, seed = processHashSeed()) =>
  (value: Value): number =>
    mixHash(dictionary.hash(value), seed)

/** Test-only cache reset; production code must keep one seed per process. */
export function resetProcessHashSeedForTest(): void {
  cachedProcessSeed = undefined
}

/** Ordered structural hash, using each tuple position's selected dictionary. */
export const tupleHash = <Value extends readonly unknown[]>(
  ...elements: { readonly [Index in keyof Value]: Hash<Value[Index]> }
): Hash<Value> =>
  Object.freeze({
    hash: (value: Value): number => {
      let state = FNV_OFFSET
      for (let index = 0; index < elements.length; index += 1) {
        state = mixInt(state, elements[index]!.hash(value[index]))
      }
      return finishHash(state)
    },
  })
