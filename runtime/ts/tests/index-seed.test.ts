import { describe, expect, test } from "bun:test"
import * as bigInts from "../src/big-int"
import * as bytes from "../src/bytes"
import * as decimals from "../src/decimal"
import { charEq, intEq, stringEq } from "../src/equality"
import {
  boolHash,
  charHash,
  type Hash,
  indexHash,
  indexSeed,
  intHash,
  stringHash,
  tupleHash,
} from "../src/hash"
import { activeIndexSeed } from "../src/index-seed"
import * as maps from "../src/map"

// Pairs with the same public hash: "Hash.hash" cannot tell them apart.
const colliding = (count: number): string[] => {
  const seen = new Map<number, string>()
  const found: string[] = []
  for (let index = 0; found.length < count; index += 1) {
    const text = index.toString(36)
    const hash = stringHash.hash(text)
    const other = seen.get(hash)
    if (other === undefined) seen.set(hash, text)
    else found.push(other, text)
  }
  return found
}

const seeds = [0, 1, -1, 2 ** 40 + 5, 1n << 62n].map(indexSeed)

describe("index seed", () => {
  test("separates strings with the same hash, also inside a tuple", () => {
    const [left, right] = colliding(2) as [string, string]
    expect(stringHash.hash(left)).toBe(stringHash.hash(right))
    const pair = tupleHash<[string, number]>(stringHash, intHash)
    for (const seed of seeds) {
      expect(indexHash(stringHash, left, seed)).not.toBe(
        indexHash(stringHash, right, seed)
      )
      expect(indexHash(pair, [left, 1], seed)).not.toBe(
        indexHash(pair, [right, 1], seed)
      )
    }
  })

  test("depends on the whole seed for each standard Hash", () => {
    const big = bigInts.fromInt(12)
    const check = <Value>(hash: Hash<Value>, value: Value) => {
      const plain = hash.hash(value)
      const tuple = tupleHash<[Value]>(hash)
      const all = seeds.map((seed) => indexHash(tuple, [value], seed))
      expect(new Set(all).size).toBe(seeds.length)
      expect(hash.hash(value)).toBe(plain)
    }
    check(stringHash, "雪😀")
    check(charHash, "雪")
    check(intHash, 7)
    check(boolHash, true)
    check(bigInts.bigIntHash, big)
    check(decimals.decimalHash, decimals.fromInt(12))
    check(bytes.bytesHash, bytes.fromUint8Array(new Uint8Array([1, 2, 3])))
  })

  test("tells contents apart that share their words", () => {
    const seed = seeds[3]!
    const texts = ["", "\0", "\0\0", "\0\0\0", "a", "a\0", "ab", "ab\0"]
    const contents = [[], [0], [0, 0], [0, 0, 0, 0], [0, 0, 0, 0, 0]].map(
      (value) => bytes.fromUint8Array(new Uint8Array(value))
    )
    expect(
      new Set(texts.map((text) => indexHash(stringHash, text, seed))).size
    ).toBe(texts.length)
    expect(
      new Set(contents.map((value) => indexHash(bytes.bytesHash, value, seed)))
        .size
    ).toBe(contents.length)
  })

  test("ends with the index that asked, also after a defect", () => {
    const inner = maps.singleton(stringEq, stringHash, "a", 1)
    const seen: unknown[] = []
    const nested: Hash<string> = {
      hash: (value) => {
        const own = activeIndexSeed()
        maps.get(charEq, charHash, "a", inner)
        seen.push(own, activeIndexSeed())
        if (value === "b") throw new Error("defect")
        return 1
      },
    }
    const map = maps.singleton(stringEq, nested, "a", 1)
    expect(() => maps.insert(stringEq, nested, "b", 2, map)).toThrow("defect")
    expect(seen[0]).toBeDefined()
    expect(seen[1]).toBe(seen[0])
    expect(seen[3]).toBe(seen[2])
    expect(activeIndexSeed()).toBeUndefined()
  })

  test("keeps the entries of a Map with colliding keys", () => {
    const keys = colliding(200)
    let map = maps.empty<string, number>()
    for (const [index, key] of keys.entries()) {
      map = maps.insert(stringEq, stringHash, key, index, map)
    }
    expect(maps.size(map)).toBe(new Set(keys).size)
    const last = keys.length - 1
    expect(maps.get(stringEq, stringHash, keys[last]!, map)).toEqual({
      tag: "Just",
      value: last,
    })
    const ints = maps.singleton(intEq, intHash, 1, "one")
    expect(maps.containsKey(intEq, intHash, 1, ints)).toBe(true)
  })
})
