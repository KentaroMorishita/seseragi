import { expect, test } from "bun:test"
import {
  createEffectExecution,
  type Effect,
  run,
  unit,
  yieldNow,
} from "../src/effect"
import { make, set, subscribe, unsubscribe } from "../src/signal"

type Program<Value> = Effect<unknown, never, Value>

async function result<Value>(effect: Program<Value>): Promise<Value> {
  const ended = await run(effect, {})
  if (ended.kind !== "success") throw new Error("failed")
  return ended.value
}

test("an update made by the first call of an observer reaches it", async () => {
  const count = await result(make(0))
  const seen: string[] = []
  const subscription = await result(
    subscribe(
      (value: number): Program<undefined> =>
        async (environment, context) => {
          seen.push(`${value}`)
          if (value < 2) await set(value + 1, count)(environment, context)
          await yieldNow()(environment, context)
          seen.push(`${value} end`)
          return unit
        },
      count
    )
  )
  expect(seen).toEqual(["0", "0 end", "1", "1 end", "2", "2 end"])
  await result(set(5, count))
  await result(unsubscribe(subscription))
  await result(set(6, count))
  expect(seen.slice(6)).toEqual(["5", "5 end"])
})

test("a defect while an observer catches up leaves no subscription", async () => {
  for (const failing of [0, 1]) {
    const count = await result(make(0))
    const seen: number[] = []
    const observer =
      (value: number): Program<undefined> =>
      async (environment, context) => {
        seen.push(value)
        if (value === 0) await set(1, count)(environment, context)
        if (value === failing) throw new Error("observer")
        return unit
      }
    await expect(result(subscribe(observer, count))).rejects.toThrow("observer")
    await result(set(7, count))
    expect(seen).toEqual(failing === 0 ? [0] : [0, 1])
  }
})

test("a cancellation during the first call leaves no subscription", async () => {
  const count = await result(make(0))
  const seen: number[] = []
  const execution = createEffectExecution()
  let started = (): void => undefined
  const running = new Promise<void>((resolve) => {
    started = resolve
  })
  const observer =
    (value: number): Program<undefined> =>
    async (environment, context) => {
      seen.push(value)
      started()
      while (true) await yieldNow()(environment, context)
    }
  const subscribing = run(
    subscribe(observer, count) as Program<unknown>,
    {},
    execution.context
  ).catch(() => undefined)
  await running
  await result(set(1, count))
  await execution.cancel()
  await subscribing
  await result(set(2, count))
  expect(seen).toEqual([0])
})
