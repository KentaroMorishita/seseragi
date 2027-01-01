import { describe, expect, test } from "bun:test"
import { fromUint8Array, toUint8Array } from "../src/bytes"
import { fail, run, unit } from "../src/effect"
import {
  emptyHeaders,
  Http1_1,
  type HttpEvent,
  ResponseBodyChunk,
  ResponseStarted,
  setHeader,
  status,
} from "../src/http-client"
import {
  decodeLimit,
  defaultDecodeLimit,
  encode,
  event,
  events,
  SseEventTooLarge,
  SseInvalidUtf8,
  SseMalformedHttpEvents,
  SseMalformedId,
  SseMalformedRetry,
  type SseParseError,
  withEventName,
  withId,
  withRetryMillis,
} from "../src/sse"
import {
  concat,
  fromArray,
  fromEffect,
  runCollect,
  runForEach,
  type Stream,
} from "../src/stream"

const encoder = new TextEncoder()
const decoder = new TextDecoder()

function makeHead(
  code = 200,
  contentType = "text/event-stream; charset=utf-8"
): HttpEvent {
  const st = status(code)
  if (st.tag !== "Right") throw new Error("status")
  const hdrs = setHeader("content-type", contentType, emptyHeaders)
  if (hdrs.tag !== "Right") throw new Error("headers")
  return ResponseStarted(
    Object.freeze({
      version: Http1_1,
      status: st.value,
      headers: hdrs.value,
    })
  )
}

async function decodeChunks(chunks: Uint8Array[], limitBytes?: number) {
  const limit =
    limitBytes === undefined
      ? defaultDecodeLimit()
      : (() => {
          const r = decodeLimit(limitBytes)
          if (r.tag !== "Right") throw new Error("limit")
          return r.value
        })()
  const httpEvents: HttpEvent[] = [
    makeHead(),
    ...chunks.map((c) => ResponseBodyChunk(fromUint8Array(c))),
  ]
  return await run(runCollect(events(limit, fromArray(httpEvents))), undefined)
}

// The events that arrive, and the failure that ends them.
async function readEvents(
  source: Stream<unknown, unknown, HttpEvent>,
  limit = defaultDecodeLimit()
) {
  const seen: unknown[] = []
  const result = await run(
    runForEach(
      (value) => () => {
        seen.push(value)
        return unit
      },
      events(limit, source)
    ),
    undefined
  )
  if (result.kind !== "failure") throw new Error("the events did not fail")
  return { seen, error: result.error as unknown }
}

async function readUntilFailure(chunks: Uint8Array[], limitBytes: number) {
  const limit = decodeLimit(limitBytes)
  if (limit.tag !== "Right") throw new Error("limit")
  const { seen, error } = await readEvents(
    fromArray<unknown, unknown, HttpEvent>([
      makeHead(),
      ...chunks.map((chunk) => ResponseBodyChunk(fromUint8Array(chunk))),
    ]),
    limit.value
  )
  return [...seen, (error as { value: unknown }).value]
}

describe("std/http/sse", () => {
  test("encodes single-line and multi-line events with metadata", () => {
    expect(decoder.decode(toUint8Array(encode(event("hello"))))).toBe(
      "data: hello\n\n"
    )
    const e1 = withEventName("update", event("a\nb\r\nc\rd\n"))
    if (e1.tag !== "Right") throw new Error("e1")
    const e2 = withId("42", e1.value)
    if (e2.tag !== "Right") throw new Error("e2")
    const e3 = withRetryMillis(1500, e2.value)
    if (e3.tag !== "Right") throw new Error("e3")
    expect(decoder.decode(toUint8Array(encode(e3.value)))).toBe(
      "event: update\nid: 42\nretry: 1500\ndata: a\ndata: b\ndata: c\ndata: d\ndata: \n\n"
    )
  })

  test("decodes multiple events, comments, spaces, CRLF, and UTF-8 across chunk splits", async () => {
    const wire =
      ": comment\n" +
      "event: greeting\r\n" +
      "id: 1\r" +
      "retry: 2500\n" +
      "data:  leading-space\n" +
      "data: こんにちは🚀\r\n" +
      "\r\n" +
      "data\n" +
      "\n" +
      "data: incomplete-at-eof"
    const raw = encoder.encode(wire)

    // Whole chunk
    const whole = await decodeChunks([raw])
    expect(whole.kind).toBe("success")
    if (whole.kind !== "success") return
    expect(whole.value.length).toBe(2)
    expect(whole.value[0]?.data).toBe(" leading-space\nこんにちは🚀")
    expect(whole.value[0]?.event).toEqual({ tag: "Just", value: "greeting" })
    expect(whole.value[0]?.id).toEqual({ tag: "Just", value: "1" })
    expect(whole.value[0]?.retryMillis).toEqual({ tag: "Just", value: 2500 })
    expect(whole.value[1]?.data).toBe("")

    // Split into 2-byte chunks (splits CRLF and multi-byte UTF-8 sequences)
    const tiny: Uint8Array[] = []
    for (let i = 0; i < raw.length; i += 2) {
      tiny.push(raw.subarray(i, Math.min(i + 2, raw.length)))
    }
    const split = await decodeChunks(tiny)
    expect(split.kind).toBe("success")
    if (split.kind !== "success") return
    expect(split.value).toEqual(whole.value)
  })

  test("delivers a final blank CR line once, but discards an unfinished block", async () => {
    for (const chunks of [
      ["data: first\n\ndata: last\r\r"],
      ["data: first\n\ndata: last\r", "\r"],
    ]) {
      const result = await decodeChunks(chunks.map((s) => encoder.encode(s)))
      expect(result).toEqual({
        kind: "success",
        value: [event("first"), event("last")],
      })
    }
    expect(await decodeChunks([encoder.encode("data: unfinished\r")])).toEqual({
      kind: "success",
      value: [],
    })
  })

  test("enforces exact UTF-8 byte decode limit and rejects malformed id/retry", async () => {
    // "data: あ🚀\n\n" = 6 + 3 + 4 + 2 = 15 UTF-8 bytes
    const payload = encoder.encode("data: あ🚀\n\n")
    expect(payload.length).toBe(15)

    const ok = await decodeChunks([payload], 15)
    expect(ok.kind).toBe("success")

    const tooLarge = await decodeChunks([payload], 14)
    expect(tooLarge.kind).toBe("failure")
    if (tooLarge.kind === "failure") {
      expect(tooLarge.error).toEqual({
        tag: "Right",
        value: SseEventTooLarge(14),
      })
    }

    const badId = await decodeChunks([encoder.encode("id: a\0b\n\n")])
    expect(badId.kind).toBe("failure")
    if (badId.kind === "failure") {
      expect(badId.error).toEqual({ tag: "Right", value: SseMalformedId })
    }

    const badRetry = await decodeChunks([encoder.encode("retry: 12ms\n\n")])
    expect(badRetry.kind).toBe("failure")
    if (badRetry.kind === "failure") {
      expect(badRetry.error).toEqual({
        tag: "Right",
        value: SseMalformedRetry("12ms"),
      })
    }
  })

  test("preserves fields and retry errors after a large comment", async () => {
    const pad = `:${"x".repeat(65536)}\n\n`
    for (const length of [16, 256, 257]) {
      const value = `\uFEFF${"a".repeat(length - 3)}🙂`
      const fields = `event: ${value}\nid: ${value}\ndata: ${value}\r\n\r\n`
      const bytes = encoder.encode(`${pad}${fields}retry: ${value}\n\n`)
      const expected = [
        {
          data: value,
          event: { tag: "Just", value },
          id: { tag: "Just", value },
          retryMillis: { tag: "Nothing" },
        },
        SseMalformedRetry(value),
      ]
      const limit = 1 << 20
      expect(await readUntilFailure([bytes], limit)).toEqual(expected)
      const boundary = pad.length + 12
      expect(
        await readUntilFailure(
          [bytes.slice(0, boundary), bytes.slice(boundary)],
          limit
        )
      ).toEqual(expected)
    }
  })

  test("delivers the events before a failure however the chunks are split", async () => {
    const first = encoder.encode("\uFEFFdata: あ\r\r")
    const cases: [Uint8Array, SseParseError][] = [
      [encoder.encode("retry: x\n\n"), SseMalformedRetry("x")],
      [encoder.encode("id: a\0b\n\n"), SseMalformedId],
      [encoder.encode(`data: ${"x".repeat(40)}`), SseEventTooLarge(20)],
      [Uint8Array.of(0xe3, 0x81, 0x0a), SseInvalidUtf8],
      [Uint8Array.of(0xe3, 0x81), SseInvalidUtf8],
      [
        encoder.encode("retry: x\r\u{1F680}").slice(0, -1),
        SseMalformedRetry("x"),
      ],
    ]
    for (const [rest, error] of cases) {
      const bytes = Uint8Array.of(...first, ...rest)
      for (let size = 1; size <= bytes.length; size += 1) {
        const chunks: Uint8Array[] = []
        for (let at = 0; at < bytes.length; at += size) {
          chunks.push(bytes.slice(at, at + size))
        }
        expect(await readUntilFailure(chunks, 20)).toEqual([event("あ"), error])
      }
    }
  })

  test("reads a pending CR before a failure from outside the text", async () => {
    const chunk = (text: string) =>
      ResponseBodyChunk(fromUint8Array(encoder.encode(text)))
    const malformed = {
      tag: "Right",
      value: SseMalformedHttpEvents("response started twice"),
    }
    for (const [body, error, expected] of [
      ["data: a\n\n", malformed, [event("a")]],
      ["data: a\r\r", malformed, [event("a")]],
      ["data: a\r\r", { tag: "Left", value: "lost" }, [event("a")]],
      ["retry: x\r", malformed, []],
      ["retry: x\r", { tag: "Left", value: "lost" }, []],
    ] as const) {
      const head = fromArray<unknown, string, HttpEvent>([
        makeHead(),
        chunk(body),
      ])
      const last: Stream<unknown, string, HttpEvent> =
        error.tag === "Left"
          ? fromEffect(fail(error.value))
          : fromArray([makeHead()])
      expect(await readEvents(concat(last, head))).toEqual({
        seen: [...expected],
        error: body.startsWith("retry")
          ? { tag: "Right", value: SseMalformedRetry("x") }
          : error,
      })
    }
  })

  // Reading the line again for each chunk would exceed the test timeout.
  test("reads a long line in many chunks in linear time", async () => {
    const size = 16 * 1024 * 1024
    const body = encoder.encode(`data: ${"x".repeat(size)}\n\n`)
    const chunks: Uint8Array[] = []
    for (let start = 0; start < body.length; start += 1024) {
      chunks.push(body.subarray(start, start + 1024))
    }
    const result = await decodeChunks(chunks, 2 * size)
    if (result.kind !== "success") throw new Error("the events failed")
    expect(result.value.length).toBe(1)
    expect((result.value[0] as { data: string }).data.length).toBe(size)
  })

  test("counts a line held across chunks, and its CR, toward the limit", async () => {
    const read = (parts: string[], limit: number) =>
      decodeChunks(
        parts.map((part) => encoder.encode(part)),
        limit
      )
    const parts = ["da", "ta: 雪", ":a\r", "\n", "\r", "\n"]
    const size = encoder.encode(parts.join("")).length
    const complete = await read(parts, size)
    if (complete.kind !== "success") throw new Error("the events failed")
    expect(complete.value).toEqual([event("雪:a")])
    expect(await read(parts, size - 1)).toMatchObject({
      kind: "failure",
      error: { tag: "Right", value: SseEventTooLarge(size - 1) },
    })
  })

  test("handles large chunks of colon-free lines in linear time", async () => {
    const payload = encoder.encode(`${"x\n".repeat(50000)}data: ok\n\n`)
    const result = await decodeChunks([payload])
    expect(result.kind).toBe("success")
    if (result.kind !== "success") return
    expect(result.value.length).toBe(1)
    expect(result.value[0]?.data).toBe("ok")
  })
})
