/**
 * The process-local seed as Map and Set indexes use it. A seed that is mixed
 * into a finished 32-bit hash cannot separate two values with the same hash, so
 * the standard `Hash` dictionaries read the seed with the content while an
 * index asks for a hash.
 */
export type IndexSeed = Readonly<{
  /** The seed folded into one 32-bit word, for a finished hash. */
  folded: number
  low: number
  high: number
}>

let active: IndexSeed | undefined

/** The seed of the index that asks for a hash, or `undefined` outside one. */
export const activeIndexSeed = (): IndexSeed | undefined => active

/** Runs a dictionary's hash for an index. A hash may itself use a Map. */
export function hashForIndex<Value>(
  hash: (value: Value) => number,
  value: Value,
  seed: IndexSeed
): number {
  const previous = active
  active = seed
  try {
    return hash(value)
  } finally {
    active = previous
  }
}

/**
 * HalfSipHash-1-3 over 32-bit words, with the seed as its key. `length` tells
 * contents apart that end in the same padded word.
 */
export function seededHash<Value>(
  seed: IndexSeed,
  value: Value,
  count: number,
  wordAt: (value: Value, index: number) => number,
  length: number
): number {
  let v0 = seed.low
  let v1 = seed.high
  let v2 = seed.low ^ 0x6c796765
  let v3 = seed.high ^ 0x74656462
  // One round for each word and the length, then three to finish.
  for (let index = 0; index < count + 4; index += 1) {
    const word =
      index < count ? wordAt(value, index) : index === count ? length : 0
    if (index === count + 1) v2 ^= 0xff
    v3 ^= word
    v0 = (v0 + v1) | 0
    v1 = ((v1 << 5) | (v1 >>> 27)) ^ v0
    v0 = (v0 << 16) | (v0 >>> 16)
    v2 = (v2 + v3) | 0
    v3 = ((v3 << 8) | (v3 >>> 24)) ^ v2
    v0 = (v0 + v3) | 0
    v3 = ((v3 << 7) | (v3 >>> 25)) ^ v0
    v2 = (v2 + v1) | 0
    v1 = ((v1 << 13) | (v1 >>> 19)) ^ v2
    v2 = (v2 << 16) | (v2 >>> 16)
    v0 ^= word
  }
  return v1 ^ v3
}

const intWord = (value: number, index: number): number =>
  index === 0 ? value | 0 : Math.floor(value / 0x1_0000_0000) | 0

/** The seeded hash of a safe integer. */
export const seededInt = (seed: IndexSeed, value: number): number =>
  seededHash(seed, value, 2, intWord, 2)

/** The words of a big integer, sign included, for `seededWords`. */
export function bigIntWords(value: bigint): number[] {
  const words = [value < 0n ? 1 : 0]
  let rest = value < 0n ? -value : value
  do {
    words.push(Number(BigInt.asIntN(32, rest)))
    rest >>= 32n
  } while (rest !== 0n)
  return words
}

const wordOf = (words: readonly number[], index: number): number =>
  words[index] as number

export const seededWords = (
  seed: IndexSeed,
  words: readonly number[]
): number => seededHash(seed, words, words.length, wordOf, words.length)
