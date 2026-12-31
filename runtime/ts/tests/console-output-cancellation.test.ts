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
} from "../src/effect"
import { type ServiceOperation, serviceSuccess } from "../src/service"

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
