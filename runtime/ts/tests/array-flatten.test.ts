import { expect, test } from "bun:test"
import * as arrays from "../src/array"
import * as iterators from "../src/iterator"
import * as lists from "../src/list"
import * as ranges from "../src/range"

// One inner array alone exceeds the host's function argument limit.
const large = Array.from({ length: 1_000_000 }, (_, i) => i)
const chunks = [[-1], [], large, [large.length]]

function checkResult(result: readonly number[]) {
  expect(result.length).toBe(large.length + 2)
  expect(result.every((value, i) => value === i - 1)).toBe(true)
}

test("concat accepts a large inner array", () => {
  checkResult(arrays.concat(chunks))
})

for (const name of ["flatMap", "arrayMonad.flatMap"]) {
  test(`${name} flattens large chunks once in source order`, () => {
    const calls: number[] = []
    const expand = (i: number) => {
      calls.push(i)
      return chunks[i]!
    }
    const input = Object.freeze([0, 1, 2, 3])
    checkResult(
      name === "flatMap"
        ? arrays.flatMap(expand, input)
        : arrays.arrayMonad.flatMap(expand)(input)
    )
    expect(calls).toEqual([0, 1, 2, 3])
  })
}

type Collect = (
  keep: (i: number) => boolean,
  expand: (i: number) => readonly number[]
) => readonly number[]

const source = [-1, 0, 1, 2, 3]
const collectors: Record<string, Collect> = {
  Array: (keep, expand) => arrays.collectFlatMap(source, keep, expand),
  List: (keep, expand) =>
    lists.collectFlatMap(lists.fromArray(source), keep, expand),
  Range: (keep, expand) =>
    ranges.collectFlatMap(ranges.exclusive(-1, 4), keep, expand),
  Iterator: (keep, expand) =>
    iterators.collectFlatMap(
      arrays.arrayIterable.iterate(source),
      keep,
      expand
    ),
}

for (const [name, collect] of Object.entries(collectors)) {
  test(`nested comprehension over ${name} preserves guards and large results`, () => {
    const guards: number[] = []
    const calls: number[] = []
    const result = collect(
      (i) => {
        guards.push(i)
        return i >= 0
      },
      (i) => {
        calls.push(i)
        return chunks[i]!
      }
    )
    checkResult(result)
    expect(guards).toEqual(source)
    expect(calls).toEqual([0, 1, 2, 3])
  })
}
