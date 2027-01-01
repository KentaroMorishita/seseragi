// bun build runtime/ts/tests/sse-retention.mjs --target=node --outfile=/tmp/sse-retention.mjs
// node --expose-gc /tmp/sse-retention.mjs
import assert from "node:assert/strict"
import { fromUint8Array } from "../src/bytes"
import { run } from "../src/effect"
import * as http from "../src/http-client"
import { defaultDecodeLimit, events } from "../src/sse"
import { fromArray, fromPull, runCollect } from "../src/stream"

const head = http.ResponseStarted({
  version: http.Http1_1,
  status: http.status(200).value,
  headers: http.setHeader(
    "content-type",
    "text/event-stream",
    http.emptyHeaders
  ).value,
})
const chunk = (text) =>
  http.ResponseBodyChunk(fromUint8Array(new TextEncoder().encode(text)))
const padding = (mib) => `:${"x".repeat(65533)}\n\n`.repeat(mib * 16)
const collect = (source) =>
  run(runCollect(events(defaultDecodeLimit(), source)), undefined)

async function field(key, mib, copy) {
  const body = chunk(`${padding(mib)}${key}: abcdefghijklmnop\n\n`)
  const result = await collect(fromArray([head, body]))
  const value =
    key === "retry"
      ? result.error.value.value
      : key === "data"
        ? result.value[0].data
        : result.value[0][key].value
  assert.equal(value, "abcdefghijklmnop")
  return copy ? Buffer.from(value).toString() : value
}

async function memory() {
  for (let i = 0; i < 4; i++) {
    await new Promise((resolve) => setImmediate(resolve))
    globalThis.gc()
  }
  // V8 can store decoded strings outside the heap. Exclude the input buffers.
  const { heapUsed, external, arrayBuffers } = process.memoryUsage()
  return (heapUsed + external - arrayBuffers) / 2 ** 20
}

async function pending(mib, tail) {
  let step = 0
  let held
  const source = fromPull(() => ({
    close() {},
    async pull() {
      if (step++ === 0) return { done: false, value: head }
      if (step === 2) return { done: false, value: chunk(padding(mib) + tail) }
      held = await memory()
      return { done: true }
    },
  }))
  const base = await memory()
  assert.equal((await collect(source)).kind, "success")
  return held - base
}

for (const mib of [2, 8]) {
  for (const key of ["data", "event", "id", "retry"]) {
    await field(key, 1, false)
    globalThis.keep = await field(key, mib, false)
    const held = await memory()
    globalThis.keep = await field(key, mib, true)
    console.log(
      key,
      mib,
      (held - (await memory())).toFixed(2),
      "MiB above copy"
    )
  }
  const partial = await pending(mib, "data: abcdefghijklmnop")
  const complete = await pending(mib, ": abcdefghijklmnopxx\n\n")
  console.log(
    "pending",
    mib,
    (partial - complete).toFixed(2),
    "MiB above complete"
  )
}
