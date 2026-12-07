import { describe, expect, test } from "bun:test"
import * as Arr from "../src/array"
import * as Coll from "../src/collection"
import { createEffectExecution } from "../src/effect"
import * as List from "../src/list"
import * as Range from "../src/range"
import { Just, Nothing } from "../src/sum"

describe("Prelude collection direct-walk fast paths", () => {
  test("any, all, and reduceUntil short-circuit across Array, List, and Range including MAX_SAFE_INTEGER", () => {
    const arr = [1, 2, 3, 4]
    const list = List.fromArray(arr)
    const range = Range.inclusive(1, 4)

    for (const [dict, src] of [
      [Arr.arrayIterable, arr],
      [List.listIterable, list],
      [Range.rangeIterable, range],
    ] as const) {
      const seenAny: number[] = []
      expect(
        Coll.any(
          dict,
          (v: number) => {
            seenAny.push(v)
            return v === 2
          },
          src
        )
      ).toBe(true)
      expect(seenAny).toEqual([1, 2])

      const seenAll: number[] = []
      expect(
        Coll.all(
          dict,
          (v: number) => {
            seenAll.push(v)
            return v < 3
          },
          src
        )
      ).toBe(false)
      expect(seenAll).toEqual([1, 2, 3])

      const seenUntil: number[] = []
      const sum = Coll.reduceUntil(
        dict,
        0,
        (acc: number) => (v: number) => {
          seenUntil.push(v)
          return v === 3 ? Coll.Done(acc + v) : Coll.Next(acc + v)
        },
        src
      )
      expect(sum).toBe(6)
      expect(seenUntil).toEqual([1, 2, 3])
    }

    // Inclusive Range ending at MAX_SAFE_INTEGER must terminate cleanly without overflow.
    const maxRange = Range.inclusive(
      Number.MAX_SAFE_INTEGER - 1,
      Number.MAX_SAFE_INTEGER
    )
    const visited: number[] = []
    expect(
      Coll.all(
        Range.rangeIterable,
        (v: number) => {
          visited.push(v)
          return v >= Number.MAX_SAFE_INTEGER - 1
        },
        maxRange
      )
    ).toBe(true)
    expect(visited).toEqual([
      Number.MAX_SAFE_INTEGER - 1,
      Number.MAX_SAFE_INTEGER,
    ])
  })

  test("join fast paths handle empty/non-empty Array and List and respect custom Reducible overrides", () => {
    expect(Coll.join(Arr.arrayReducible, "-", [])).toBe("")
    expect(Coll.join(Arr.arrayReducible, "-", ["a", "b", "c"])).toBe("a-b-c")
    expect(Coll.join(List.listReducible, "-", List.Empty)).toBe("")
    expect(
      Coll.join(List.listReducible, "-", List.fromArray(["a", "b", "c"]))
    ).toBe("a-b-c")

    const reduce =
      <Acc>(initial: Acc) =>
      (step: (acc: Acc) => (value: string) => Acc) =>
      (): Acc =>
        step(initial)("override")
    expect(Coll.join({ ...Arr.arrayIterable, reduce }, "-", ["a"])).toBe(
      "override"
    )
    expect(Coll.join({ ...Arr.arrayReducible, reduce }, "-", ["a"])).toBe(
      "override"
    )
    expect(
      Coll.join({ ...List.listReducible, reduce }, "-", List.fromArray(["a"]))
    ).toBe("override")
  })

  test("a replacement iterate method takes precedence over a copied marker", async () => {
    const iterate = () => ({ next: () => Nothing })
    const accepts = () => true
    const rejects = () => false
    const visit = () => () => {
      throw new Error("the replacement iterator is empty")
    }
    for (const [builtIn, values] of [
      [Arr.arrayIterable, [1]],
      [List.listIterable, List.fromArray([1])],
      [Range.rangeIterable, Range.inclusive(1, 1)],
    ] as const) {
      const dictionary = { ...builtIn, iterate }
      expect(Coll.any(dictionary, accepts, values)).toBe(false)
      expect(Coll.all(dictionary, rejects, values)).toBe(true)
      expect(
        Coll.reduceUntil(dictionary, 0, () => () => Coll.Done(1), values)
      ).toBe(0)
      await Coll.forEach(dictionary, visit, values)(undefined)
    }
  })

  test("Array join preserves the reducer's iteration order for a custom iterator", () => {
    const values = Object.assign(["a", "b"], {
      *[Symbol.iterator]() {
        yield "override"
      },
    })
    expect(Coll.join(Arr.arrayReducible, "-", values)).toBe("override")
  })

  test("forEach visits elements in order across Array, List, Range, and custom Iterable", async () => {
    const ctx = createEffectExecution().context
    const log: number[] = []
    const record = (n: number) => () => {
      log.push(n)
      return undefined
    }

    await Coll.forEach(Arr.arrayIterable, record, [1, 2])(undefined, ctx)
    await Coll.forEach(
      List.listIterable,
      record,
      List.fromArray([3, 4])
    )(undefined, ctx)
    await Coll.forEach(
      Range.rangeIterable,
      record,
      Range.exclusive(5, 7)
    )(undefined, ctx)

    const customIterable = Object.freeze({
      iterate: (n: number) => ({
        next: () =>
          n > 0 ? Just([n, { next: () => Nothing }] as const) : Nothing,
      }),
    })
    await Coll.forEach(customIterable, record, 9)(undefined, ctx)

    expect(log).toEqual([1, 2, 3, 4, 5, 6, 9])
  })
})
