import { expect, test } from "bun:test"
import { milliseconds, now, sleep } from "../src/clock"
import { type Duration, instantNanoseconds } from "../src/clock-value"
import {
  type Effect,
  flatMap,
  parallel,
  race,
  run,
  succeed,
  timeout,
  unit,
  yieldNow,
} from "../src/effect"
import { invokeForeignTask } from "../src/foreign"
import { serviceEffect, serviceSuccess } from "../src/service"
import {
  debounce,
  fromArray,
  map,
  runCollect,
  type Stream,
  throttleFirst,
} from "../src/stream"
import { type TestEnvironment, testEnvironment } from "../src/test"

type Program<Value> = Effect<TestEnvironment, never, Value>

function ms(value: number): Duration {
  const duration = milliseconds(value)
  if (duration.tag !== "Right") throw new Error("duration")
  return duration.value
}

async function result<Value>(effect: Program<Value>): Promise<Value> {
  const ended = await run(
    effect,
    testEnvironment(1, { stdout: "", stderr: "" })
  )
  if (ended.kind !== "success") throw new Error("failed")
  return ended.value
}

const nap = (value: number): Program<undefined> =>
  sleep(ms(value)) as Program<undefined>
const then = <Value>(
  first: Program<unknown>,
  next: Program<Value>
): Program<Value> => flatMap(first, () => next) as Program<Value>
const repeat = (count: number, step: Program<unknown>): Program<unknown> =>
  count === 0 ? succeed(unit) : then(step, repeat(count - 1, step))
const elapsed = flatMap(now(), (instant) =>
  succeed(Number(instantNanoseconds(instant) / 1_000_000n))
) as Program<number>
const after = <Value>(delay: number, value: Value): Program<Value> =>
  then(nap(delay), succeed(value) as Program<Value>)
/** Work of the host that takes real time. */
const host = (delay: number): Program<unknown> =>
  serviceEffect(
    () =>
      new Promise((resolve) =>
        setTimeout(() => resolve(serviceSuccess(unit)), delay)
      )
  ) as Program<unknown>

test("sleeps that run together take the time of the longest", async () => {
  const both = parallel([nap(1000), nap(2000), nap(1000)])
  expect(await result(then(both, elapsed))).toBe(2000)
  expect(await result(then(then(nap(5), nap(7)), elapsed))).toBe(12)
})

test("the earliest deadline ends first", async () => {
  expect(await result(race(after(20, "late"), after(10, "early")))).toBe(
    "early"
  )
  expect(await result(timeout(ms(10), after(20, 1)))).toEqual({
    tag: "Nothing",
  })
})

test("work after a sleep does not change who wins at one deadline", async () => {
  for (const work of [succeed(unit), yieldNow()] as Program<unknown>[]) {
    for (const count of [0, 1, 30]) {
      const slow = then(nap(10), then(repeat(count, work), succeed("left")))
      expect(await result(race(slow, after(10, "right")))).toBe("left")
    }
  }
})

test("the clock stands still while a Fiber yields", async () => {
  const busy = then(repeat(20, yieldNow() as Program<unknown>), elapsed)
  expect(await result(race(busy, after(1, -1)))).toBe(0)
})

test("the clock stands still while a Fiber waits for the host", async () => {
  const answered = then(host(20), elapsed)
  expect(await result(timeout(ms(1), answered))).toEqual({
    tag: "Just",
    value: 0,
  })
})

test("a cancelled sleep does not move the clock", async () => {
  const winner = race(after(50, "slow"), after(10, "fast"))
  expect(await result(then(winner, elapsed))).toBe(10)
})

test("values that need no wait arrive before a timer", async () => {
  const layered = (count: number): Stream<unknown, never, number> => {
    let source = fromArray([1, 2, 3]) as Stream<unknown, never, number>
    for (let layer = 0; layer < count; layer += 1) {
      source = map((value: number) => value, source)
    }
    return source
  }
  for (const layers of [0, 20, 200]) {
    expect(await result(runCollect(debounce(ms(10), layered(layers))))).toEqual(
      [3]
    )
    expect(
      await result(runCollect(throttleFirst(ms(10), layered(layers))))
    ).toEqual([1])
  }
})

test("a cancelled foreign call that never ends does not hold the clock", async () => {
  const stuck = invokeForeignTask(
    { load: async () => ({ wait: () => new Promise(() => {}) }) },
    "wait",
    "function",
    [],
    [],
    "unit"
  ) as Program<unknown>
  const raced = race(stuck, repeat(50, yieldNow() as Program<unknown>))
  expect(await result(then(then(raced, nap(5)), elapsed))).toBe(5)
})
