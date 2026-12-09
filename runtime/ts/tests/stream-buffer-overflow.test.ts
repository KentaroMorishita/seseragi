import { expect, test } from "bun:test"
import { createEffectExecution, fail, run } from "../src/effect"
import * as streams from "../src/stream"
import { Left, Right } from "../src/sum"

function capacity(value: number): streams.BufferCapacity {
  const result = streams.bufferCapacity(value)
  if (result.tag !== "Right") throw new Error("capacity")
  return result.value
}

// Sends 1, waits until `taken` resolves, then sends 2 to 5 at once. `closed`
// resolves when the buffer closes the source.
function gatedSource() {
  let release = (): void => undefined
  const taken = new Promise<void>((resolve) => {
    release = resolve
  })
  let markClosed = (): void => undefined
  const closed = new Promise<void>((resolve) => {
    markClosed = resolve
  })
  const log: string[] = []
  const source = streams.fromPull<unknown, never, number>(() => {
    let next = 1
    return {
      pull: async () => {
        if (next === 2) await taken
        if (next > 5) return { done: true, value: undefined }
        return { done: false, value: next++ }
      },
      close: () => {
        log.push("closed")
        markClosed()
      },
    }
  })
  return { source, release, closed, log }
}

async function drain(cursor: streams.StreamCursor<number>): Promise<number[]> {
  const values: number[] = []
  while (true) {
    const result = await cursor.next()
    if (result.done) return values
    values.push(result.value)
  }
}

for (const [strategy, expected] of [
  [streams.DropOldest, [1, 4, 5]],
  [streams.DropLatest, [1, 2, 3]],
] as const) {
  test(`a full ${strategy.tag} buffer keeps ${expected}`, async () => {
    const { source, release, closed, log } = gatedSource()
    const context = createEffectExecution().context
    const cursor = await streams
      .bufferDropping(strategy, capacity(2), source)
      .open({}, context)
    const first = await cursor.next()
    expect(first).toEqual({ done: false, value: 1 })
    release()
    await closed
    expect([1, ...(await drain(cursor))]).toEqual([...expected])
    await cursor.close()
    expect(log).toEqual(["closed"])
  })
}

test("a full failing buffer discards its values and fails once", async () => {
  const { source, release, closed, log } = gatedSource()
  const context = createEffectExecution().context
  const cursor = await streams
    .bufferFailing(capacity(2), source)
    .open({}, context)
  expect(await cursor.next()).toEqual({ done: false, value: 1 })
  release()
  await closed
  await expect(cursor.next()).rejects.toMatchObject({
    error: Right(streams.BufferOverflow(2)),
  })
  await cursor.close()
  expect(log).toEqual(["closed"])
})

test("a failing buffer reports a source failure as Left", async () => {
  const source = streams.concat(
    streams.fromArray([1]),
    streams.fromEffect(fail("boom"))
  )
  const result = await run(
    streams.runCollect(streams.bufferFailing(capacity(4), source)),
    {}
  )
  expect(result).toEqual({ kind: "failure", error: Left("boom") })
})

test("a failing buffer reports a failure to open its source as Left", async () => {
  const source = streams.fromPull<unknown, string, number>(
    (environment, context) => fail("open failed")(environment, context)
  )
  const result = await run(
    streams.runCollect(streams.bufferFailing(capacity(2), source)),
    {}
  )
  expect(result).toEqual({ kind: "failure", error: Left("open failed") })
})

test("a dropping buffer over an endless source lets timers run", async () => {
  const source = streams.fromPull<unknown, never, number>(() => ({
    pull: async () => ({ done: false, value: 0 }),
    close: () => undefined,
  }))
  const cursor = await streams
    .bufferDropping(streams.DropOldest, capacity(2), source)
    .open({}, createEffectExecution().context)
  expect(await cursor.next()).toEqual({ done: false, value: 0 })
  // This timer only fires if filling the buffer yields to the event loop.
  await new Promise((resolve) => setTimeout(resolve, 0))
  await cursor.close()
})

test("closing a dropping buffer closes its source once", async () => {
  const { source, log } = gatedSource()
  const context = createEffectExecution().context
  const cursor = await streams
    .bufferDropping(streams.DropOldest, capacity(1), source)
    .open({}, context)
  expect(await cursor.next()).toEqual({ done: false, value: 1 })
  await cursor.close()
  expect(log).toEqual(["closed"])
})
