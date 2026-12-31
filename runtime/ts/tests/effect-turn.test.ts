import { expect, test } from "bun:test"
import { milliseconds } from "../src/clock"
import * as deferreds from "../src/deferred"
import {
  acquireRelease,
  attempt,
  type Effect,
  type EffectContext,
  ensuring,
  fail,
  flatMap,
  fork,
  interrupt,
  join,
  parallel,
  race,
  run,
  succeed,
  timeout,
  unit,
  yieldNow,
} from "../src/effect"
import { invokeForeignTask } from "../src/foreign"
import * as queues from "../src/queue"
import * as semaphores from "../src/semaphore"
import { serviceEffect, serviceSuccess } from "../src/service"
import * as streams from "../src/stream"
import { Just, Left, Nothing, Right } from "../src/sum"
import { testEnvironment } from "../src/test"

type Step = Effect<unknown, never, unknown>

const then = <Value>(
  first: Step,
  next: Effect<unknown, string, Value>
): Effect<unknown, string, Value> => flatMap(first, () => next)

const steps = <Value>(
  count: number,
  end: Effect<unknown, string, Value>
): Effect<unknown, string, Value> => {
  let effect = end
  for (let step = 0; step < count; step += 1)
    effect = then(succeed(unit), effect)
  return effect
}

// A host operation that completes without waiting.
const hostStep = serviceEffect(() => serviceSuccess(unit)) as Step
const yielding = yieldNow() as Step

const duration = (value: number) => {
  const result = milliseconds(value)
  if (result.tag === "Left") throw new Error("invalid duration")
  return result.value
}

const clock = {
  sleep: (_duration: unknown, _context: EffectContext) =>
    new Promise<undefined>((resolve) =>
      setTimeout(() => resolve(undefined), 0)
    ),
}

const successOf = async <Value>(
  effect: Effect<never, string, Value>
): Promise<unknown> => {
  const result = await run(attempt(effect as Effect<unknown, string, Value>), {
    clock,
  })
  return result.kind === "success" ? result.value : result
}

for (const count of [0, 1, 7, 500]) {
  test(`race prefers the left side of one turn, ${count} steps longer`, async () => {
    expect(await successOf(race(steps(count, succeed(1)), succeed(2)))).toEqual(
      Right(1)
    )
    expect(await successOf(race(succeed(1), steps(count, succeed(2))))).toEqual(
      Right(1)
    )
    expect(await successOf(race(steps(count, fail("l")), succeed(2)))).toEqual(
      Left("l")
    )
  })

  test(`parallel fails with the lowest index of one turn, ${count} steps longer`, async () => {
    expect(
      await successOf(parallel([steps(count, fail("a")), fail("b")]))
    ).toEqual(Left("a"))
    expect(
      await successOf(parallel([fail("a"), steps(count, fail("b"))]))
    ).toEqual(Left("a"))
  })

  test(`a zero timeout waits for the turn of its source, ${count} steps`, async () => {
    const zero = duration(0)
    expect(await successOf(timeout(zero, steps(count, succeed(1))))).toEqual(
      Right(Just(1))
    )
    expect(await successOf(timeout(zero, steps(count, fail("e"))))).toEqual(
      Left("e")
    )
  })
}

test("a side that passed a checkpoint is in a later turn", async () => {
  for (const checkpoint of [hostStep, yielding]) {
    expect(
      await successOf(race(then(checkpoint, steps(9, succeed(1))), succeed(2)))
    ).toEqual(Right(2))
    expect(
      await successOf(race(steps(9, succeed(1)), then(checkpoint, succeed(2))))
    ).toEqual(Right(1))
  }
  expect(
    await successOf(parallel([then(hostStep, steps(9, fail("a"))), fail("b")]))
  ).toEqual(Left("b"))
})

test("a Deferred that is already complete is no checkpoint", async () => {
  const ready = flatMap(deferreds.make<never, number>(), (gate) =>
    then(
      deferreds.succeed(1, gate) as Step,
      steps(9, deferreds.awaitDeferred(gate) as Effect<unknown, string, number>)
    )
  ) as Effect<unknown, string, number>
  expect(await successOf(race(ready, succeed(2)))).toEqual(Right(1))
})

test("waiting for a Fiber of the same turn is no checkpoint", async () => {
  const nested = race(steps(3, succeed(1)), steps(500, succeed(3)))
  expect(await successOf(race(nested, succeed(2)))).toEqual(Right(1))
  const timed = timeout(duration(1000), steps(3, succeed(1)))
  expect(
    await successOf(race(timed as Effect<never, string, unknown>, succeed(2)))
  ).toEqual(Right(Just(1)))
  const joined = flatMap(fork(steps(3, succeed(1))), (fiber) => join(fiber))
  expect(await successOf(race(joined, succeed(2)))).toEqual(Right(1))
  const late = race(then(hostStep, succeed(1)), then(hostStep, succeed(3)))
  expect(await successOf(race(late, succeed(2)))).toEqual(Right(2))
})

test("a left side that never waits does not suspend the race", async () => {
  const forever: Effect<unknown, string, number> = flatMap(
    succeed(unit),
    () => forever
  )
  expect(await successOf(race(forever, succeed(2)))).toEqual(Right(2))
  expect(await successOf(race(succeed(1), forever))).toEqual(Right(1))
})

test("a left side waiting on the host does not suspend the race", async () => {
  const pending: Effect<unknown, string, number> = () =>
    new Promise<number>(() => undefined)
  expect(await successOf(race(pending, succeed(2)))).toEqual(Right(2))
})

test("a sleep on the test clock ends the turn", async () => {
  const environment = testEnvironment(1, { stdout: "", stderr: "" })
  const nap: Effect<typeof environment, never, undefined> = (
    { clock },
    context
  ) => clock.sleep(duration(2), context as EffectContext)
  const source = steps(9, succeed(1))
  const result = await run(
    timeout(
      duration(1),
      flatMap(nap, () => source)
    ),
    environment
  )
  expect(result).toEqual({ kind: "success", value: Nothing })
})

test("a long cleanup of an interrupted Fiber does not hold back the winner", async () => {
  const cleanup = 1000
  for (const [side, expected] of [
    ["timeout", Right(Nothing)],
    ["race", Right(2)],
  ] as const) {
    let release = (): void => undefined
    const released = new Promise<undefined>((resolve) => {
      const timer = setTimeout(() => resolve(undefined), cleanup)
      release = () => {
        clearTimeout(timer)
        resolve(undefined)
      }
    })
    const slow = flatMap(
      acquireRelease(succeed(unit), () => () => released),
      () =>
        (() => new Promise<never>(() => undefined)) as Effect<
          unknown,
          never,
          never
        >
    )
    const late = (() =>
      new Promise<number>((resolve) =>
        setTimeout(() => resolve(2), 5)
      )) as Effect<unknown, string, number>
    const effect = flatMap(fork(slow), (fiber) =>
      then(
        yielding,
        (side === "timeout"
          ? timeout(duration(1), interrupt(fiber))
          : race(
              interrupt(fiber) as Effect<unknown, string, unknown>,
              late
            )) as Effect<unknown, string, unknown>
      )
    )
    let settled: unknown
    // The scope that forked the Fiber ends only after its cleanup.
    const observed = flatMap(attempt(effect), (value) => () => {
      settled = value
      release()
      return value
    })
    const started = performance.now()
    await run(observed as Effect<unknown, never, unknown>, { clock })
    expect(settled).toEqual(expected)
    expect(performance.now() - started).toBeLessThan(cleanup / 2)
  }
})

// Opens a gate after some turns, so both sides go on in the same turn.
const gated = (
  sides: (
    gate: Effect<unknown, string, number>
  ) => Effect<unknown, string, unknown>
) =>
  flatMap(
    deferreds.make<string, number>(unit) as Effect<
      unknown,
      string,
      deferreds.Deferred<string, number>
    >,
    (gate) =>
      flatMap(fork(then(turns(3), deferreds.succeed(1, gate) as Step)), () =>
        sides(deferreds.awaitDeferred(gate))
      )
  ) as Effect<unknown, string, unknown>

const turns = (count: number): Step => {
  let effect = succeed(unit) as Step
  for (let turn = 0; turn < count; turn += 1) {
    const rest = effect
    effect = flatMap(yielding, () => rest) as Step
  }
  return effect
}

for (const [name, both] of [
  ["merge", streams.merge],
  ["zip", streams.zip],
] as const) {
  for (const count of [0, 1, 2, 4]) {
    test(`race compares turns, not the time a ${name} takes to close, after ${count}`, async () => {
      const result = await successOf(
        gated((gate) => {
          const side = streams.fromEffect(gate)
          const closing = streams.runCollect(
            (both as typeof streams.merge)(side, side)
          )
          return race(
            flatMap(gate, () => then(turns(count), succeed("direct"))),
            flatMap(closing, () => succeed("stream"))
          )
        })
      )
      expect(result).toEqual(Right(count === 0 ? "direct" : "stream"))
    })
  }
}

test("a left side that ends first does not wait for one that never ends", async () => {
  const never = (() => new Promise<never>(() => undefined)) as Effect<
    unknown,
    string,
    never
  >
  const left = then<unknown>(turns(2), succeed(1))
  expect(await successOf(race(left, never))).toEqual(Right(1))
  const stream = streams.runCollect(
    streams.merge(streams.fromEffect(never), streams.fromArray([1]))
  )
  expect(await successOf(race(left, stream))).toEqual(Right(1))
})

test("a left stream that ends in the earlier turn wins while it closes", async () => {
  for (const count of [1, 2]) {
    const result = await successOf(
      gated((gate) => {
        const side = streams.fromEffect(gate)
        return race(
          flatMap(streams.runCollect(streams.merge(side, side)), () =>
            succeed("stream")
          ),
          flatMap(gate, () => then(turns(count), succeed("direct")))
        )
      })
    )
    expect(result).toEqual(Right("stream"))
  }
})

const hostClock = {
  sleep: () =>
    new Promise<void>((resolve) => setTimeout(() => resolve(unit), 30)),
}

test("an operation that ends at once does not hold back a timeout", async () => {
  let count = 0
  const forever: Step = async (environment, context) => {
    while (count < 5_000_000) {
      await hostStep(environment, context)
      count += 1
    }
    return unit
  }
  const result = await run(timeout(duration(30), forever), {
    clock: hostClock,
  })
  expect(count).toBeLessThan(5_000_000)
  expect(result).toEqual({ kind: "success", value: Nothing })
})

test("Fibers that repeat host operations still take turns", async () => {
  const order: string[] = []
  const branch =
    (name: string): Step =>
    async (environment, context) => {
      const until = performance.now() + 40
      while (performance.now() < until) {
        await hostStep(environment, context)
        if (order[order.length - 1] !== name) order.push(name)
      }
      return unit
    }
  await run(parallel([branch("a"), branch("b")]) as Step, {})
  expect(order.length).toBeGreaterThan(10)
})

type AnyEffect = Effect<unknown, unknown, unknown>

const created = async <Value>(effect: AnyEffect): Promise<Value> => {
  const result = await run(effect, {})
  if (result.kind !== "success") throw new Error("not created")
  return result.value as Value
}

const module = { load: async () => ({ tick: async (n: number) => n }) }
const tick = invokeForeignTask(module, "tick", "function", [1], ["int"], "int")

// Two Fibers that only ever wait for each other.
const exchanges: Record<string, () => Promise<[AnyEffect, AnyEffect]>> = {
  queue: async () => {
    const there = await created<queues.Queue<number>>(queues.bounded(1))
    const back = await created<queues.Queue<number>>(queues.bounded(1))
    return [
      flatMap(queues.offer(1, there), () => queues.take(back)),
      flatMap(queues.take(there), () => queues.offer(1, back)),
    ]
  },
  semaphore: async () => {
    const semaphore = await created<semaphores.Semaphore>(semaphores.make(1))
    const held = semaphores.withPermit(semaphore, async () => {
      await Promise.resolve()
      return unit
    })
    return [held, held]
  },
  deferred: async () => {
    const step: AnyEffect = async (environment, context) => {
      const gate = await deferreds.make<never, number>()(environment, context)
      const waiting = deferreds.awaitDeferred(gate)(environment, context)
      await deferreds.succeed(1, gate)(environment, context)
      return await waiting
    }
    return [step, step]
  },
  foreign: async () => [tick, tick],
  fork: async () => {
    const step = flatMap(fork(succeed(unit)), join) as AnyEffect
    return [step, step]
  },
  "step that never waits": async () => [succeed(unit), succeed(unit)],
}

// Each pass goes through the steps of an Effect, as a compiled program does.
const forever = (step: AnyEffect): AnyEffect =>
  flatMap(step, () => forever(step))

for (const [name, make] of Object.entries(exchanges)) {
  test(`waits on a ${name} do not hold back a timeout`, async () => {
    const [left, right] = await make()
    const result = await run(
      timeout(duration(30), parallel([forever(left), forever(right)])),
      { clock: hostClock }
    )
    expect(result).toEqual({ kind: "success", value: Nothing })
  })
}

test("a cancelled exchange loses no value that a wait delivered", async () => {
  for (let round = 0; round < 10; round += 1) {
    const queue = await created<queues.Queue<number>>(queues.bounded(1))
    let sent = 0
    let taken = 0
    const send = flatMap(
      async (environment: unknown, context?: EffectContext) => {
        await queues.offer(sent, queue)(environment, context)
        sent += 1
      },
      () => succeed(unit)
    )
    const receive = flatMap(
      async (environment: unknown, context?: EffectContext) => {
        const value = await queues.take(queue)(environment, context)
        expect(value).toBe(taken)
        taken += 1
      },
      () => succeed(unit)
    )
    await run(
      timeout(duration(30), parallel([forever(send), forever(receive)])),
      { clock: hostClock }
    )
    const left = await created<number>(queues.size(queue))
    expect(taken + left).toBe(sent)
  }
})

const updates = (count: number): Step =>
  count === 0 ? succeed(unit) : flatMap(succeed(unit), () => updates(count - 1))
const expiresAtOnce = {
  sleep: () =>
    new Promise<void>((resolve) => setTimeout(() => resolve(unit), 0)),
}

test("a short body without a wait beats a timeout whatever ran before", async () => {
  for (const count of [500, 2_000]) {
    for (let round = 0; round < 40; round += 1) {
      const result = await run(timeout(duration(0), updates(count)), {
        clock: expiresAtOnce,
      })
      expect(result).toEqual({ kind: "success", value: Just(unit) })
    }
  }
})

test("a body that never waits is cut off after enough steps", async () => {
  const result = await run(timeout(duration(0), updates(5_000_000)), {
    clock: expiresAtOnce,
  })
  expect(result).toEqual({ kind: "success", value: Nothing })
})

test("a cancellation keeps what a foreign Task delivered", async () => {
  let delivered = 0
  const next = invokeForeignTask(
    { load: async () => ({ next: async (_: number) => ++delivered }) },
    "next",
    "function",
    [1],
    ["int"],
    "int"
  )
  for (let round = 0; round < 10; round += 1) {
    const before = delivered
    let taken = before
    const step = flatMap(next, (value) => {
      taken = value as number
      return succeed(unit)
    })
    await run(timeout(duration(15), forever(step)), { clock: hostClock })
    expect(delivered).toBeGreaterThan(before)
    expect(taken).toBe(delivered)
  }
})

const later: Effect<unknown, string, unknown> = yieldNow()
const failLater = (name: string, turns: number): typeof later =>
  turns === 0
    ? fail(name)
    : flatMap(yieldNow(), () => failLater(name, turns - 1))
const low = fail("low")
const high = fail("high")

// An inner race or parallel asks which of its Fibers end in the turn, and
// cancels the others, before it fails in that turn itself.
for (const [name, effect] of [
  ["parallel in parallel", parallel([parallel([later, low]), high])],
  ["parallel in race", race(parallel([later, low]), high)],
  ["race in parallel", parallel([race(later, low), high])],
  ["race in race in race", race(race(later, race(low, later)), high)],
  [
    "timeout around a race in parallel",
    parallel([
      parallel([later, timeout(duration(60_000), race(later, low))]),
      high,
    ]),
  ],
  [
    "a race that others overtake",
    parallel([failLater("high", 1), race(later, low)]),
  ],
  [
    "a parallel that answers together with the outer one",
    parallel([
      then(yielding, yielding),
      parallel([later, failLater("high", 2), low]),
      race(high, succeed(1)),
    ]),
  ],
  [
    "a parallel that an ended race overtakes",
    race(parallel([later, low, succeed(1)]), race(later, later)),
  ],
] as ReadonlyArray<readonly [string, typeof later]>) {
  test(`nested Fibers keep the failure of the earliest turn: ${name}`, async () => {
    expect(await successOf(effect as Effect<never, string, unknown>)).toEqual(
      Left("low")
    )
  })
}

test("a Fiber that fails in a later turn is not waited for", async () => {
  const effect = parallel([
    parallel([failLater("low", 3), succeed(1)]),
    race(later, high),
  ] as ReadonlyArray<typeof later>)
  expect(await successOf(effect as Effect<never, string, unknown>)).toEqual(
    Left("high")
  )
})

// The inner race is decided in the first turn, but cancels the slower Fiber
// first. That takes a timer, during which the release of the other one ends.
test("a release that ended while another Fiber was cancelled still counts", async () => {
  const releasing = ensuring(yieldNow(), fail("released"))
  const first = race(succeed(24), later)
  for (const inner of [race(first, releasing), race(releasing, first)]) {
    expect(
      await successOf(
        race(inner, succeed(67)) as Effect<never, string, unknown>
      )
    ).toEqual(Right(67))
  }
})

// Seeing the end of a cancelled Fiber takes a timer, which is no checkpoint.
test("a Fiber does not get ahead while another one cancels", async () => {
  const slower = then(yielding, then(yielding, succeed(1)))
  const nested = race(succeed(2), later)
  for (const work of [nested, race(nested, later), race(fail("low"), later)]) {
    const expected = await successOf(work as Effect<never, string, unknown>)
    expect(
      await successOf(
        race(slower, ensuring(yieldNow(), work)) as Effect<
          never,
          string,
          unknown
        >
      )
    ).toEqual(expected)
  }
})

test("Fibers that cancel without end do not hold back another one", async () => {
  let stopped = false
  const cancelling: Effect<unknown, string, unknown> = flatMap(
    race(succeed(1), later),
    () => (stopped ? succeed(1) : cancelling)
  )
  const stop: Effect<unknown, string, unknown> = async () => {
    stopped = true
    return 2
  }
  expect(
    await successOf(
      parallel([cancelling, then(yielding, stop)]) as Effect<
        never,
        string,
        unknown
      >
    )
  ).toMatchObject({ tag: "Right" })
})

// A Fiber that computes lets the host run between its steps, which is not the
// end of a cancellation.
test("a computing Fiber does not hold back one that yields", async () => {
  let stopped = false
  let rounds = 0
  const computing: Effect<unknown, string, unknown> = flatMap(
    succeed(1),
    () => {
      rounds += 1
      return stopped ? succeed(1) : computing
    }
  )
  const stop: Effect<unknown, string, unknown> = async () => {
    stopped = true
    return 2
  }
  let yields = stop
  for (let count = 0; count < 5; count += 1) yields = then(yielding, yields)
  const began = performance.now()
  await successOf(
    parallel([computing, yields]) as Effect<never, string, unknown>
  )
  expect(rounds).toBeGreaterThan(0)
  // Each yield waits for about 10 ms of computing, not for 64 times as much.
  expect(performance.now() - began).toBeLessThan(1500)
})
