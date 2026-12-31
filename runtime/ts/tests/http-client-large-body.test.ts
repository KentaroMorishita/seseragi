import { expect, spyOn, test } from "bun:test"
import { fromUint8Array } from "../src/bytes"
import { run } from "../src/effect"
import {
  bytesBody,
  exchange,
  type HttpClientRequestBody,
  parseUrl,
  post,
  request,
} from "../src/http-client"
import { runCollect } from "../src/stream"

test("a large body is sent in chunks and copied once", async () => {
  const chunkSize = 64 * 1024
  const content = new Uint8Array(chunkSize * 20 + 3).map((_, i) => i % 251)
  const url = parseUrl("http://127.0.0.1/")
  if (url.tag !== "Right") throw new Error("url")
  const sent: Uint8Array[] = []
  const httpClient = {
    exchange: (_head: unknown, body: HttpClientRequestBody) => ({
      async pull() {
        while (true) {
          const next = await body.pull()
          if (next.done) return { done: true, value: undefined }
          sent.push(next.value)
        }
      },
      async close() {},
    }),
  }
  const exchanged = exchange(
    bytesBody(fromUint8Array(content)),
    request(post, url.value)
  )
  const slice = spyOn(Uint8Array.prototype, "slice")
  let copied = 0
  try {
    await run(runCollect(exchanged), { httpClient } as never)
    for (const result of slice.mock.results) {
      copied += (result.value as Uint8Array).length
    }
  } finally {
    slice.mockRestore()
  }
  expect(sent.map((chunk) => chunk.length)).toEqual([
    ...Array(20).fill(chunkSize),
    3,
  ])
  expect(Buffer.concat(sent).equals(content)).toBe(true)
  expect(copied).toBe(content.length)
})
