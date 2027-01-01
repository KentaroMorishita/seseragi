import { type Bytes, toUint8Array } from "./bytes"
import { attempt, type Effect, type EffectContext, fail } from "./effect"
import {
  type Headers,
  type HttpEvent,
  headerValues,
  isSuccess,
  type Request,
  statusCode,
  withRequestHeader,
} from "./http-client"
import {
  type HttpHeader,
  type HttpServerResponse,
  streamResponse,
} from "./http-server"
import {
  fromPull,
  map,
  type PullStreamSource,
  type Stream,
  type StreamCursor,
} from "./stream"
import { type Either, Just, Left, type Maybe, Nothing, Right } from "./sum"
import { encodeUtf8 } from "./text"
import { copySubstring } from "./text-core"

declare const eventBrand: unique symbol
declare const decodeLimitBrand: unique symbol

export type Event = Readonly<{
  data: string
  event: Maybe<string>
  id: Maybe<string>
  retryMillis: Maybe<number>
  readonly [eventBrand]: true
}>

export type DecodeLimit = number & { readonly [decodeLimitBrand]: true }

export type SseBuildError =
  | Readonly<{ tag: "InvalidSseEventName"; value: string }>
  | Readonly<{ tag: "InvalidSseEventId"; value: string }>
  | Readonly<{ tag: "InvalidSseRetryMillis"; value: number }>
  | Readonly<{ tag: "InvalidSseComment"; value: string }>
  | Readonly<{ tag: "InvalidSseDecodeLimit"; value: number }>

export type SseParseError =
  | Readonly<{ tag: "SseUnexpectedStatus"; value: number }>
  | Readonly<{ tag: "SseInvalidContentType"; value: string }>
  | Readonly<{ tag: "SseInvalidUtf8" }>
  | Readonly<{ tag: "SseEventTooLarge"; value: number }>
  | Readonly<{ tag: "SseMalformedId" }>
  | Readonly<{ tag: "SseMalformedRetry"; value: string }>
  | Readonly<{ tag: "SseMalformedHttpEvents"; value: string }>

const DEFAULT_DECODE_LIMIT = 1024 * 1024

export function event(data: string): Event {
  return eventValue(data, Nothing, Nothing, Nothing)
}

export function withEventName(
  name: string,
  value: Event
): Either<SseBuildError, Event> {
  return containsLineBreak(name)
    ? Left(InvalidSseEventName(name))
    : Right(eventValue(value.data, Just(name), value.id, value.retryMillis))
}

export function withId(id: string, value: Event): Either<SseBuildError, Event> {
  return containsLineBreak(id) || id.includes("\0")
    ? Left(InvalidSseEventId(id))
    : Right(eventValue(value.data, value.event, Just(id), value.retryMillis))
}

export function withRetryMillis(
  retryMillis: number,
  value: Event
): Either<SseBuildError, Event> {
  return !Number.isSafeInteger(retryMillis) || retryMillis < 0
    ? Left(InvalidSseRetryMillis(retryMillis))
    : Right(eventValue(value.data, value.event, value.id, Just(retryMillis)))
}

export function eventData(value: Event): string {
  return value.data
}

export function eventName(value: Event): Maybe<string> {
  return value.event
}

export function eventId(value: Event): Maybe<string> {
  return value.id
}

export function eventRetryMillis(value: Event): Maybe<number> {
  return value.retryMillis
}

export function encode(value: Event): Bytes {
  let prefix = ""
  if (value.event.tag === "Just") prefix += `event: ${value.event.value}\n`
  if (value.id.tag === "Just") prefix += `id: ${value.id.value}\n`
  if (value.retryMillis.tag === "Just") {
    prefix += `retry: ${value.retryMillis.value}\n`
  }
  const data = value.data
  if (data.indexOf("\n") < 0 && data.indexOf("\r") < 0) {
    return encodeUtf8(`${prefix}data: ${data}\n\n`)
  }
  let out = prefix
  let start = 0
  const len = data.length
  for (let i = 0; i < len; i += 1) {
    const code = data.charCodeAt(i)
    if (code === 0x0a || code === 0x0d) {
      out += `data: ${data.slice(start, i)}\n`
      if (code === 0x0d && i + 1 < len && data.charCodeAt(i + 1) === 0x0a) {
        i += 1
      }
      start = i + 1
    }
  }
  out += `data: ${data.slice(start)}\n\n`
  return encodeUtf8(out)
}

/** Encodes an explicit comment frame for keepalive use. */
export function keepAlive(comment: string): Either<SseBuildError, Bytes> {
  return containsLineBreak(comment)
    ? Left(InvalidSseComment(comment))
    : Right(encodeUtf8(`: ${comment}\n\n`))
}

export function decodeLimit(bytes: number): Either<SseBuildError, DecodeLimit> {
  return Number.isSafeInteger(bytes) && bytes > 0
    ? Right(bytes as DecodeLimit)
    : Left(InvalidSseDecodeLimit(bytes))
}

export function defaultDecodeLimit(_unit?: undefined): DecodeLimit {
  return DEFAULT_DECODE_LIMIT as DecodeLimit
}

export function withLastEventId(
  id: string,
  request: Request
): Either<SseBuildError, Request> {
  if (containsLineBreak(id) || id.includes("\0")) {
    return Left(InvalidSseEventId(id))
  }
  const result = withRequestHeader("last-event-id", id, request)
  if (result.tag === "Left") {
    return Left(InvalidSseEventId(id))
  }
  return Right(result.value)
}

/**
 * Converts a cold HTTP exchange into a cold SSE event stream. Underlying HTTP
 * failures stay in Left, while wire/parser failures use Right. Normal remote
 * end remains normal Stream completion and cancellation remains cancellation.
 */
export function events<Environment, Failure>(
  limit: DecodeLimit,
  source: Stream<Environment, Failure, HttpEvent>
): Stream<Environment, Either<Failure, SseParseError>, Event> {
  return fromPull(async (environment, context) => {
    const opened = await attempt((() =>
      source.open(environment, context)) as Effect<
      Environment,
      Failure,
      StreamCursor<HttpEvent>
    >)(environment, context)
    if (opened.tag === "Left") {
      return await fail(Left(opened.value))(environment, context)
    }
    return eventSource(opened.value, limit, environment, context)
  })
}

/** Builds the canonical streaming SSE response without adding retry policy. */
export function response<Environment>(
  headers: ReadonlyArray<HttpHeader>,
  source: Stream<Environment, never, Event>
): Effect<Environment, never, HttpServerResponse> {
  const body = map(encode, source)
  return streamResponse(200, responseHeaders(headers), body)
}

export const InvalidSseEventName = (value: string): SseBuildError =>
  Object.freeze({ tag: "InvalidSseEventName", value })
export const InvalidSseEventId = (value: string): SseBuildError =>
  Object.freeze({ tag: "InvalidSseEventId", value })
export const InvalidSseRetryMillis = (value: number): SseBuildError =>
  Object.freeze({ tag: "InvalidSseRetryMillis", value })
export const InvalidSseComment = (value: string): SseBuildError =>
  Object.freeze({ tag: "InvalidSseComment", value })
export const InvalidSseDecodeLimit = (value: number): SseBuildError =>
  Object.freeze({ tag: "InvalidSseDecodeLimit", value })
export const SseUnexpectedStatus = (value: number): SseParseError =>
  Object.freeze({ tag: "SseUnexpectedStatus", value })
export const SseInvalidContentType = (value: string): SseParseError =>
  Object.freeze({ tag: "SseInvalidContentType", value })
export const SseInvalidUtf8: SseParseError = /* @__PURE__ */ Object.freeze({
  tag: "SseInvalidUtf8",
})
export const SseEventTooLarge = (value: number): SseParseError =>
  Object.freeze({ tag: "SseEventTooLarge", value })
export const SseMalformedId: SseParseError = /* @__PURE__ */ Object.freeze({
  tag: "SseMalformedId",
})
export const SseMalformedRetry = (value: string): SseParseError =>
  Object.freeze({ tag: "SseMalformedRetry", value })
export const SseMalformedHttpEvents = (value: string): SseParseError =>
  Object.freeze({ tag: "SseMalformedHttpEvents", value })

function eventValue(
  data: string,
  eventName: Maybe<string>,
  id: Maybe<string>,
  retryMillis: Maybe<number>
): Event {
  return Object.freeze({ data, event: eventName, id, retryMillis }) as Event
}

function eventSource<Environment, Failure>(
  source: StreamCursor<HttpEvent>,
  limit: DecodeLimit,
  environment: Environment,
  context: EffectContext
): PullStreamSource<Event> {
  const parser = new EventStreamParser(limit)
  let started = false
  let trailers = false
  let finished = false
  let failed: Either<Failure, SseParseError> | undefined
  return Object.freeze({
    async pull() {
      while (true) {
        const queued = parser.shift()
        if (queued !== undefined) {
          return { done: false as const, value: queued }
        }
        // The events that were complete before the failure came first.
        if (failed !== undefined) {
          return await fail(failed)(environment, context)
        }
        if (finished) return { done: true as const, value: undefined }
        const next = await attempt((() => source.next()) as Effect<
          Environment,
          Failure,
          IteratorResult<HttpEvent>
        >)(environment, context)
        if (next.tag === "Left") {
          const earlier = parser.flush()
          failed = earlier === undefined ? Left(next.value) : Right(earlier)
          continue
        }
        if (next.value.done) {
          const failure = parser.finish()
          if (failure !== undefined) {
            failed = Right(failure)
            continue
          }
          if (!started) {
            return await fail(
              Right(SseMalformedHttpEvents("response did not start"))
            )(environment, context)
          }
          // EOF can resolve a pending CR as a blank line and queue an event.
          finished = true
          continue
        }
        const httpEvent = next.value.value
        let failure: SseParseError | undefined
        switch (httpEvent.tag) {
          case "InformationalResponse":
            if (started) {
              failure = SseMalformedHttpEvents(
                "informational response followed final response"
              )
            }
            break
          case "ResponseStarted":
            if (started) {
              failure = SseMalformedHttpEvents("response started twice")
              break
            }
            started = true
            if (!isSuccess(httpEvent.value.status)) {
              failure = SseUnexpectedStatus(statusCode(httpEvent.value.status))
              break
            }
            failure = validateContentType(httpEvent.value.headers)
            break
          case "ResponseBodyChunk":
            if (!started || trailers) {
              failure = SseMalformedHttpEvents(
                !started
                  ? "body arrived before response head"
                  : "body arrived after trailers"
              )
              break
            }
            {
              const invalid = parser.push(toUint8Array(httpEvent.value))
              if (invalid !== undefined) failed = Right(invalid)
            }
            break
          case "ResponseTrailers":
            if (!started || trailers) {
              failure = SseMalformedHttpEvents("trailers are out of order")
            } else {
              trailers = true
            }
            break
        }
        if (failure !== undefined) failed = Right(parser.flush() ?? failure)
      }
    },
    close: source.close,
  })
}

function joined(partial: Uint8Array, chunk: Uint8Array): Uint8Array {
  if (partial.length === 0) return chunk
  const bytes = new Uint8Array(partial.length + chunk.length)
  bytes.set(partial)
  bytes.set(chunk, partial.length)
  return bytes
}

// The bytes at the end of valid UTF-8 that begin a longer sequence.
function incompleteEnd(partial: Uint8Array, chunk: Uint8Array): Uint8Array {
  const bytes = chunk.length < 3 ? joined(partial, chunk) : chunk
  for (let size = 1; size <= Math.min(3, bytes.length); size += 1) {
    const byte = bytes[bytes.length - size]!
    if (byte < 0x80) break
    if (byte >= 0xc0) {
      const length = byte >= 0xf0 ? 4 : byte >= 0xe0 ? 3 : 2
      if (size < length) return bytes.slice(bytes.length - size)
      break
    }
  }
  return new Uint8Array(0)
}

// The text before the first invalid UTF-8 sequence.
function validPrefix(partial: Uint8Array, chunk: Uint8Array): string {
  const bytes = joined(partial, chunk)
  const decode = (length: number): string | undefined => {
    try {
      return new TextDecoder("utf-8", {
        fatal: true,
        ignoreBOM: true,
      }).decode(bytes.subarray(0, length), { stream: true })
    } catch {
      return undefined
    }
  }
  let valid = 0
  let invalid = bytes.length
  while (valid + 1 < invalid) {
    const middle = Math.floor((valid + invalid) / 2)
    if (decode(middle) === undefined) invalid = middle
    else valid = middle
  }
  return decode(valid) ?? ""
}

class EventStreamParser {
  readonly #decoder = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true })
  readonly #limit: number
  readonly #events: Event[] = []
  #eventHead = 0
  // The bytes of a UTF-8 sequence that the next chunk completes.
  #partial: Uint8Array = new Uint8Array(0)
  #atStart = true
  // The pieces of the line that no line ending has closed yet. Only new text is
  // scanned, so a long line costs the same in any number of chunks.
  #held: string[] = []
  #heldBytes = 0
  // Whether the text ends in a CR that an LF may still follow.
  #heldCr = false
  #blockSize = 0
  #data: string[] = []
  #event: Maybe<string> = Nothing
  #id: Maybe<string> = Nothing
  #retryMillis: Maybe<number> = Nothing
  #recognized = false

  constructor(limit: DecodeLimit) {
    this.#limit = limit
  }

  push(chunk: Uint8Array): SseParseError | undefined {
    let decoded: string
    try {
      decoded = this.#decoder.decode(chunk, { stream: true })
    } catch {
      const valid = validPrefix(this.#partial, chunk)
      return this.#drain(valid, true) ?? SseInvalidUtf8
    }
    this.#partial = incompleteEnd(this.#partial, chunk)
    return this.#drain(decoded, false)
  }

  finish(): SseParseError | undefined {
    let decoded: string
    try {
      decoded = this.#decoder.decode()
    } catch {
      return this.#drain("", true) ?? SseInvalidUtf8
    }
    // The wire contract follows EventSource framing: EOF is not a blank line,
    // so an incomplete final block is deliberately discarded.
    return this.#drain(decoded, true)
  }

  // Reads a pending CR as a line ending, before a failure from outside the
  // text. An incomplete final block is discarded.
  flush(): SseParseError | undefined {
    return this.#drain("", true)
  }

  shift(): Event | undefined {
    if (this.#eventHead >= this.#events.length) return undefined
    const item = this.#events[this.#eventHead]
    this.#eventHead += 1
    if (this.#eventHead >= this.#events.length) {
      this.#events.length = 0
      this.#eventHead = 0
    }
    return item
  }

  #drain(decoded: string, end: boolean): SseParseError | undefined {
    // A streaming decoder may drop two BOMs when the first spans chunks.
    // Strip exactly one, including when recovering the valid prefix of a failed decode.
    if (this.#atStart && decoded.length > 0) {
      this.#atStart = false
      if (decoded.charCodeAt(0) === 0xfeff) decoded = decoded.slice(1)
    }
    const text = this.#heldCr ? `\r${decoded}` : decoded
    this.#heldCr = false
    const len = text.length
    let cursor = 0

    while (cursor < len) {
      let lineEnd = -1
      let eolLen = 0
      let firstColon = -1
      for (let i = cursor; i < len; i += 1) {
        const ch = text.charCodeAt(i)
        if (ch === 0x0a) {
          lineEnd = i
          eolLen = 1
          break
        }
        if (ch === 0x0d) {
          if (i + 1 >= len && !end) break
          lineEnd = i
          eolLen = i + 1 < len && text.charCodeAt(i + 1) === 0x0a ? 2 : 1
          break
        }
        if (ch === 0x3a && firstColon < 0) {
          firstColon = i
        }
      }

      if (lineEnd < 0) {
        const bytes = utf8ByteLengthRange(text, cursor, len)
        if (this.#blockSize + this.#heldBytes + bytes > this.#limit) {
          return SseEventTooLarge(this.#limit)
        }
        this.#heldCr = text.charCodeAt(len - 1) === 0x0d
        const held = copySubstring(text, cursor, this.#heldCr ? len - 1 : len)
        if (held.length > 0) this.#held.push(held)
        this.#heldBytes += this.#heldCr ? bytes - 1 : bytes
        return undefined
      }

      const nextCursor = lineEnd + eolLen
      this.#blockSize +=
        this.#heldBytes + utf8ByteLengthRange(text, cursor, nextCursor)
      if (this.#blockSize > this.#limit) return SseEventTooLarge(this.#limit)
      let failure: SseParseError | undefined
      if (this.#held.length === 0) {
        failure = this.#line(text, cursor, lineEnd, firstColon)
      } else {
        this.#held.push(text.slice(cursor, lineEnd))
        const line = this.#held.join("")
        this.#held = []
        this.#heldBytes = 0
        failure = this.#line(line, 0, line.length, line.indexOf(":"))
      }
      cursor = nextCursor
      if (failure !== undefined) return failure
    }
    return undefined
  }

  #line(
    text: string,
    start: number,
    end: number,
    colon: number
  ): SseParseError | undefined {
    if (start === end) {
      if (this.#recognized) {
        const dataLen = this.#data.length
        const data =
          dataLen === 0
            ? ""
            : dataLen === 1
              ? (this.#data[0] as string)
              : this.#data.join("\n")
        this.#events.push(
          eventValue(data, this.#event, this.#id, this.#retryMillis)
        )
      }
      this.#blockSize = 0
      this.#data.length = 0
      this.#event = Nothing
      this.#id = Nothing
      this.#retryMillis = Nothing
      this.#recognized = false
      return undefined
    }
    if (colon === start) return undefined

    const nameEnd = colon < 0 ? end : colon
    const nameLen = nameEnd - start

    let valStart: number
    if (colon < 0) {
      valStart = end
    } else if (colon + 1 < end && text.charCodeAt(colon + 1) === 0x20) {
      valStart = colon + 2
    } else {
      valStart = colon + 1
    }

    if (
      nameLen === 4 &&
      text.charCodeAt(start) === 0x64 &&
      text.charCodeAt(start + 1) === 0x61 &&
      text.charCodeAt(start + 2) === 0x74 &&
      text.charCodeAt(start + 3) === 0x61
    ) {
      // "data"
      this.#recognized = true
      this.#data.push(copySubstring(text, valStart, end))
      return undefined
    }

    if (
      nameLen === 5 &&
      text.charCodeAt(start) === 0x65 &&
      text.charCodeAt(start + 1) === 0x76 &&
      text.charCodeAt(start + 2) === 0x65 &&
      text.charCodeAt(start + 3) === 0x6e &&
      text.charCodeAt(start + 4) === 0x74
    ) {
      // "event"
      this.#recognized = true
      this.#event = Just(copySubstring(text, valStart, end))
      return undefined
    }

    if (
      nameLen === 2 &&
      text.charCodeAt(start) === 0x69 &&
      text.charCodeAt(start + 1) === 0x64
    ) {
      // "id"
      const value = copySubstring(text, valStart, end)
      if (value.indexOf("\0") >= 0) return SseMalformedId
      this.#recognized = true
      this.#id = Just(value)
      return undefined
    }

    if (
      nameLen === 5 &&
      text.charCodeAt(start) === 0x72 &&
      text.charCodeAt(start + 1) === 0x65 &&
      text.charCodeAt(start + 2) === 0x74 &&
      text.charCodeAt(start + 3) === 0x72 &&
      text.charCodeAt(start + 4) === 0x79
    ) {
      // "retry"
      const value = valStart >= end ? "" : text.slice(valStart, end)
      const retryMillis = isAsciiDigits(value) ? Number(value) : NaN
      if (!Number.isSafeInteger(retryMillis)) {
        return SseMalformedRetry(copySubstring(text, valStart, end))
      }
      this.#recognized = true
      this.#retryMillis = Just(retryMillis)
      return undefined
    }

    return undefined
  }
}

function isAsciiDigits(value: string): boolean {
  const len = value.length
  if (len === 0) return false
  for (let i = 0; i < len; i += 1) {
    const code = value.charCodeAt(i)
    if (code < 0x30 || code > 0x39) return false
  }
  return true
}

function utf8ByteLengthRange(text: string, start: number, end: number): number {
  let bytes = 0
  for (let i = start; i < end; i += 1) {
    const code = text.charCodeAt(i)
    if (code <= 0x7f) {
      bytes += 1
    } else if (code <= 0x7ff) {
      bytes += 2
    } else if (code >= 0xd800 && code <= 0xdbff && i + 1 < end) {
      const next = text.charCodeAt(i + 1)
      if (next >= 0xdc00 && next <= 0xdfff) {
        bytes += 4
        i += 1
      } else {
        bytes += 3
      }
    } else {
      bytes += 3
    }
  }
  return bytes
}

function validateContentType(headers: Headers): SseParseError | undefined {
  const values = headerValues("content-type", headers)
  const value = values[0] ?? ""
  const mediaType = value.split(";", 1)[0]?.trim().toLowerCase()
  return values.length === 1 && mediaType === "text/event-stream"
    ? undefined
    : SseInvalidContentType(value)
}

function responseHeaders(
  headers: ReadonlyArray<HttpHeader>
): ReadonlyArray<HttpHeader> {
  let result = headers.slice()
  if (!hasHeader("content-type", result)) {
    result = [...result, { name: "content-type", value: "text/event-stream" }]
  }
  if (!hasHeader("cache-control", result)) {
    result = [...result, { name: "cache-control", value: "no-cache" }]
  }
  return Object.freeze(result.map((entry) => Object.freeze({ ...entry })))
}

function hasHeader(name: string, headers: ReadonlyArray<HttpHeader>): boolean {
  return headers.some((entry) => entry.name.toLowerCase() === name)
}

function containsLineBreak(value: string): boolean {
  return value.includes("\r") || value.includes("\n")
}
