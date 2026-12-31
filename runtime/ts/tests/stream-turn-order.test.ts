import { expect, test } from "bun:test"
import {
  type Effect,
  fail,
  flatMap,
  run,
  succeed,
  type Unit,
  unit,
  yieldNow,
} from "../src/effect"
import * as streams from "../src/stream"

type Numbers = streams.Stream<unknown, string, number>

const yielding = yieldNow(unit) as Effect<unknown, string, Unit>

function counting(): Numbers {
  return streams.unfold(
    (next: number) => ({ tag: "Just", value: [next, next + 1] as const }),
    0
  ) as Numbers
}

// Takes `count` values and yields after each one when `yields` is set.
async function order(
  source: Numbers,
  count: number,
  yields: boolean
): Promise<number[]> {
  const seen: number[] = []
  const consume = (value: number): Effect<unknown, string, Unit> => {
    seen.push(value)
    return yields ? yielding : succeed(unit)
  }
  await run(streams.runForEach(consume, streams.take(count, source)), {})
  return seen
}

test("merge passes on a value of an earlier turn before a new left one", async () => {
  const merged = streams.merge(streams.fromArray([100, 200]), counting())
  expect(await order(merged as Numbers, 6, true)).toEqual([
    0, 100, 1, 200, 2, 3,
  ])
})

test("merge keeps left first within one turn", async () => {
  const merged = streams.merge(streams.fromArray([100]), counting())
  expect(await order(merged as Numbers, 4, false)).toEqual([0, 1, 2, 3])
})

test("the steps a left side takes in one turn do not change the order", async () => {
  let slow: Effect<unknown, string, number> = succeed(1)
  for (let step = 0; step < 500; step += 1) {
    const rest = slow
    slow = flatMap(succeed(unit), () => rest)
  }
  const merged = streams.merge(
    streams.fromArray([100]),
    streams.fromEffect(slow)
  )
  expect(await order(merged as Numbers, 2, false)).toEqual([1, 100])
})

test("zip and merge choose by turns, however deep they are nested", async () => {
  type Source = streams.Stream<unknown, string, unknown>
  const failing: Source = streams.fromEffect(fail("failed"))
  const ended: Source = streams.fromArray<unknown, string, unknown>([])
  const one: Source = streams.singleton(1)
  let source: Source = failing
  for (let depth = 0; depth < 6; depth += 1) {
    source =
      depth % 2 === 0 ? streams.zip(source, one) : streams.merge(source, ended)
    for (const nested of [
      streams.zip(source, ended),
      streams.zip(ended, source),
    ]) {
      expect(await run(streams.runCollect(nested), {})).toEqual({
        kind: "failure",
        error: "failed",
      })
    }
  }
})

test("an end wins over the failure of a later turn", async () => {
  const later: Numbers = streams.fromEffect(
    flatMap(yielding, () => fail("late"))
  )
  const ended = streams.fromArray<unknown, string, number>([])
  expect(await run(streams.runCollect(streams.zip(later, ended)), {})).toEqual({
    kind: "success",
    value: [],
  })
})
