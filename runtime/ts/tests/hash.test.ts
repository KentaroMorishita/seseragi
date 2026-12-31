import { afterEach, describe, expect, test } from "bun:test"
import {
  boolHash,
  charHash,
  hashIndex,
  intHash,
  mixHash,
  processHashSeed,
  resetProcessHashSeedForTest,
  stringHash,
  tupleHash,
  unitHash,
} from "../src/hash"

type HashSeedGlobal = typeof globalThis & {
  __SESERAGI_HASH_SEED__?: number | bigint
}

const host = globalThis as HashSeedGlobal

afterEach(() => {
  delete host.__SESERAGI_HASH_SEED__
  resetProcessHashSeedForTest()
})

describe("standard Hash dictionaries", () => {
  test("hash primitive values through pure user-visible dictionaries", () => {
    expect(intHash.hash(42)).toBe(42)
    expect(intHash.hash(-0)).toBe(0)
    expect(boolHash.hash(false)).toBe(0)
    expect(boolHash.hash(true)).toBe(1)
    expect(charHash.hash("瀬")).toBe(stringHash.hash("瀬"))
    expect(() => charHash.hash("ab")).toThrow("exactly one Unicode scalar")
    expect(stringHash.hash("せせらぎ")).toBe(stringHash.hash("せせらぎ"))
    expect(unitHash.hash(undefined)).toBe(0)
  })

  test("keeps Eq-equal primitive values hash-equal", () => {
    for (const [left, right] of [
      [42, 42],
      [0, -0],
    ] as const) {
      expect(intHash.hash(left)).toBe(intHash.hash(right))
    }
    expect(stringHash.hash("A")).toBe(stringHash.hash("A"))
    expect(boolHash.hash(false)).toBe(boolHash.hash(false))
    expect(charHash.hash("瀬")).toBe(charHash.hash("瀬"))
    expect(unitHash.hash(undefined)).toBe(unitHash.hash(undefined))
  })
})

describe("process-local hash indexing", () => {
  test("mixes the same pure hash differently without changing iteration", () => {
    const values = ["first", "second", "third"] as const
    const firstIndex = hashIndex(stringHash, 11)
    const secondIndex = hashIndex(stringHash, 29)

    expect(values.map(firstIndex)).not.toEqual(values.map(secondIndex))
    expect([...values]).toEqual(["first", "second", "third"])
    expect(stringHash.hash("first")).toBe(stringHash.hash("first"))
  })

  test("caches one fixed process seed and validates its Int boundary", () => {
    host.__SESERAGI_HASH_SEED__ = -7
    expect(processHashSeed()).toBe(-7)
    host.__SESERAGI_HASH_SEED__ = 99
    expect(processHashSeed()).toBe(-7)

    resetProcessHashSeedForTest()
    host.__SESERAGI_HASH_SEED__ = Number.MAX_SAFE_INTEGER + 1
    expect(() => processHashSeed()).toThrow("Seseragi Int overflow")
  })

  test("keeps Ints apart that differ in either half, whatever the seed", () => {
    // The first two shapes were one bucket before both halves were mixed.
    const shapes = [
      (index: number) => index * 4_294_967_296 + index,
      (index: number) => index * 4_294_967_296,
      (index: number) => index,
      (index: number) => -index,
    ]
    const pair = tupleHash(intHash, intHash)
    for (const shape of shapes) {
      const keys = Array.from({ length: 10_000 }, (_, index) => shape(index))
      for (const seed of [0, 1, -77, 123_456_789]) {
        const mixed = new Set(keys.map((key) => mixHash(key, seed)))
        expect(mixed.size).toBeGreaterThan(9_990)
      }
      const inTuples = new Set(keys.map((key) => pair.hash([key, 1])))
      expect(inTuples.size).toBeGreaterThan(9_990)
    }
    // The native runtime checks the same numbers.
    expect(mixHash(4_294_967_297, 0)).toBe(632_183_631)
    expect(mixHash(-4_294_967_296, 0)).toBe(3_025_122_041)
  })

  test("mixes deterministically for an explicit seed", () => {
    expect(mixHash(123, 456)).toBe(mixHash(123, 456))
    expect(mixHash(123, 456)).not.toBe(mixHash(123, 457))
  })

  test("accepts exact signed 64-bit manifest seeds without changing user Int hashes", () => {
    const saved = process.env.SESERAGI_HASH_SEED
    try {
      for (const seed of [-(1n << 63n), (1n << 63n) - 1n]) {
        process.env.SESERAGI_HASH_SEED = String(seed)
        resetProcessHashSeedForTest()
        expect(processHashSeed()).toBe(seed)
        expect(mixHash(7, processHashSeed())).toBe(mixHash(7, seed))
      }
      process.env.SESERAGI_HASH_SEED = "9223372036854775808"
      resetProcessHashSeedForTest()
      expect(() => processHashSeed()).toThrow("signed 64-bit integer")
      host.__SESERAGI_HASH_SEED__ = -(1n << 63n) - 1n
      expect(() => processHashSeed()).toThrow("signed 64-bit integer")
      expect(() => intHash.hash(Number.MAX_SAFE_INTEGER + 1)).toThrow(
        "Seseragi Int overflow"
      )
    } finally {
      if (saved === undefined) delete process.env.SESERAGI_HASH_SEED
      else process.env.SESERAGI_HASH_SEED = saved
    }
  })
})
