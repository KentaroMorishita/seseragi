import { expect, test } from "bun:test"
import { fromArray } from "../src/list"
import { signals, User1 } from "../src/process"

test("signals pull settles when onCancel fires synchronously", async () => {
  const openContext = {
    signal: new AbortController().signal,
    cancelled: false,
    onCancel() {
      return () => undefined
    },
  }
  const syncCancelPullContext = {
    signal: new AbortController().signal,
    cancelled: false,
    onCancel(callback: () => void | Promise<void>) {
      void callback()
      return () => undefined
    },
  }

  const stream = signals(fromArray([User1]))
  const cursor = await stream.open({} as never, openContext)
  try {
    const outcome = await Promise.race([
      cursor.next(syncCancelPullContext),
      new Promise<"timeout">((resolve) =>
        setTimeout(() => resolve("timeout"), 50)
      ),
    ])
    expect(outcome).toEqual({ done: true, value: undefined })
  } finally {
    await cursor.close()
  }
})

test("signals close unregisters its cancellation listener", async () => {
  let registered = 0
  let unregistered = 0
  const openContext = {
    signal: new AbortController().signal,
    cancelled: false,
    onCancel() {
      registered += 1
      return () => {
        unregistered += 1
      }
    },
  }

  const stream = signals(fromArray([User1]))
  const cursor = await stream.open({} as never, openContext)
  expect(registered).toBe(1)
  expect(unregistered).toBe(0)
  await cursor.close()
  expect(unregistered).toBe(1)
  await cursor.close()
  expect(unregistered).toBe(1)
})
