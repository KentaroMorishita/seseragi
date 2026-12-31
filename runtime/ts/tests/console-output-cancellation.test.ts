import { expect, test } from "bun:test"
import {
  type Console,
  type ConsoleEnvironment,
  errorLine,
  print,
  println,
} from "../src/console-service"
import {
  acquireRelease,
  createEffectExecution,
  type Effect,
  type EffectContext,
  flatMap,
  overdueHostTurn,
  race,
  recover,
  run,
  scoped,
  succeed,
  unit,
  yieldNow,
} from "../src/effect"
import { type ServiceOperation, serviceSuccess } from "../src/service"
import * as streams from "../src/stream"

type Step<Value> = Effect<ConsoleEnvironment, never, Value>

// As Node does for a pipe, it writes at once and reports the end later.
const lateConsole = (delay: number) => {
  const lines: string[] = []
  const write = (value: string): ServiceOperation<never, typeof unit> => {
    lines.push(value)
    return Bun.sleep(delay).then(() => serviceSuccess(unit))
  }
  const console = {
    print: write,
    println: write,
    error: write,
    errorLine: write,
    flush: () => serviceSuccess(unit),
  } as unknown as Console
  return { console, lines }
}

const outputs = { print, println, errorLine }

for (const [name, output] of Object.entries(outputs)) {
  const say = (value: string): Step<unknown> =>
    recover(() => succeed(unit), output(value)) as Step<unknown>

  test(`an acquisition that ends with ${name} is released after a cancellation`, async () => {
    const { console, lines } = lateConsole(20)
    const held = scoped(
      flatMap(
        acquireRelease(say("open"), () => say("close") as Step<typeof unit>),
        () => succeed(1)
      )
    ) as Step<number>
    const result = await run(race(held, succeed(2)), { console })
    expect(result).toEqual({ kind: "success", value: 2 })
    expect(lines).toEqual(["open", "close"])
  })

  test(`${name} starts on a busy host as on an idle one`, async () => {
    const { console, lines } = lateConsole(1)
    const held = flatMap(say("started"), () => succeed(1)) as Step<number>
    // The host is due for a turn when the output is about to start.
    overdueHostTurn()
    const busyUntil = performance.now() + 15
    while (performance.now() < busyUntil);
    const result = await run(race(held, succeed(2)), { console })
    expect(result).toEqual({ kind: "success", value: 2 })
    expect(lines).toEqual(["started"])
  })

  test(`no ${name} starts after a cancellation during another`, async () => {
    const { console, lines } = lateConsole(20)
    const execution = createEffectExecution()
    const program = flatMap(say("first"), () => say("second"))
    const running = Promise.resolve(
      program({ console }, execution.context as EffectContext)
    ).catch(() => "cancelled")
    await Bun.sleep(5)
    await execution.cancel()
    expect(await running).toBe("cancelled")
    expect(lines).toEqual(["first"])
  })
}

const mixedLateConsole = (stdoutDelay: number, stderrDelay: number) => {
  const lines: string[] = []
  const write =
    (delay: number) =>
    (value: string): ServiceOperation<never, typeof unit> => {
      lines.push(value)
      return Bun.sleep(delay).then(() => serviceSuccess(unit))
    }
  const console = {
    print: write(stdoutDelay),
    println: write(stdoutDelay),
    error: write(stderrDelay),
    errorLine: write(stderrDelay),
    flush: () => serviceSuccess(unit),
  } as unknown as Console
  return { console, lines }
}

for (const { label, yieldBetween, cancelAfterMs } of [
  { label: "without yield", yieldBetween: false, cancelAfterMs: 50 },
  { label: "with yield", yieldBetween: true, cancelAfterMs: 10 },
]) {
  test(`buffered stream cancellation releases consumer acquisition ${label}`, async () => {
    const { console, lines } = mixedLateConsole(20, 100)
    const sayOut = (value: string): Step<unknown> =>
      recover(() => succeed(unit), println(value)) as Step<unknown>
    const sayErr = (value: string): Step<typeof unit> =>
      recover(() => succeed(unit), errorLine(value)) as Step<typeof unit>
    const capacity = streams.bufferCapacity(1)
    if (capacity.tag !== "Right") throw new Error("expected valid capacity")
    const afterA = yieldBetween
      ? flatMap(yieldNow(unit) as Step<typeof unit>, () => sayOut("b"))
      : sayOut("b")
    const producer = streams.concat(
      streams.fromEffect(
        flatMap(sayOut("a"), () =>
          flatMap(afterA, () => succeed(2) as Step<number>)
        )
      ) as streams.Stream<ConsoleEnvironment, never, number>,
      streams.singleton(1) as streams.Stream<ConsoleEnvironment, never, number>
    )
    const buffered = streams.buffer(capacity.value, producer)
    const consumer = streams.runForEach(
      () =>
        scoped(
          flatMap(
            acquireRelease(sayErr("open"), () => sayErr("close")),
            () => succeed(unit)
          )
        ) as Step<typeof unit>,
      buffered
    )
    const execution = createEffectExecution()
    const running = Promise.resolve(
      consumer({ console }, execution.context as EffectContext)
    ).catch(() => "cancelled")
    await Bun.sleep(cancelAfterMs)
    await execution.cancel()
    expect(await running).toBe("cancelled")
    expect(lines).toContain("a")
    expect(lines).toContain("open")
    expect(lines).toContain("close")
    expect(lines.indexOf("close")).toBeGreaterThan(lines.indexOf("open"))
  })
}
