import { deepStrictEqual } from "node:assert"
import { fromUint8Array } from "../src/bytes"
import { run, unit } from "../src/effect"
import {
  emptyHeaders,
  Http1_1,
  ResponseBodyChunk,
  ResponseStarted,
  setHeader,
  status,
} from "../src/http-client"
import {
  decodeLimit,
  type Event,
  events,
  SseEventTooLarge,
  SseInvalidUtf8,
  type SseParseError,
} from "../src/sse"
import { fromArray, runForEach, type Stream } from "../src/stream"
import { type Either, Right } from "../src/sum"

const ok = status(200)
const headers = setHeader("content-type", "text/event-stream", emptyHeaders)
if (ok.tag !== "Right" || headers.tag !== "Right")
  throw new Error("invalid SSE head")
const head = ResponseStarted({
  version: Http1_1,
  status: ok.value,
  headers: headers.value,
})

async function check(
  text: string,
  max: number,
  data: string[],
  error?: unknown,
  tail: number[] = []
) {
  const limit = decodeLimit(max)
  if (limit.tag !== "Right") throw new Error("invalid limit")
  const bytes = Uint8Array.from([...new TextEncoder().encode(text), ...tail])
  const splits = [[bytes], Array.from(bytes, (byte) => Uint8Array.of(byte))]
  for (let i = 0; i <= bytes.length; i++)
    splits.push([bytes.slice(0, i), bytes.slice(i)])
  for (const parts of splits) {
    const body = parts.map((part) => ResponseBodyChunk(fromUint8Array(part)))
    const stream: Stream<unknown, Either<never, SseParseError>, Event> = events(
      limit.value,
      fromArray([head, ...body])
    )
    const seen: string[] = []
    const result = await run(
      runForEach(
        (value: Event) => () => {
          seen.push(value.data)
          return unit
        },
        stream
      ),
      undefined
    )
    deepStrictEqual(
      {
        seen,
        kind: result.kind,
        error: result.kind === "failure" ? result.error : undefined,
      },
      { seen: data, kind: error === undefined ? "success" : "failure", error },
      `input ${JSON.stringify(text)}, chunk sizes ${parts.map((p) => p.length)}`
    )
  }
}

await check("\uFEFF\uFEFF", 1, [], Right(SseEventTooLarge(1)))
await check("\uFEFF\uFEFFdata:x\n\n", 64, [])
await check("\uFEFF\uFEFFdata:x\r\r", 8, [], Right(SseEventTooLarge(8)), [0xe2])
await check("\uFEFFdata:\uFEFFx\n\n", 64, ["\uFEFFx"])
await check(
  "\uFEFFdata:x\n\n\uFEFFdata:y\n\n",
  64,
  ["x"],
  Right(SseInvalidUtf8),
  [0xff]
)
