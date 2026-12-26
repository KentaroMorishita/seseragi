import { expect, test } from "bun:test"
import {
  acquireRelease,
  awaitFiber,
  createEffectExecution,
  type Effect,
  ensuring,
  type Fiber,
  fork,
  interrupt,
  scoped,
  type Unit,
  yieldNow,
} from "../src/effect"

type Body = Effect<unknown, never, Unit>

const hang: Body = (_environment, context) =>
  new Promise<Unit>((_resolve, reject) => {
    context?.onCancel(() => reject(new Error("the wait was cancelled")))
  })

function recorder() {
  const events: string[] = []
  const note =
    (text: string): Body =>
    () => {
      events.push(text)
      return undefined
    }
  return { events, note }
}

function body(note: (text: string) => Body, last: Body): Body {
  return ensuring(
    note("outer"),
    ensuring(note("inner"), async (environment, context) => {
      await acquireRelease(
        () => undefined,
        () => note("resource")
      )(environment, context)
      await fork(ensuring(note("child"), hang))(environment, context)
      return last(environment, context)
    })
  )
}

test("a scope closes in the same order after a success and a cancellation", async () => {
  for (const cancelled of [false, true]) {
    const { events, note } = recorder()
    const { context, close } = createEffectExecution()
    const fiber = (await fork(body(note, cancelled ? hang : yieldNow()))(
      {},
      context
    )) as Fiber<never, Unit>
    await yieldNow()({}, context)
    if (cancelled) await interrupt(fiber)({}, context)
    const exit = await awaitFiber(fiber)({}, context)
    expect(exit.tag).toBe(cancelled ? "FiberCancelled" : "FiberSucceeded")
    expect(events).toEqual(["inner", "outer", "child", "resource"])
    await close()
  }
})

test("two interruptions run each finalizer once", async () => {
  const { events, note } = recorder()
  const { context, close } = createEffectExecution()
  const fiber = await fork(body(note, hang))({}, context)
  await yieldNow()({}, context)
  await Promise.all([
    interrupt(fiber)({}, context),
    interrupt(fiber)({}, context),
  ])
  expect(events).toEqual(["inner", "outer", "child", "resource"])
  await close()
})

test("the cleanup of a Fiber can wait for an older one of its scope", async () => {
  const { events, note } = recorder()
  const { context, close } = createEffectExecution()
  await scoped<unknown, never, Unit>(async (environment, inner) => {
    const first = await fork(hang)(environment, inner)
    const waits: Body = async (environment, context) => {
      const exit = await awaitFiber(first)(environment, context)
      return note(exit.tag)(environment, context)
    }
    await fork(ensuring(waits, hang))(environment, inner)
    return yieldNow()(environment, inner)
  })({}, context)
  expect(events).toEqual(["FiberCancelled"])
  await close()
})
