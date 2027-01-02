import { expect, test } from "bun:test"
import { type Bytes, fromUint8Array } from "../src/bytes"
import { createEffectExecution } from "../src/effect"
import { streamBody } from "../src/http-client"
import { appendBody, body, empty } from "../src/multipart"
import type { Stream, StreamCursor } from "../src/stream"

test("closes part stream cursor when cancelled while opening", async () => {
  let closeCount = 0
  let resolveOpen!: (cursor: StreamCursor<Bytes>) => void
  const openPromise = new Promise<StreamCursor<Bytes>>((resolve) => {
    resolveOpen = resolve
  })

  const partStream = Object.freeze({
    open: () => openPromise,
  }) as unknown as Stream<unknown, never, Bytes>

  const built = appendBody(
    "file",
    { tag: "Nothing" },
    { tag: "Nothing" },
    streamBody(partStream),
    empty(undefined)
  )
  expect(built.tag).toBe("Right")
  if (built.tag !== "Right") return

  const execution = createEffectExecution()
  const outer = await body(built.value).stream.open({}, execution.context)

  const pulling = outer.next()
  await Promise.resolve()
  await outer.close()

  resolveOpen({
    next: async () => ({ done: true, value: undefined }),
    close: async () => {
      closeCount += 1
    },
  })

  expect(await pulling).toEqual({ done: true, value: undefined })
  expect(closeCount).toBe(1)
})

test("returns done without emitting chunk when cancelled during part body read", async () => {
  let closeCount = 0
  let resolveNext!: (result: IteratorResult<Bytes>) => void
  const nextPromise = new Promise<IteratorResult<Bytes>>((resolve) => {
    resolveNext = resolve
  })

  const partStream = Object.freeze({
    open: async () => ({
      next: () => nextPromise,
      close: async () => {
        closeCount += 1
      },
    }),
  }) as unknown as Stream<unknown, never, Bytes>

  const built = appendBody(
    "file",
    { tag: "Nothing" },
    { tag: "Nothing" },
    streamBody(partStream),
    empty(undefined)
  )
  expect(built.tag).toBe("Right")
  if (built.tag !== "Right") return

  const execution = createEffectExecution()
  const outer = await body(built.value).stream.open({}, execution.context)

  const header = await outer.next()
  expect(header.done).toBe(false)

  const pulling = outer.next()
  await Promise.resolve()
  await outer.close()

  resolveNext({ done: false, value: fromUint8Array(new Uint8Array([1, 2, 3])) })

  expect(await pulling).toEqual({ done: true, value: undefined })
  expect(closeCount).toBe(1)
})
