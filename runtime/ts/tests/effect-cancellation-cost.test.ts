import { expect, test } from "bun:test"
import * as deferreds from "../src/deferred"
import {
  createEffectExecution,
  type Effect,
  EffectCancellation,
  type EffectContext,
  run,
} from "../src/effect"

test("a cancellation records no stack and leaves the limit as it was", async () => {
  const limit = Error.stackTraceLimit
  expect(new EffectCancellation().stack ?? "").not.toContain("    at ")
  let reason: unknown
  const waiting: Effect<unknown, never, void> = (
    _environment: unknown,
    context: EffectContext
  ) =>
    new Promise<void>((resolve) => {
      context.onCancel(() => {
        reason = context.signal.reason
        resolve()
      })
    })
  const execution = createEffectExecution()
  const ended = Promise.resolve(run(waiting, {}, execution.context)).catch(
    () => undefined
  )
  await execution.cancel()
  await ended
  expect(reason).toBeInstanceOf(DOMException)
  expect((reason as DOMException).name).toBe("AbortError")
  expect(Error.stackTraceLimit).toBe(limit)
  expect(new Error("later").stack).toContain("    at ")
})

test("waits on a Deferred end in their order after some were cancelled", async () => {
  const deferred = (await deferreds.make<string, number>()(
    {},
    createEffectExecution().context
  )) as deferreds.Deferred<string, number>
  const ended: number[] = []
  const waits = [0, 1, 2, 3].map((index) => {
    const execution = createEffectExecution()
    const result = Promise.resolve(
      run(deferreds.awaitDeferred(deferred), {}, execution.context)
    ).then(
      () => ended.push(index),
      () => undefined
    )
    return { execution, result }
  })
  await Promise.resolve()
  await waits[1]!.execution.cancel()
  await run(deferreds.succeed(7, deferred), {}, createEffectExecution().context)
  await Promise.all(waits.map(({ result }) => result))
  expect(ended).toEqual([0, 2, 3])
})
