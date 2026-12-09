import { expect, test } from "bun:test"
import {
  attempt,
  awaitEffectValue,
  bracket,
  createEffectExecution,
  die,
  type Effect,
  EffectCancelled,
  type EffectExit,
  EffectFailed,
  EffectSucceeded,
  ensuring,
  fail,
  fork,
  interrupt,
  onCancel,
  run,
  scoped,
  succeed,
  yieldNow,
} from "../src/effect"

function gate<Value>() {
  let resolve = (_value: Value): void => {
    throw new Error("gate was not initialized")
  }
  const promise = new Promise<Value>((ready) => {
    resolve = ready
  })
  return { promise, resolve }
}

const record =
  (exits: EffectExit<string, number>[]) =>
  (_resource: string) =>
  (exit: EffectExit<string, number>): Effect<unknown, never, undefined> =>
  () => {
    exits.push(exit)
    return undefined
  }

test("bracket passes success and typed failure to release once", async () => {
  const exits: EffectExit<string, number>[] = []
  const succeeded = await run(
    attempt(bracket(succeed("resource"), () => succeed(1), record(exits))),
    {}
  )
  const failed = await run(
    attempt(
      bracket(succeed("resource"), () => fail<string>("boom"), record(exits))
    ),
    {}
  )
  expect(succeeded.value).toEqual({ tag: "Right", value: 1 })
  expect(failed.value).toEqual({ tag: "Left", value: "boom" })
  expect(exits).toEqual([EffectSucceeded(1), EffectFailed("boom")])
})

test("bracket does not release when acquire fails", async () => {
  const exits: EffectExit<string, number>[] = []
  const result = await run(
    attempt(
      bracket(fail<string>("no resource"), () => succeed(1), record(exits))
    ),
    {}
  )
  expect(result.value).toEqual({ tag: "Left", value: "no resource" })
  expect(exits).toEqual([])
})

test("an interrupted bracket releases once with EffectCancelled", async () => {
  const execution = createEffectExecution()
  const exits: EffectExit<string, number>[] = []
  const started = gate<void>()
  const blocked = gate<number>()
  const body = bracket(
    succeed("resource"),
    () => async (_environment, context) => {
      started.resolve()
      return awaitEffectValue(blocked.promise, context ?? execution.context)
    },
    record(exits)
  )
  const fiber = await fork(scoped(body))({}, execution.context)
  await started.promise
  await interrupt(fiber)({}, execution.context)
  await yieldNow()({}, execution.context)
  expect(exits).toEqual([EffectCancelled])
  await execution.close()
})

test("interrupting a running release waits for that release", async () => {
  const execution = createEffectExecution()
  const started = gate<void>()
  const finish = gate<void>()
  const trace: string[] = []
  const finalizer: Effect<unknown, never, undefined> = async () => {
    started.resolve()
    await finish.promise
    trace.push("released")
    return undefined
  }
  const fiber = await fork(ensuring(finalizer, succeed(1)))(
    {},
    execution.context
  )
  await started.promise
  const stopped = Promise.resolve(interrupt(fiber)({}, execution.context)).then(
    () => {
      trace.push("interrupted")
    }
  )
  await yieldNow()({}, execution.context)
  await yieldNow()({}, execution.context)
  expect(trace).toEqual([])
  finish.resolve()
  await stopped
  expect(trace).toEqual(["released", "interrupted"])
  await execution.close()
})

test("a defect reaches release as EffectCancelled and keeps the release defect", async () => {
  const exits: EffectExit<string, number>[] = []
  const work = bracket(
    succeed("resource"),
    () => die("use crashed"),
    () => (exit) => {
      exits.push(exit)
      return die("release crashed")
    }
  )
  const error = await run(work, {}).then(
    () => undefined,
    (reason: unknown) => reason
  )
  expect(exits).toEqual([EffectCancelled])
  expect((error as Error).message).toBe("use crashed")
  expect((error as { suppressed?: unknown[] }).suppressed).toHaveLength(1)
})

test("ensuring always runs and onCancel runs only on cancellation", async () => {
  const trace: string[] = []
  const note =
    (line: string): Effect<unknown, never, undefined> =>
    () => {
      trace.push(line)
      return undefined
    }
  await run(attempt(ensuring(note("ensuring"), fail("late"))), {})
  await run(attempt(onCancel(note("success"), succeed(1))), {})
  await run(attempt(onCancel(note("failure"), fail("late"))), {})
  await expect(
    run(onCancel(note("defect"), die("crashed")), {})
  ).rejects.toThrow("crashed")
  expect(trace).toEqual(["ensuring"])
})
