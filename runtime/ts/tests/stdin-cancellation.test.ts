import { expect, test } from "bun:test"
import { toInts } from "../src/bytes"
import {
  createEffectExecution,
  EffectCancellation,
  isEffectCancellation,
  run,
} from "../src/effect"
import {
  type ServiceResult,
  serviceFailure,
  serviceSuccess,
} from "../src/service"
import {
  ConcurrentStdinRead,
  createByteStdin,
  defaultReadSize,
  InvalidStdinUtf8,
  lineLimit,
  readChunk,
  readLine,
  readLineWith,
  readSize,
  type StdinError,
  StdinLineTooLong,
  StdinReadFailure,
} from "../src/stdin-service"
import { Just, type Maybe, Nothing } from "../src/sum"

const chunk = readChunk(defaultReadSize())
const bytes = (...values: number[]) =>
  serviceSuccess(Just(Uint8Array.from(values)))
const eof = serviceSuccess(Nothing)
function delayed() {
  type Reply = ServiceResult<StdinError, Maybe<Uint8Array>>
  let resolve!: (reply: Reply) => void
  let reject!: (error: unknown) => void
  const reply = new Promise<Reply>((yes, no) => {
    resolve = yes
    reject = no
  })
  let calls = 0
  const read = () => (++calls === 1 ? reply : eof)
  const stdin = createByteStdin({ read })
  return { stdin, read, resolve, reject, calls: () => calls }
}
async function cancelled(p: Promise<unknown>) {
  expect(await p.then(() => false, isEffectCancellation)).toBe(true)
}

for (const op of ["chunk", "line"]) {
  test(`${op}: a cancelled read leaves buffered and newly arrived bytes intact`, async () => {
    for (const buffered of [false, true]) {
      const env = delayed()
      if (buffered) {
        const first = run(readLine(), env)
        env.resolve(bytes(122, 10, 65, 10))
        expect(await first).toEqual({ kind: "success", value: Just("z") })
      }
      const ex = createEffectExecution()
      const reading = cancelled(
        op === "chunk"
          ? run(chunk, env, ex.context)
          : run(readLine(), env, ex.context)
      )
      if (buffered) await ex.cancel()
      else {
        env.resolve(bytes(65, 10))
        queueMicrotask(() => void ex.cancel())
      }
      await reading
      expect(await run(readLine(), env)).toEqual({
        kind: "success",
        value: Just("A"),
      })
      expect(await run(chunk, env)).toEqual({ kind: "success", value: Nothing })
    }
  })
}
test("a new reader takes over the outstanding request, without overlapping host reads", async () => {
  const env = delayed()
  for (let i = 0; i < 2; i++) {
    const ex = createEffectExecution()
    const reading = cancelled(run(readLine(), env, ex.context))
    expect(await run(chunk, env)).toEqual({
      kind: "failure",
      error: ConcurrentStdinRead,
    })
    await ex.cancel()
    await reading
  }
  const size = readSize(1)
  if (size.tag !== "Right") throw Error("size")
  const next = run(readChunk(size.value), env)
  expect(await run(chunk, env)).toEqual({
    kind: "failure",
    error: ConcurrentStdinRead,
  })
  expect(env.calls()).toBe(1)
  env.resolve(bytes(65, 66, 10))
  const result = await next
  if (result.kind !== "success" || result.value.tag !== "Just")
    throw Error("lost chunk")
  expect(toInts(result.value.value)).toEqual([65])
  expect(await run(readLine(), env)).toEqual({
    kind: "success",
    value: Just("B"),
  })
  expect(await run(chunk, env)).toEqual({ kind: "success", value: Nothing })
})
test("a late EOF or failure is delivered once, and a cancelled host request is retried", async () => {
  for (const mode of ["eof", "failure", "reject"]) {
    const env = delayed()
    const ex = createEffectExecution()
    const first = cancelled(run(chunk, env, ex.context))
    await ex.cancel()
    await first
    const next = run(readLine(), env)
    if (mode === "reject") env.reject(new EffectCancellation())
    else
      env.resolve(mode === "failure" ? serviceFailure(StdinReadFailure) : eof)
    expect(await next).toEqual(
      mode === "failure"
        ? { kind: "failure", error: StdinReadFailure }
        : { kind: "success", value: Nothing }
    )
    expect(await run(chunk, env)).toEqual({ kind: "success", value: Nothing })
    expect(env.calls()).toBe(mode === "eof" ? 1 : 2)
  }
})
test("cancelling a split line restores its prefix and absolute byte offset", async () => {
  let wake!: () => void
  const waiting = new Promise<void>((resolve) => {
    wake = resolve
  })
  const tail = delayed()
  let first = true
  const env = {
    stdin: createByteStdin({
      read() {
        if (first) {
          first = false
          return bytes(65, 10, 66, 67)
        }
        wake()
        return tail.read()
      },
    }),
  }
  expect(await run(readLine(), env)).toEqual({
    kind: "success",
    value: Just("A"),
  })
  const ex = createEffectExecution()
  const stop = cancelled(run(readLine(), env, ex.context))
  await waiting
  await ex.cancel()
  await stop
  tail.resolve(bytes(68, 10, 255, 10))
  expect(await run(readLine(), env)).toEqual({
    kind: "success",
    value: Just("BCD"),
  })
  expect(await run(readLine(), env)).toEqual({
    kind: "failure",
    error: InvalidStdinUtf8({ offset: 6 }),
  })
})

test("a completed line or its error wins cancellation after consumption", async () => {
  const limit = lineLimit(1)
  if (limit.tag !== "Right") throw Error("limit")
  for (const [input, expected] of [
    [[65, 10], { kind: "success", value: Just("A") }],
    [[255, 10], { kind: "failure", error: InvalidStdinUtf8({ offset: 0 }) }],
    [
      [65, 66, 10],
      { kind: "failure", error: StdinLineTooLong({ limitBytes: 1 }) },
    ],
  ] as const) {
    for (let depth = 0; depth <= 8; depth++) {
      const env = delayed()
      const ex = createEffectExecution()
      const read = run(readLineWith(limit.value), env, ex.context).catch(
        (error) => {
          if (!isEffectCancellation(error)) throw error
          return undefined
        }
      )
      env.resolve(bytes(...input))
      for (let step = 0; step < depth; step++) await Promise.resolve()
      const stop = ex.cancel()
      const delivered = await read
      await stop
      expect(delivered ?? (await run(readLineWith(limit.value), env))).toEqual(
        expected
      )
      expect(await run(chunk, env)).toEqual({ kind: "success", value: Nothing })
    }
  }
})

test("cancellation does not replay discarded over-limit bytes", async () => {
  const limit = lineLimit(1)
  if (limit.tag !== "Right") throw Error("limit")
  const tail = delayed()
  let first = true
  let wake!: () => void
  const waiting = new Promise<void>((resolve) => {
    wake = resolve
  })
  const env = {
    stdin: createByteStdin({
      read() {
        if (first) {
          first = false
          return bytes(65, 66, 67)
        }
        wake()
        return tail.read()
      },
    }),
  }
  const ex = createEffectExecution()
  const stop = cancelled(run(readLineWith(limit.value), env, ex.context))
  await waiting
  await ex.cancel()
  await stop
  tail.resolve(bytes(68, 10, 255, 10))
  expect(await run(readLine(), env)).toEqual({
    kind: "success",
    value: Just("D"),
  })
  expect(await run(readLine(), env)).toEqual({
    kind: "failure",
    error: InvalidStdinUtf8({ offset: 5 }),
  })
})
