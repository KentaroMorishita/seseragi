import { expect, test } from "bun:test"
import {
  acquireRelease,
  atSource,
  attempt,
  createEffectExecution,
  defer,
  type Effect,
  EffectCancellation,
  effectFunctor,
  fail,
  flatMap,
  mapError,
  race,
  recover,
  run,
  scoped,
  succeed,
} from "../src/effect"
import { Left, Right } from "../src/sum"

test("100,000 deferred sources are cold and repeatable", async () => {
  let calls = 0
  const descend = (remaining: number): Effect<unknown, never, number> =>
    defer(() => {
      calls++
      return remaining === 0 ? succeed(42) : descend(remaining - 1)
    })
  const work = descend(100_000)
  expect(calls).toBe(0)
  expect(await run(work, {})).toEqual({ kind: "success", value: 42 })
  expect(calls).toBe(100_001)
  expect(await run(work, {})).toEqual({ kind: "success", value: 42 })
  expect(calls).toBe(200_002)
})

test("100,000 left-associated binds are cold, repeatable and stack safe", async () => {
  let calls = 0
  let work: Effect<unknown, never, number> = succeed(0)
  for (let index = 0; index < 100_000; index++) {
    work = flatMap(work, (value) => {
      calls++
      return succeed(value + 1)
    })
  }
  expect(calls).toBe(0)
  expect(await run(work, {})).toEqual({ kind: "success", value: 100_000 })
  expect(calls).toBe(100_000)
  expect(await run(work, {})).toEqual({ kind: "success", value: 100_000 })
  expect(calls).toBe(200_000)
})

test("100,000 right-associated continuations use constant stack", async () => {
  const loop = (remaining: number): Effect<unknown, never, number> =>
    flatMap(succeed(remaining), (value) =>
      value === 0 ? succeed(42) : loop(value - 1)
    )
  expect(await run(loop(100_000), {})).toEqual({ kind: "success", value: 42 })
})

test("bind plans preserve failure payloads, defects, cancellation and LIFO cleanup", async () => {
  for (const outcome of ["failure", "defect", "cancel"] as const) {
    const events: string[] = []
    const execution = createEffectExecution()
    const payload = { message: "expected" }
    const resource = (name: string) =>
      acquireRelease(succeed(name), () => () => {
        events.push(`release:${name}`)
      })
    const work = scoped(
      flatMap(resource("outer"), () =>
        flatMap(resource("inner"), () =>
          flatMap(succeed(1), () => {
            events.push("callback")
            if (outcome === "failure") return fail(payload)
            if (outcome === "defect") throw payload
            void execution.cancel()
            return succeed(42)
          })
        )
      )
    )
    const guarded = flatMap(work, () => {
      events.push("unexpected")
      return succeed(0)
    })
    if (outcome === "failure") {
      expect(await run(guarded, {}, execution.context)).toEqual({
        kind: "failure",
        error: payload,
      })
    } else if (outcome === "defect") {
      await expect(run(guarded, {}, execution.context)).rejects.toBe(payload)
    } else {
      await expect(run(guarded, {}, execution.context)).rejects.toBeInstanceOf(
        EffectCancellation
      )
      await execution.cancel()
    }
    await execution.close()
    expect(events).toEqual(["callback", "release:inner", "release:outer"])
  }
})

test("50,000 stacked map, mapError, attempt and recover plans are cold and stack safe", async () => {
  const depth = 50_000

  let mapCalls = 0
  let mapped: Effect<unknown, never, number> = succeed(0)
  for (let i = 0; i < depth; i++) {
    mapped = effectFunctor.map((value: number) => {
      mapCalls++
      return value + 1
    })(mapped)
  }
  expect(mapCalls).toBe(0)
  expect(await run(mapped, {})).toEqual({ kind: "success", value: depth })
  expect(mapCalls).toBe(depth)
  expect(await run(mapped, {})).toEqual({ kind: "success", value: depth })
  expect(mapCalls).toBe(depth * 2)

  let mappedError: Effect<unknown, number, never> = fail(0)
  for (let i = 0; i < depth; i++) {
    mappedError = mapError((error: number) => error + 1, mappedError)
  }
  expect(await run(mappedError, {})).toEqual({ kind: "failure", error: depth })

  let recovered: Effect<unknown, number, number> = fail(0)
  for (let i = 0; i < depth; i++) {
    recovered = recover((error: number) => fail(error + 1), recovered)
  }
  recovered = recover((error: number) => succeed(error), recovered)
  expect(await run(recovered, {})).toEqual({ kind: "success", value: depth })

  let attempted: Effect<unknown, never, unknown> = succeed(1)
  for (let i = 0; i < depth; i++) {
    attempted = attempt(attempted)
  }
  const attemptResult = await run(attempted, {})
  expect(attemptResult.kind).toBe("success")
  let unwrapped = attemptResult.kind === "success" ? attemptResult.value : null
  for (let i = 0; i < depth; i++) {
    expect((unwrapped as { tag: string }).tag).toBe("Right")
    unwrapped = (unwrapped as { value: unknown }).value
  }
  expect(unwrapped).toBe(1)

  const attemptedFailure = effectFunctor.map((value: unknown) => value)(
    attempt(fail("boom"))
  )
  expect(await run(attemptedFailure, {})).toEqual({
    kind: "success",
    value: Left("boom"),
  })
})

test("located map, mapError, attempt and recover do not add extra race turns", async () => {
  const source = { file: "race.ssrg", line: 1, column: 1 }
  const twoSteps = atSource(
    source,
    () =>
      flatMap(
        atSource(source, () => succeed(undefined), true),
        () => atSource(source, () => succeed(2), true)
      ),
    true
  )
  const locatedOne = atSource(source, () => succeed(1), true)

  expect(
    await run(
      race(
        atSource(
          source,
          () => effectFunctor.map((x: number) => x)(locatedOne),
          true
        ),
        twoSteps
      ),
      {}
    )
  ).toEqual({ kind: "success", value: 1 })

  expect(
    await run(
      race(
        atSource(source, () => mapError((e: never) => e, locatedOne), true),
        twoSteps
      ),
      {}
    )
  ).toEqual({ kind: "success", value: 1 })

  expect(
    await run(
      race(
        atSource(source, () => recover(() => succeed(0), locatedOne), true),
        twoSteps
      ),
      {}
    )
  ).toEqual({ kind: "success", value: 1 })

  const twoStepsRight = atSource(
    source,
    () =>
      flatMap(
        atSource(source, () => succeed(undefined), true),
        () => atSource(source, () => succeed(Right(2)), true)
      ),
    true
  )
  expect(
    await run(
      race(
        atSource(source, () => attempt(locatedOne), true),
        twoStepsRight
      ),
      {}
    )
  ).toEqual({ kind: "success", value: Right(1) })

  const handledFail = atSource(
    source,
    () =>
      effectFunctor.map(() => 2)(
        atSource(
          source,
          () => attempt(atSource(source, () => fail("e"), true)),
          true
        )
      ),
    true
  )
  expect(await run(race(locatedOne, handledFail), {})).toEqual({
    kind: "success",
    value: 1,
  })

  const execution = createEffectExecution()
  let bindCalled = false
  const cancelledInMap = flatMap(
    effectFunctor.map((value: number) => {
      void execution.cancel()
      return value + 1
    })(succeed(1)),
    (value) => {
      bindCalled = true
      return succeed(value)
    }
  )
  await expect(
    run(cancelledInMap, {}, execution.context)
  ).rejects.toBeInstanceOf(EffectCancellation)
  expect(bindCalled).toBe(false)
  await execution.cancel()
  await execution.close()
})
