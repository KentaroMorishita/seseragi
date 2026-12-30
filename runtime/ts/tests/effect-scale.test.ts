import { expect, test } from "bun:test"
import * as deferreds from "../src/deferred"
import {
  type Effect,
  ensuring,
  flatMap,
  fork,
  interrupt,
  join,
  run,
  succeed,
  traverseParallel,
  unboundedParallelism,
  unit,
  yieldNow,
} from "../src/effect"
import * as semaphores from "../src/semaphore"

type Step = Effect<unknown, never, unknown>

const arrayReducible = {
  reduce:
    <State>(initial: State) =>
    (step: (state: State) => (value: number) => State) =>
    (values: ReadonlyArray<number>) =>
      values.reduce((state, value) => step(state)(value), initial),
}

function sequence(steps: ReadonlyArray<Step>): Step {
  return async (environment, context) => {
    for (const step of steps) await step(environment, context)
    return unit
  }
}

const numbers = (count: number): number[] =>
  Array.from({ length: count }, (_, index) => index)

// The cost of the first two grew with the square of the count, the second only
// on Node. The others waited at least a millisecond of a timer for every turn.
test("runs many parallel branches in linear time and keeps input order", async () => {
  const values = numbers(20_000)
  const doubled = traverseParallel(
    unboundedParallelism(unit),
    (value: number) => flatMap(yieldNow(), () => succeed(value * 2)),
    values,
    arrayReducible as never
  )
  expect(
    await run(doubled as Effect<unknown, never, unknown>, {})
  ).toMatchObject({
    value: values.map((value) => value * 2),
  })
})

test("releases deeply nested finalizers in linear time, innermost first", async () => {
  const count = 20_000
  const released: number[] = []
  let effect: Step = succeed(unit)
  for (const index of numbers(count)) {
    effect = ensuring(async () => {
      released.push(index)
      return unit
    }, effect)
  }
  await run(effect, {})
  expect(released).toEqual(numbers(count))
})

test("passes a permit among many Fibers in order without waiting for timers", async () => {
  const count = 5_000
  const order: number[] = []
  const program: Step = async (environment, context) => {
    const made = await semaphores.make(1)(environment, context)
    const fibers = []
    for (const index of numbers(count)) {
      const turn = flatMap(yieldNow(), () => {
        order.push(index)
        return succeed(unit)
      })
      fibers.push(
        await fork(semaphores.withPermit(made, turn))(environment, context)
      )
    }
    for (const fiber of fibers) await join(fiber)(environment, context)
    return unit
  }
  const started = performance.now()
  await run(program, {})
  expect(order).toEqual(numbers(count))
  expect(performance.now() - started).toBeLessThan(count)
})

test("interrupts waiting Fibers one by one without waiting for timers", async () => {
  const count = 2_000
  let released = 0
  const program: Step = async (environment, context) => {
    const gate = await deferreds.make<never, number>()(environment, context)
    const fibers = []
    for (const _ of numbers(count)) {
      const waiting = ensuring(async () => {
        released += 1
        return unit
      }, deferreds.awaitDeferred(gate))
      fibers.push(await fork(waiting)(environment, context))
    }
    await yieldNow()(environment, context)
    await sequence(fibers.map((fiber) => interrupt(fiber)))(
      environment,
      context
    )
    return unit
  }
  const started = performance.now()
  await run(program, {})
  expect(released).toBe(count)
  expect(performance.now() - started).toBeLessThan(count)
})
