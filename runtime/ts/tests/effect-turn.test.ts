import { expect, test } from "bun:test"
import {
  attempt,
  type Effect,
  type EffectContext,
  fail,
  flatMap,
  acquireRelease,
  fork,
  interrupt,
  join,
  parallel,
  race,
  run,
  succeed,
  timeout,
  unit,
  yieldNow,
} from "../src/effect"
import { milliseconds } from "../src/clock"
import * as deferreds from "../src/deferred"
import { serviceEffect, serviceSuccess } from "../src/service"
import { Just, Left, Nothing, Right } from "../src/sum"
import { testEnvironment } from "../src/test"

type Step = Effect<unknown, never, unknown>

const then = <Value>(
  first: Step,
  next: Effect<unknown, string, Value>
): Effect<unknown, string, Value> => flatMap(first, () => next)

const steps = <Value>(
  count: number,
  end: Effect<unknown, string, Value>
): Effect<unknown, string, Value> => {
  let effect = end
  for (let step = 0; step < count; step += 1)
    effect = then(succeed(unit), effect)
  return effect
}

// A host operation that completes without waiting.
const hostStep = serviceEffect(() => serviceSuccess(unit)) as Step
const yielding = yieldNow() as Step

const duration = (value: number) => {
  const result = milliseconds(value)
  if (result.tag === "Left") throw new Error("invalid duration")
  return result.value
}

const clock = {
  sleep: (_duration: unknown, _context: EffectContext) =>
    new Promise<undefined>((resolve) =>
      setTimeout(() => resolve(undefined), 0)
    ),
}

const valueOf = async <Value>(
  effect: Effect<never, string, Value>
): Promise<unknown> => {
  const result = await run(attempt(effect as Effect<unknown, string, Value>), {
    clock,
  })
  return result.kind === "success" ? result.value : result
}

for (const count of [0, 1, 7, 500]) {
  test(`race prefers the left side of one turn, ${count} steps longer`, async () => {
    expect(await valueOf(race(steps(count, succeed(1)), succeed(2)))).toEqual(
      Right(1)
    )
    expect(await valueOf(race(succeed(1), steps(count, succeed(2))))).toEqual(
      Right(1)
    )
    expect(await valueOf(race(steps(count, fail("l")), succeed(2)))).toEqual(
      Left("l")
    )
  })

  test(`parallel fails with the lowest index of one turn, ${count} steps longer`, async () => {
    expect(
      await valueOf(parallel([steps(count, fail("a")), fail("b")]))
    ).toEqual(Left("a"))
    expect(
      await valueOf(parallel([fail("a"), steps(count, fail("b"))]))
    ).toEqual(Left("a"))
  })

  test(`a zero timeout waits for the turn of its source, ${count} steps`, async () => {
    const zero = duration(0)
    expect(await valueOf(timeout(zero, steps(count, succeed(1))))).toEqual(
      Right(Just(1))
    )
    expect(await valueOf(timeout(zero, steps(count, fail("e"))))).toEqual(
      Left("e")
    )
  })
}

test("a side that passed a checkpoint is in a later turn", async () => {
  for (const checkpoint of [hostStep, yielding]) {
    expect(
      await valueOf(race(then(checkpoint, steps(9, succeed(1))), succeed(2)))
    ).toEqual(Right(2))
    expect(
      await valueOf(race(steps(9, succeed(1)), then(checkpoint, succeed(2))))
    ).toEqual(Right(1))
  }
  expect(
    await valueOf(parallel([then(hostStep, steps(9, fail("a"))), fail("b")]))
  ).toEqual(Left("b"))
})

test("a Deferred that is already complete is no checkpoint", async () => {
  const ready = flatMap(deferreds.make<never, number>(), (gate) =>
    then(
      deferreds.succeed(1, gate) as Step,
      steps(9, deferreds.awaitDeferred(gate) as Effect<unknown, string, number>)
    )
  ) as Effect<unknown, string, number>
  expect(await valueOf(race(ready, succeed(2)))).toEqual(Right(1))
})

test("waiting for a Fiber of the same turn is no checkpoint", async () => {
  const nested = race(steps(3, succeed(1)), steps(500, succeed(3)))
  expect(await valueOf(race(nested, succeed(2)))).toEqual(Right(1))
  const timed = timeout(duration(1000), steps(3, succeed(1)))
  expect(
    await valueOf(race(timed as Effect<never, string, unknown>, succeed(2)))
  ).toEqual(Right(Just(1)))
  const joined = flatMap(fork(steps(3, succeed(1))), (fiber) => join(fiber))
  expect(await valueOf(race(joined, succeed(2)))).toEqual(Right(1))
  const late = race(then(hostStep, succeed(1)), then(hostStep, succeed(3)))
  expect(await valueOf(race(late, succeed(2)))).toEqual(Right(2))
})

test("a left side that never waits does not suspend the race", async () => {
  const forever: Effect<unknown, string, number> = flatMap(
    succeed(unit),
    () => forever
  )
  expect(await valueOf(race(forever, succeed(2)))).toEqual(Right(2))
  expect(await valueOf(race(succeed(1), forever))).toEqual(Right(1))
})

test("a left side waiting on the host does not suspend the race", async () => {
  const pending: Effect<unknown, string, number> = () =>
    new Promise<number>(() => undefined)
  expect(await valueOf(race(pending, succeed(2)))).toEqual(Right(2))
})

test("a sleep on the test clock ends the turn", async () => {
  const environment = testEnvironment(1, { stdout: "", stderr: "" })
  const nap: Effect<typeof environment, never, undefined> = (
    { clock },
    context
  ) => clock.sleep(duration(2), context as EffectContext)
  const source = steps(9, succeed(1))
  const result = await run(
    timeout(
      duration(1),
      flatMap(nap, () => source)
    ),
    environment
  )
  expect(result).toEqual({ kind: "success", value: Nothing })
})

test("a long cleanup of an interrupted Fiber does not hold back the winner", async () => {
  const cleanup = 1000
  for (const [side, expected] of [
    ["timeout", Right(Nothing)],
    ["race", Right(2)],
  ] as const) {
    let release = (): void => undefined
    const released = new Promise<undefined>((resolve) => {
      const timer = setTimeout(() => resolve(undefined), cleanup)
      release = () => {
        clearTimeout(timer)
        resolve(undefined)
      }
    })
    const slow = flatMap(
      acquireRelease(succeed(unit), () => () => released),
      () =>
        (() => new Promise<never>(() => undefined)) as Effect<
          unknown,
          never,
          never
        >
    )
    const late = (() =>
      new Promise<number>((resolve) =>
        setTimeout(() => resolve(2), 5)
      )) as Effect<unknown, string, number>
    const effect = flatMap(fork(slow), (fiber) =>
      then(
        yielding,
        (side === "timeout"
          ? timeout(duration(1), interrupt(fiber))
          : race(
              interrupt(fiber) as Effect<unknown, string, unknown>,
              late
            )) as Effect<unknown, string, unknown>
      )
    )
    let settled: unknown
    // The scope that forked the Fiber ends only after its cleanup.
    const observed = flatMap(attempt(effect), (value) => () => {
      settled = value
      release()
      return value
    })
    const started = performance.now()
    await run(observed as Effect<unknown, never, unknown>, { clock })
    expect(settled).toEqual(expected)
    expect(performance.now() - started).toBeLessThan(cleanup / 2)
  }
})
