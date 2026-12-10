import { expect, test } from "bun:test"
import { createEffectExecution, unit } from "../src/effect"
import { make, read, set, subscribe } from "../src/signal"
import * as streams from "../src/stream"

const tick = () => new Promise((resolve) => setTimeout(resolve, 0))

function capacity(value: number): streams.BufferCapacity {
  const result = streams.bufferCapacity(value)
  if (result.tag !== "Right") throw new Error("capacity")
  return result.value
}

async function open<Value>(stream: streams.Stream<unknown, never, Value>) {
  return stream.open({}, createEffectExecution().context)
}

test("a full buffered stream makes the transaction wait until a pull", async () => {
  const source = await make(0)({})
  const cursor = await open(
    streams.fromSignalBuffered(streams.EmitCurrent, capacity(1), source)
  )
  let committed = false
  const pending = Promise.resolve(set(1, source)({})).then(() => {
    committed = true
  })
  await tick()
  // The snapshot fills the buffer, so the observer of 1 waits.
  expect(committed).toBe(false)
  expect(await cursor.next()).toEqual({ done: false, value: 0 })
  await pending
  expect(await cursor.next()).toEqual({ done: false, value: 1 })
  await cursor.close()
})

test("closing the stream lets a waiting transaction finish and unsubscribes", async () => {
  const source = await make(0)({})
  const cursor = await open(
    streams.fromSignalBuffered(streams.EmitCurrent, capacity(1), source)
  )
  const pending = Promise.resolve(set(1, source)({}))
  await tick()
  await cursor.close()
  await pending
  await set(2, source)({})
  expect(await read(source)({})).toBe(2)
  expect(await cursor.next()).toEqual({ done: true, value: undefined })
})

test("a pull that waits for a change ends when the stream closes", async () => {
  const source = await make(0)({})
  const cursor = await open(
    streams.fromSignalLatest(streams.ChangesOnly, source)
  )
  const next = cursor.next()
  await tick()
  await cursor.close()
  expect(await next).toEqual({ done: true, value: undefined })
})

test("ChangesOnly skips the current value and keeps only the newest change", async () => {
  const source = await make(0)({})
  const cursor = await open(
    streams.fromSignalLatest(streams.ChangesOnly, source)
  )
  await set(1, source)({})
  await set(2, source)({})
  expect(await cursor.next()).toEqual({ done: false, value: 2 })
  await cursor.close()
})

test("runIntoSignal sets each value in its own transaction", async () => {
  const target = await make(0)({})
  const seen: number[] = []
  await subscribe(
    (value: number) => async () => {
      seen.push(value)
      return unit
    },
    target
  )({})
  await streams.runIntoSignal(target, streams.fromArray([1, 2, 3]))(
    {},
    createEffectExecution().context
  )
  expect(seen).toEqual([0, 1, 2, 3])
})

test("a change committed while the stream opens is not lost", async () => {
  const source = await make(0)({})
  const opening = open(streams.fromSignalLatest(streams.EmitCurrent, source))
  const setting = Promise.resolve(set(1, source)({}))
  const cursor = await opening
  await setting
  expect(await cursor.next()).toEqual({ done: false, value: 1 })
  await cursor.close()
})
