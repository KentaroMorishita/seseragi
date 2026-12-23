import { describe, expect, test } from "bun:test"
import { zeroDuration } from "../src/clock"
import {
  bracket,
  createEffectExecution,
  isEffectCancellation,
  recover,
  run,
  succeed,
  timeout,
} from "../src/effect"
import {
  CallbackReleasedError,
  createForeignTaskModule,
  type ForeignCodec,
  type ForeignRegistrationRelease,
  invokeForeignRegistration,
  invokeForeignTask,
  releaseForeignRegistration,
} from "../src/foreign"

type Listener = (value: string) => string

const retained: ForeignCodec = {
  callback: {
    parameters: ["string"],
    result: "string",
    lifetime: "retained",
    parameter: "listener",
  },
}

function register(
  host: Record<string, unknown>,
  release: ForeignRegistrationRelease,
  listener: Listener = (value) => `heard ${value}`
) {
  return invokeForeignRegistration<unknown>(
    createForeignTaskModule(async () => host),
    "on",
    "function",
    [listener],
    [retained],
    release
  )
}

describe("retained callback registrations (#1695)", () => {
  for (const [name, release, token] of [
    ["disposer", { kind: "disposer" }, "disposer"],
    ["method", { kind: "method", name: "off" }, "object"],
    ["function", { kind: "function", path: ["off"] }, "number"],
  ] as const) {
    test(`${name} release blocks the callback before the host releases`, async () => {
      let kept: Listener | undefined
      const events: string[] = []
      const off = () => {
        try {
          kept?.("late")
        } catch (error) {
          events.push((error as Error).name)
        }
      }
      const tokens = { disposer: off, object: { off }, number: 7 }
      const host = {
        on(listener: Listener) {
          kept = listener
          return tokens[token]
        },
        off,
      }
      const registered = await run(register(host, release), {})
      if (registered.kind !== "success") throw new Error("registration failed")
      expect(kept?.("a")).toBe("heard a")
      expect(kept?.("b")).toBe("heard b")
      const releaseTask = releaseForeignRegistration(registered.value, "off")
      expect((await run(releaseTask, {})).kind).toBe("success")
      expect((await run(releaseTask, {})).kind).toBe("success")
      expect(events).toEqual(["CallbackReleasedError"])
      expect(() => kept?.("c")).toThrow(CallbackReleasedError)
    })
  }

  test("a failed host release is a Js.Error and is not tried again", async () => {
    let calls = 0
    const host = {
      on: () => () => {
        calls += 1
        throw new Error("host refused")
      },
    }
    const registered = await run(register(host, { kind: "disposer" }), {})
    if (registered.kind !== "success") throw new Error("registration failed")
    const releaseTask = releaseForeignRegistration(registered.value, "off")
    expect((await run(releaseTask, {})).kind).toBe("failure")
    expect((await run(releaseTask, {})).kind).toBe("failure")
    expect(calls).toBe(1)
  })

  test("a missing release export fails before the host registers", async () => {
    let calls = 0
    const host = {
      on() {
        calls += 1
      },
    }
    const release = { kind: "function", path: ["off"] } as const
    expect((await run(register(host, release), {})).kind).toBe("failure")
    expect(calls).toBe(0)
  })

  test("a rejected registration releases the callback", async () => {
    let kept: Listener | undefined
    const host = {
      async on(listener: Listener) {
        kept = listener
        throw new Error("refused")
      },
    }
    const result = await run(register(host, { kind: "disposer" }), {})
    expect(result.kind).toBe("failure")
    expect(() => kept?.("a")).toThrow(CallbackReleasedError)
  })

  test("cancelling a pending registration releases what the host registers", async () => {
    let kept: Listener | undefined
    let answer: ((dispose: () => Promise<void>) => void) | undefined
    let started: (() => void) | undefined
    const calling = new Promise<void>((resolve) => {
      started = resolve
    })
    let disposed = 0
    const host = {
      on(listener: Listener) {
        kept = listener
        started?.()
        return new Promise<() => Promise<void>>((resolve) => {
          answer = resolve
        })
      },
    }
    const execution = createEffectExecution()
    const observed = run(
      register(host, { kind: "disposer" }),
      {},
      execution.context
    ).then(
      () => undefined,
      (error: unknown) => error
    )
    await calling
    const cancelled = execution.cancel()
    await Bun.sleep(0)
    expect(() => kept?.("a")).toThrow(CallbackReleasedError)
    answer?.(async () => {
      await Bun.sleep(20)
      disposed += 1
    })
    await cancelled
    expect(isEffectCancellation(await observed)).toBe(true)
    expect(disposed).toBe(1)
    await execution.close()
  })

  test("a failed release after a cancellation is a defect", async () => {
    let calls = 0
    const host = {
      on: async () => {
        await Bun.sleep(20)
        return () => {
          calls += 1
          throw new Error("host refused")
        }
      },
    }
    const clock = { now: () => 0n as never, sleep: async () => undefined }
    const program = timeout(
      zeroDuration(),
      register(host, { kind: "disposer" })
    )
    await expect(run(program, { clock } as never)).rejects.toThrow(
      "host refused"
    )
    expect(calls).toBe(1)
  })

  for (const answer of ["at once", "later"] as const) {
    test(`a host that cancels while it registers, answering ${answer}, reports a failed release`, async () => {
      let calls = 0
      const execution = createEffectExecution()
      let cancelled: Promise<unknown> | undefined
      const dispose = () => {
        calls += 1
        throw new Error("host refused")
      }
      const host = {
        on() {
          cancelled = execution.cancel().then(
            () => undefined,
            (error: unknown) => error
          )
          return answer === "at once"
            ? dispose
            : Bun.sleep(5).then(() => dispose)
        },
      }
      const observed = await run(
        register(host, { kind: "disposer" }),
        {},
        execution.context
      ).catch((error: unknown) => error)
      expect(isEffectCancellation(observed)).toBe(true)
      expect(await cancelled).toMatchObject({ message: "host refused" })
      expect(calls).toBe(1)
    })
  }

  test("a cancellation right after the host's answer releases once", async () => {
    for (let turns = 0; turns < 6; turns += 1) {
      let disposed = 0
      const execution = createEffectExecution()
      let cancelled: Promise<void> | undefined
      const host = {
        on() {
          const answer = Promise.resolve(() => {
            disposed += 1
          })
          let moment: Promise<unknown> = answer
          for (let turn = 0; turn < turns; turn += 1) {
            moment = moment.then(() => undefined)
          }
          void moment.then(() => {
            cancelled = execution.cancel()
          })
          return answer
        },
      }
      const program = bracket(
        register(host, { kind: "disposer" }),
        () => succeed(undefined),
        (registration) => () =>
          recover(
            (_error: unknown) => succeed(undefined),
            releaseForeignRegistration(registration, "off")
          )
      )
      await run(program, {}, execution.context).catch(() => undefined)
      while (cancelled === undefined) await Promise.resolve()
      await cancelled
      await execution.close()
      expect(disposed).toBe(1)
    }
  })

  test("a registration crosses back as the host's own value", async () => {
    const host = {
      on: () => 7,
      off: () => undefined,
      describe: (id: unknown) => `id ${id}`,
    }
    const release = { kind: "function", path: ["off"] } as const
    const registered = await run(register(host, release), {})
    if (registered.kind !== "success") throw new Error("registration failed")
    const described = await run(
      invokeForeignTask<string>(
        createForeignTaskModule(async () => host),
        "describe",
        "function",
        [registered.value],
        ["opaque"],
        "string"
      ),
      {}
    )
    expect(described).toMatchObject({ kind: "success", value: "id 7" })
  })
})
