import { describe, expect, test } from "bun:test"
import { run } from "../src/effect"
import {
  CallbackReleasedError,
  createCallbackReleaser,
  createCallbackScope,
  createForeignTaskModule,
  invokeForeignPure,
  invokeForeignTask,
} from "../src/foreign"

describe("foreign callback lifetime enforcement (#1695)", () => {
  test("during-call callback is rejected after invokeForeignPure returns", () => {
    let saved: ((value: string) => string) | undefined
    let calls = 0
    const host = {
      capture(cb: (value: string) => string): string {
        saved = cb
        return cb("inside")
      },
    }
    const result = invokeForeignPure<string>(
      host,
      "capture",
      "function",
      [
        (value: string) => {
          calls += 1
          return value.toUpperCase()
        },
      ],
      [
        {
          callback: {
            parameters: ["string"],
            result: "string",
            parameter: "cb",
          },
        },
      ],
      "string"
    )
    expect(result).toBe("INSIDE")
    expect(calls).toBe(1)
    expect(() => saved?.("after")).toThrow(CallbackReleasedError)
    expect(calls).toBe(1)
  })

  test("until-settled stays valid until the promise settles, then rejects", async () => {
    let saved: ((value: string) => void) | undefined
    let resolveHost: (() => void) | undefined
    let markStarted: (() => void) | undefined
    const started = new Promise<void>((resolve) => {
      markStarted = resolve
    })
    let calls = 0
    const mod = createForeignTaskModule(async () => ({
      fetchAll(cb: (value: string) => void): Promise<void> {
        saved = cb
        markStarted?.()
        return new Promise<void>((resolve) => {
          resolveHost = resolve
        })
      },
    }))
    const task = invokeForeignTask<void>(
      mod,
      "fetchAll",
      "function",
      [
        () => {
          calls += 1
        },
      ],
      [
        {
          callback: {
            parameters: ["string"],
            result: "unit",
            lifetime: "until-settled",
            parameter: "cb",
          },
        },
      ],
      "unit"
    )
    const pending = run(task, {})
    await started
    saved?.("during-promise")
    expect(calls).toBe(1)
    resolveHost?.()
    await pending
    expect(() => saved?.("after-settle")).toThrow(CallbackReleasedError)
    expect(calls).toBe(1)
  })

  test("promise-invocation callback rejects with CallbackReleasedError after release", async () => {
    let saved: ((value: string) => Promise<void>) | undefined
    const mod = createForeignTaskModule(async () => ({
      run(cb: (value: string) => Promise<void>): Promise<void> {
        saved = cb
        return Promise.resolve()
      },
    }))
    const task = invokeForeignTask<void>(
      mod,
      "run",
      "function",
      [() => undefined],
      [
        {
          callback: {
            parameters: ["string"],
            result: "unit",
            lifetime: "until-settled",
            invocation: "promise",
            parameter: "cb",
          },
        },
      ],
      "unit"
    )
    await run(task, {})
    await expect(saved?.("late")).rejects.toBeInstanceOf(CallbackReleasedError)
  })

  test("retained callback stays callable after the registration task settles", async () => {
    let saved: ((value: string) => void) | undefined
    let calls = 0
    const mod = createForeignTaskModule(async () => ({
      on(cb: (value: string) => void): Promise<object> {
        saved = cb
        return Promise.resolve({})
      },
    }))
    const task = invokeForeignTask<object>(
      mod,
      "on",
      "function",
      [
        () => {
          calls += 1
        },
      ],
      [
        {
          callback: {
            parameters: ["string"],
            result: "unit",
            lifetime: "retained",
            parameter: "listener",
          },
        },
      ],
      "opaque"
    )
    await run(task, {})
    saved?.("event")
    expect(calls).toBe(1)
  })

  test("release blocks new calls before hostRelease runs", () => {
    let released = false
    let reentrantSawReleased = false
    const scope = createCallbackScope("events")
    scope.register("retained", () => {
      released = true
    })
    const release = createCallbackReleaser(
      () => scope.releaseAll(),
      () => {
        reentrantSawReleased = released
        if (released) {
          throw new CallbackReleasedError("events", "listener", "retained")
        }
      }
    )
    expect(() => release()).toThrow(CallbackReleasedError)
    expect(reentrantSawReleased).toBe(true)
    // Subsequent call must still surface the failure instead of succeeding.
    expect(() => release()).toThrow(CallbackReleasedError)
  })

  test("failed host release is not masked as success on retry", async () => {
    let attempts = 0
    const boom = new Error("host unsubscribe failed")
    const release = createCallbackReleaser(
      () => undefined,
      async () => {
        attempts += 1
        throw boom
      }
    )
    await expect(Promise.resolve().then(() => release())).rejects.toBe(boom)
    await expect(Promise.resolve().then(() => release())).rejects.toBe(boom)
    expect(attempts).toBe(1)
  })

  test("until-settled stays open until bridge observes await resumption", async () => {
    let saved: ((value: string) => void) | undefined
    let resolveHost!: () => void
    let markStarted!: () => void
    const started = new Promise<void>((resolve) => {
      markStarted = resolve
    })
    let sameTurnCalled = false
    const mod = createForeignTaskModule(async () => ({
      run(cb: (value: string) => void): Promise<void> {
        saved = cb
        markStarted()
        return new Promise<void>((resolve) => {
          resolveHost = resolve
        })
      },
    }))
    const task = invokeForeignTask<void>(
      mod,
      "run",
      "function",
      [
        () => {
          sameTurnCalled = true
        },
      ],
      [
        {
          callback: {
            parameters: ["string"],
            result: "unit",
            lifetime: "until-settled",
            parameter: "cb",
          },
        },
      ],
      "unit"
    )
    const execution = run(task, {})
    await started
    resolveHost()
    // Same turn right after resolve(): bridge await has not resumed yet.
    saved?.("same-turn")
    expect(sameTurnCalled).toBe(true)
    await execution
    expect(() => saved?.("after-observed")).toThrow(CallbackReleasedError)
  })
})
