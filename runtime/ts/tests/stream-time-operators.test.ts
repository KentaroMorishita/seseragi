import { expect, test } from "bun:test"
import { createDuration } from "../src/clock-value"
import {
  createEffectExecution,
  type EffectContext,
  registerResourceFinalizer,
} from "../src/effect"
import * as streams from "../src/stream"

// A Clock whose timers fire only when the test says so.
function manualClock() {
  const timers: { fire: () => void; cancelled: boolean }[] = []
  const clock = {
    sleep: (_duration: unknown, context: EffectContext) =>
      new Promise<undefined>((resolve, reject) => {
        const timer = { fire: () => resolve(undefined), cancelled: false }
        timers.push(timer)
        context.onCancel(() => {
          timer.cancelled = true
          reject(new Error("cancelled"))
        })
      }),
  }
  return { environment: { clock }, timers }
}

// A source whose values the test sends one at a time.
function manualSource() {
  const waiting: ((result: IteratorResult<number>) => void)[] = []
  const queued: IteratorResult<number>[] = []
  let closed = false
  const send = (result: IteratorResult<number>): void => {
    const resolve = waiting.shift()
    if (resolve === undefined) queued.push(result)
    else resolve(result)
  }
  const source = streams.fromPull<unknown, never, number>(() => ({
    pull: () => {
      const result = queued.shift()
      if (result !== undefined) return Promise.resolve(result)
      return new Promise((resolve) => waiting.push(resolve))
    },
    close: () => {
      closed = true
    },
  }))
  return {
    source,
    value: (value: number) => send({ done: false, value }),
    end: () => send({ done: true, value: undefined }),
    closed: () => closed,
  }
}

const tick = () => new Promise((resolve) => setTimeout(resolve, 0))

// Waits until `ready` holds, a few turns at most.
async function until(ready: () => boolean): Promise<void> {
  for (let turn = 0; turn < 50 && !ready(); turn++) await tick()
  expect(ready()).toBe(true)
}

type Timer = { fire: () => void; cancelled: boolean }
const live = (timers: Timer[]) => timers.filter((timer) => !timer.cancelled)
const duration = createDuration(1_000_000n)

test("debounce passes on the newest value once its timer fires", async () => {
  const { environment, timers } = manualClock()
  const { source, value, end } = manualSource()
  const cursor = await streams
    .debounce(duration, source)
    .open(environment, createEffectExecution().context)
  value(1)
  value(2)
  const first = cursor.next()
  await tick()
  await until(() => timers.length === 2 && live(timers).length === 1)
  value(3)
  await until(() => timers.length === 3 && live(timers).length === 1)
  timers.at(-1)?.fire()
  expect(await first).toEqual({ done: false, value: 3 })
  // Every timer but the one that fired was stopped by a newer value.
  expect(timers.slice(0, -1).every((timer) => timer.cancelled)).toBe(true)
  value(4)
  end()
  expect(await cursor.next()).toEqual({ done: false, value: 4 })
  expect(await cursor.next()).toEqual({ done: true, value: undefined })
  await cursor.close()
})

test("closing debounce stops its timer and its source", async () => {
  const { environment, timers } = manualClock()
  const { source, value, closed } = manualSource()
  const context = createEffectExecution().context
  const cursor = await streams
    .debounce(duration, source)
    .open(environment, context)
  value(1)
  const pending = cursor.next()
  pending.catch(() => undefined)
  await tick()
  expect(timers.length).toBe(1)
  await cursor.close()
  expect(timers[0]?.cancelled).toBe(true)
  expect(closed()).toBe(true)
})

test("throttleFirst drops values until its window ends", async () => {
  const { environment, timers } = manualClock()
  const { source, value, end, closed } = manualSource()
  const cursor = await streams
    .throttleFirst(duration, source)
    .open(environment, createEffectExecution().context)
  value(1)
  value(2)
  expect(await cursor.next()).toEqual({ done: false, value: 1 })
  const next = cursor.next()
  await tick()
  timers[0]?.fire()
  await tick()
  value(3)
  expect(await next).toEqual({ done: false, value: 3 })
  end()
  expect(await cursor.next()).toEqual({ done: true, value: undefined })
  await cursor.close()
  expect(timers[1]?.cancelled).toBe(true)
  expect(closed()).toBe(true)
})

test("a zero duration passes every value on", async () => {
  const zero = createDuration(0n)
  const { environment } = manualClock()
  for (const operator of [streams.debounce, streams.throttleFirst]) {
    const cursor = await operator(zero, streams.fromArray([1, 2, 3])).open(
      environment,
      createEffectExecution().context
    )
    const values: number[] = []
    for (let result = await cursor.next(); !result.done; ) {
      values.push(result.value)
      result = await cursor.next()
    }
    expect(values).toEqual([1, 2, 3])
    await cursor.close()
  }
})

test("a throttleFirst timer that fails reaches the waiting pull", async () => {
  const failure = new Error("clock failed")
  let failSleep = (_error: unknown): void => undefined
  const clock = {
    sleep: () =>
      new Promise<undefined>((_resolve, reject) => {
        failSleep = reject
      }),
  }
  const { source, value, closed } = manualSource()
  const cursor = await streams
    .throttleFirst(duration, source)
    .open({ clock }, createEffectExecution().context)
  value(1)
  expect(await cursor.next()).toEqual({ done: false, value: 1 })
  // The source has nothing more, so this pull waits for it.
  const next = cursor.next()
  await tick()
  failSleep(failure)
  await expect(next).rejects.toBe(failure)
  await cursor.close()
  expect(closed()).toBe(true)
})

test("throttleFirst over an endless source lets its timer run", async () => {
  // A Clock on host timers, which only run when the event loop does.
  const clock = {
    sleep: (_duration: unknown, context: EffectContext) =>
      new Promise<undefined>((resolve, reject) => {
        const timer = setTimeout(() => resolve(undefined), 1)
        context.onCancel(() => {
          clearTimeout(timer)
          reject(new Error("cancelled"))
        })
      }),
  }
  let pulls = 0
  const source = streams.fromPull<unknown, never, number>(() => ({
    pull: async () => ({ done: false, value: pulls++ }),
    close: () => undefined,
  }))
  const cursor = await streams
    .throttleFirst(duration, source)
    .open({ clock }, createEffectExecution().context)
  expect(await cursor.next()).toEqual({ done: false, value: 0 })
  // The second value comes only after the host timer reopens the window.
  const second = await cursor.next()
  expect(second.done).toBe(false)
  await cursor.close()
})

test("debounce does not hold each pull until a stopped timer is cleaned up", async () => {
  const { environment } = manualClock()
  const values = Array.from({ length: 2000 }, (_, index) => index)
  const started = performance.now()
  const cursor = await streams
    .debounce(duration, streams.fromArray(values))
    .open(environment, createEffectExecution().context)
  // The source ends at once, so only its last value comes out.
  expect(await cursor.next()).toEqual({ done: false, value: 1999 })
  expect(await cursor.next()).toEqual({ done: true, value: undefined })
  await cursor.close()
  // Waiting for every cleanup took a host timer turn per value.
  expect(performance.now() - started).toBeLessThan(1000)
})

test("closing debounce waits for the cleanup of a running timer", async () => {
  let cleaned = false
  const clock = {
    sleep: (_duration: unknown, context: EffectContext) =>
      new Promise<undefined>((_resolve, reject) => {
        context.onCancel(async () => {
          await new Promise((resolve) => setTimeout(resolve, 20))
          cleaned = true
          reject(new Error("cancelled"))
        })
      }),
  }
  const { source, value } = manualSource()
  const cursor = await streams
    .debounce(duration, source)
    .open({ clock }, createEffectExecution().context)
  value(1)
  // This pull waits with a timer running and a source pull pending.
  const next = cursor.next()
  next.catch(() => undefined)
  await tick()
  await cursor.close()
  expect(cleaned).toBe(true)
})

const pause = (milliseconds: number) =>
  new Promise((resolve) => setTimeout(resolve, milliseconds))

test("closing debounce waits for every stopped timer, even after one fails", async () => {
  const failure = new Error("finalizer failed")
  let finished = false
  let timers = 0
  const clock = {
    sleep: (_duration: unknown, context: EffectContext) => {
      const index = timers++
      registerResourceFinalizer(context, async () => {
        if (index === 0) throw failure
        await pause(30)
        finished = true
      })
      return new Promise<undefined>((_resolve, reject) => {
        context.onCancel(() => reject(new Error("cancelled")))
      })
    },
  }
  const { source, value } = manualSource()
  const cursor = await streams
    .debounce(duration, source)
    .open({ clock }, createEffectExecution().context)
  value(1)
  const next = cursor.next()
  next.catch(() => undefined)
  await until(() => timers === 1)
  // The second value stops the first timer, whose cleanup fails.
  value(2)
  await until(() => timers === 2)
  await expect(cursor.close()).rejects.toBeDefined()
  expect(finished).toBe(true)
})

test("closing throttleFirst waits for the cleanup of an ended window", async () => {
  let fire = (): void => undefined
  let cleaned = false
  const clock = {
    sleep: (_duration: unknown, context: EffectContext) => {
      registerResourceFinalizer(context, async () => {
        await pause(30)
        cleaned = true
      })
      return new Promise<undefined>((resolve) => {
        fire = () => resolve(undefined)
      })
    },
  }
  const { source, value } = manualSource()
  const cursor = await streams
    .throttleFirst(duration, source)
    .open({ clock }, createEffectExecution().context)
  value(1)
  expect(await cursor.next()).toEqual({ done: false, value: 1 })
  fire()
  await tick()
  await cursor.close()
  expect(cleaned).toBe(true)
})
