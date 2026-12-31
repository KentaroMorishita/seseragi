import { expect, test } from "bun:test"
import { type Effect, run, succeed, unit } from "../src/effect"
import {
  combine,
  distinct,
  make,
  map,
  planSet,
  read,
  type Signal,
  set,
  subscribe,
  switchMap,
  transaction,
  unsubscribe,
} from "../src/signal"

async function result<Value>(
  effect: Effect<unknown, never, Value>
): Promise<Value> {
  const ended = await run(effect)
  if (ended.kind !== "success") throw new Error("failed")
  return ended.value
}

const observe = async <Value>(source: Signal<Value>) => {
  const seen: Value[] = []
  const subscription = await result(
    subscribe((value: Value) => {
      seen.push(value)
      return succeed(unit)
    }, source)
  )
  return { seen, stop: () => result(unsubscribe(subscription)) }
}

test("signals that branch and join again are evaluated once in an update", async () => {
  const source = await result(make(1))
  let evaluations = 0
  let joined: Signal<number> = source
  for (let level = 0; level < 100; level += 1) {
    joined = combine(
      (left: number) => (right: number) => {
        evaluations += 1
        return (left + right) % 1000
      },
      joined,
      joined
    )
  }
  const { seen, stop } = await observe(joined)
  expect(evaluations).toBe(100)
  await result(set(2, source))
  expect(evaluations).toBe(200)
  await result(set(3, source))
  await stop()
  expect(seen).toEqual([376, 752, 128])
})

test("a change beside signals that join many times is not missed", async () => {
  const source = await result(make(1))
  const beside = await result(make(0))
  let joined: Signal<number> = source
  for (let level = 0; level < 100; level += 1) {
    joined = combine(() => (right: number) => right, joined, joined)
  }
  const both = combine(
    (left: number) => (right: number) => [left, right],
    joined,
    beside
  )
  const { seen, stop } = await observe(both)
  await result(set(2, source))
  await result(set(1, beside))
  await stop()
  expect(seen).toEqual([
    [1, 0],
    [2, 0],
    [2, 1],
  ])
})

test("signals can be derived from one another to any depth", async () => {
  const equals = (left: number) => (right: number) => left === right
  const steps: ReadonlyArray<(source: Signal<number>) => Signal<number>> = [
    (source) => map((value) => value + 1, source),
    (source) => combine((left) => (right) => left + right, source, one),
    (source) => distinct(equals, source),
    (source) => switchMap(() => source, one),
  ]
  const one = await result(make(1))
  for (const [index, step] of steps.entries()) {
    const source = await result(make(0))
    let last: Signal<number> = source
    for (let level = 0; level < 50_000; level += 1) last = step(last)
    const added = index < 2 ? 50_000 : 0
    const { seen, stop } = await observe(last)
    await result(set(5, source))
    await stop()
    expect(seen).toEqual([added, 5 + added])
    await result(set(6, source))
    expect(await result(read(last))).toBe(6 + added)
  }
})

test("a selected signal that is left is not evaluated again", async () => {
  const source = await result(make(0))
  const evaluated: string[] = []
  const inner = (name: string) =>
    map((value: number) => {
      evaluated.push(name)
      return `${name}${value}`
    }, source)
  const names = [inner("a"), inner("b")] as const
  const selected = switchMap(
    (value: number) => names[value % 2 === 0 ? 0 : 1],
    source
  )
  const { seen, stop } = await observe(selected)
  await result(set(1, source))
  await result(set(3, source))
  await stop()
  expect(seen).toEqual(["a0", "b1", "b3"])
  expect(evaluated).toEqual(["a", "b", "b"])
})

test("switching to a signal with the same value and age is still a change", async () => {
  const left = await result(make(7))
  const right = await result(make(7))
  const choice = await result(make(true))
  const { seen, stop } = await observe(
    switchMap((value: boolean) => (value ? left : right), choice)
  )
  await result(set(false, choice))
  await result(set(8, left))
  await result(set(9, right))
  await stop()
  expect(seen).toEqual([7, 7, 9])
})

test("one update notifies in the order of depth and then of subscription", async () => {
  const source = await result(make(0))
  const other = await result(make(0))
  const order: string[] = []
  const watch = <Value>(name: string, from: Signal<Value>) =>
    result(
      subscribe(() => {
        order.push(name)
        return succeed(unit)
      }, from)
    )
  const deep = map(
    (value: number) => value,
    map((value: number) => value, source)
  )
  const first = map((value: number) => value, source)
  const subscriptions = [
    await watch("deep", deep),
    await watch("first", first),
    await watch(
      "second",
      map((value: number) => value, source)
    ),
    await watch("other", other),
    await watch("source", source),
    await watch("first again", first),
  ]
  order.length = 0
  await result(transaction([planSet(1, source)]))
  for (const subscription of subscriptions) {
    await result(unsubscribe(subscription))
  }
  expect(order).toEqual(["source", "first", "first again", "second", "deep"])
})

const dependentsOf = (source: Signal<unknown>): number => {
  const symbols = Object.getOwnPropertySymbols(source)
  const key = symbols.find(
    (symbol) => symbol.description === "seseragi.signal-state"
  )
  const state = (source as never)[key as never] as { dependents: Set<unknown> }
  return state.dependents.size
}

test("an update visits only the signals derived from what changed", async () => {
  const hot = await result(make(0))
  const cold = await result(make(0))
  const stops: Array<() => Promise<unknown>> = []
  let visited = 0
  for (let index = 0; index < 100; index += 1) {
    const derived = map((value: number) => value + 1, cold)
    const key = Object.getOwnPropertySymbols(derived).find(
      (symbol) => symbol.description === "seseragi.signal-state"
    )
    const state = (derived as never)[key as never] as {
      dependencies: readonly unknown[]
    }
    stops.push((await observe(derived)).stop)
    const dependencies = state.dependencies
    Object.defineProperty(state, "dependencies", {
      get: () => {
        visited += 1
        return dependencies
      },
    })
  }
  const { seen, stop } = await observe(hot)
  await result(set(1, hot))
  expect(visited).toBe(0)
  expect(seen).toEqual([0, 1])
  await stop()
  for (const each of stops) await each()
})

test("signals of one depth are told in the order of their subscriptions", async () => {
  const source = await result(make(0))
  const log: string[] = []
  const tell = (name: string, target: Signal<number>) =>
    result(
      subscribe((value: number) => {
        log.push(`${name}${value}`)
        return succeed(unit)
      }, target)
    )
  const [first, second] = [
    map((value: number) => value, source),
    map((value: number) => value, source),
  ]
  const late = await tell("b", second)
  const early = await tell("a", first)
  await tell("source", source)
  log.length = 0
  await result(set(1, source))
  expect(log).toEqual(["source1", "b1", "a1"])
  await result(unsubscribe(late))
  await tell("b", second)
  log.length = 0
  await result(set(2, source))
  expect(log).toEqual(["source2", "a2", "b2"])
  await result(unsubscribe(early))
})

test("switchMap follows the selected signal and lets go of the last one", async () => {
  const [left, right] = [await result(make(1)), await result(make(10))]
  const choice = await result(make(true))
  const { seen, stop } = await observe(
    map(
      (value: number) => value,
      switchMap(
        (chosen: boolean): Signal<number> => (chosen ? left : right),
        choice
      )
    )
  )
  expect([left, right].map(dependentsOf)).toEqual([1, 0])
  await result(set(false, choice))
  expect([left, right].map(dependentsOf)).toEqual([0, 1])
  await result(set(2, left))
  await result(set(11, right))
  expect(seen).toEqual([1, 10, 11])
  await stop()
  expect([left, right, choice].map(dependentsOf)).toEqual([0, 0, 0])
})

test("a source keeps a derived signal only while something observes it", async () => {
  const source = await result(make(0))
  const middle = map((value: number) => value + 1, source)
  const joined = combine(
    (left: number) => (right: number) => left + right,
    middle,
    middle
  )
  const [one, two] = [await observe(joined), await observe(middle)]
  await one.stop()
  expect([source, middle].map(dependentsOf)).toEqual([1, 0])
  await result(set(1, source))
  expect([one.seen, two.seen]).toEqual([[2], [1, 2]])
  await two.stop()
  expect(dependentsOf(source)).toBe(0)
})
