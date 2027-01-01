import { type Bytes, fromUint8Array } from "./bytes"
import {
  awaitEffectValue,
  completeWait,
  type Effect,
  type EffectContext,
  isEffectCancellation,
  throwIfCancelled,
  type Unit,
} from "./effect"
import { MAX_INT } from "./int"
import {
  type ServiceOperation,
  type ServiceResult,
  serviceEffect,
  serviceFailure,
  serviceSuccess,
} from "./service"
import { deferredSignal, fromPull, type Stream } from "./stream"
import { type Either, Just, Left, type Maybe, Nothing, Right } from "./sum"

const readSizeBrand: unique symbol = Symbol("seseragi.stdin-read-size")
const lineLimitBrand: unique symbol = Symbol("seseragi.stdin-line-limit")

export const MAX_READ_SIZE = 1024 * 1024
export const MAX_LINE_LIMIT = 64 * 1024 * 1024
export const DEFAULT_READ_SIZE = 64 * 1024
export const DEFAULT_LINE_LIMIT = 1024 * 1024

export type ReadSize = Readonly<{
  readonly [readSizeBrand]: true
  readonly value: number
}>

export type LineLimit = Readonly<{
  readonly [lineLimitBrand]: true
  readonly value: number
}>

export type StdinConfigError =
  | Readonly<{ readonly tag: "NonPositiveReadSize"; readonly value: number }>
  | Readonly<{ readonly tag: "ReadSizeTooLarge"; readonly value: number }>
  | Readonly<{ readonly tag: "NonPositiveLineLimit"; readonly value: number }>
  | Readonly<{ readonly tag: "LineLimitTooLarge"; readonly value: number }>

export const NonPositiveReadSize = (value: number): StdinConfigError => ({
  tag: "NonPositiveReadSize",
  value,
})

export const ReadSizeTooLarge = (value: number): StdinConfigError => ({
  tag: "ReadSizeTooLarge",
  value,
})

export const NonPositiveLineLimit = (value: number): StdinConfigError => ({
  tag: "NonPositiveLineLimit",
  value,
})

export const LineLimitTooLarge = (value: number): StdinConfigError => ({
  tag: "LineLimitTooLarge",
  value,
})

export type StdinUnavailable = Readonly<{
  readonly tag: "StdinUnavailable"
}>

export type StdinReadFailure = Readonly<{
  readonly tag: "StdinReadFailure"
}>

export type ConcurrentStdinRead = Readonly<{
  readonly tag: "ConcurrentStdinRead"
}>

export type InvalidStdinUtf8 = Readonly<{
  readonly tag: "InvalidStdinUtf8"
  readonly value: Readonly<{ readonly offset: number }>
}>

export type StdinLineTooLong = Readonly<{
  readonly tag: "StdinLineTooLong"
  readonly value: Readonly<{ readonly limitBytes: number }>
}>

export type StdinPositionOverflow = Readonly<{
  readonly tag: "StdinPositionOverflow"
}>

export type StdinError =
  | StdinUnavailable
  | StdinReadFailure
  | ConcurrentStdinRead
  | InvalidStdinUtf8
  | StdinLineTooLong
  | StdinPositionOverflow

export const StdinUnavailable: StdinUnavailable = /* @__PURE__ */ Object.freeze(
  {
    tag: "StdinUnavailable",
  }
)

export const StdinReadFailure: StdinReadFailure = /* @__PURE__ */ Object.freeze(
  {
    tag: "StdinReadFailure",
  }
)

export const ConcurrentStdinRead: ConcurrentStdinRead =
  /* @__PURE__ */ Object.freeze({
    tag: "ConcurrentStdinRead",
  })

export const InvalidStdinUtf8 = (
  value: Readonly<{ readonly offset: number }>
): InvalidStdinUtf8 => ({ tag: "InvalidStdinUtf8", value })

export const StdinLineTooLong = (
  value: Readonly<{ readonly limitBytes: number }>
): StdinLineTooLong => ({ tag: "StdinLineTooLong", value })

export const StdinPositionOverflow: StdinPositionOverflow =
  /* @__PURE__ */ Object.freeze({
    tag: "StdinPositionOverflow",
  })

export type Stdin = Readonly<{
  readChunk: (
    size: ReadSize,
    context: EffectContext
  ) => ServiceOperation<StdinError, Maybe<Bytes>>
  readLine: (
    limit: LineLimit,
    context: EffectContext
  ) => ServiceOperation<StdinError, Maybe<string>>
}>

export type StdinEnvironment = Readonly<{
  readonly stdin: Stdin
}>

export type StdinByteSource = Readonly<{
  read: (
    size: number,
    context: EffectContext
  ) => ServiceOperation<StdinError, Maybe<Uint8Array>>
}>

export type ByteStdinOptions = Readonly<{
  readonly initialOffset?: number
}>

export function readSize(bytes: number): Either<StdinConfigError, ReadSize> {
  if (!Number.isSafeInteger(bytes) || bytes <= 0) {
    return Left(NonPositiveReadSize(bytes))
  }
  if (bytes > MAX_READ_SIZE) return Left(ReadSizeTooLarge(bytes))
  return Right(Object.freeze({ [readSizeBrand]: true as const, value: bytes }))
}

export function lineLimit(bytes: number): Either<StdinConfigError, LineLimit> {
  if (!Number.isSafeInteger(bytes) || bytes <= 0) {
    return Left(NonPositiveLineLimit(bytes))
  }
  if (bytes > MAX_LINE_LIMIT) return Left(LineLimitTooLarge(bytes))
  return Right(Object.freeze({ [lineLimitBrand]: true as const, value: bytes }))
}

export function defaultReadSize(_unit?: Unit): ReadSize {
  return Object.freeze({
    [readSizeBrand]: true as const,
    value: DEFAULT_READ_SIZE,
  })
}

export function defaultLineLimit(_unit?: Unit): LineLimit {
  return Object.freeze({
    [lineLimitBrand]: true as const,
    value: DEFAULT_LINE_LIMIT,
  })
}

export function readChunk(
  size: ReadSize
): Effect<StdinEnvironment, StdinError, Maybe<Bytes>> {
  return serviceEffect((environment: StdinEnvironment, context) =>
    environment.stdin.readChunk(size, context)
  )
}

/** Reads one default-limited line from the supplied Stdin service. */
export function readLine(
  _unit?: Unit
): Effect<StdinEnvironment, StdinError, Maybe<string>> {
  return readLineWith(defaultLineLimit())
}

export function readLineWith(
  limit: LineLimit
): Effect<StdinEnvironment, StdinError, Maybe<string>> {
  return serviceEffect((environment: StdinEnvironment, context) =>
    environment.stdin.readLine(limit, context)
  )
}

export function lines(
  limit: LineLimit
): Stream<StdinEnvironment, StdinError, string> {
  return fromPull<StdinEnvironment, StdinError, string>(
    async (environment, context) => ({
      async pull() {
        const value = await readLineWith(limit)(environment, context)
        if (value.tag === "Nothing") {
          return { done: true, value: undefined }
        }
        return { done: false, value: value.value }
      },
      close() {
        // A terminal owns only its active read lease, never the shared cursor.
      },
    })
  )
}

/** Builds the canonical shared cursor over a host-owned byte source. */
export function createByteStdin(
  source: StdinByteSource,
  options: ByteStdinOptions = {}
): Stdin {
  let buffered: Uint8Array = new Uint8Array()
  let offset = options.initialOffset ?? 0
  if (!Number.isSafeInteger(offset) || offset < 0) {
    throw new RangeError(
      "stdin initialOffset must be a non-negative safe integer"
    )
  }
  let eof = false
  let active: { signal: AbortSignal; done: Promise<void> } | undefined
  // A cancelled reader can leave one outstanding request for its successor.
  type Reply = ServiceResult<StdinError, Maybe<Uint8Array>>
  let pending: { signal: AbortSignal; reply: Promise<Reply> } | undefined
  let overflow = false

  const consume = (count: number): StdinPositionOverflow | undefined => {
    if (offset > MAX_INT - count) {
      overflow = true
      buffered = new Uint8Array()
      return StdinPositionOverflow
    }
    offset += count
    buffered = buffered.subarray(count)
    return undefined
  }

  const fill = async (
    size: number,
    context: EffectContext
  ): Promise<Reply | undefined> => {
    if (buffered.length > 0 || eof) return undefined
    while (true) {
      pending ??= {
        signal: context.signal,
        reply: Promise.resolve(source.read(size, context)),
      }
      const request = pending
      try {
        return await awaitEffectValue(request.reply, context)
      } catch (error) {
        // Leave the host request in place if only this wait was cancelled.
        throwIfCancelled(context)
        pending = undefined
        if (!request.signal.aborted || !isEffectCancellation(error)) throw error
        // The host honoured the previous reader's cancellation. Ask again.
      }
    }
  }

  // There must be no await between accepting a reply and consuming bytes.
  const accept = (reply: Reply | undefined, context: EffectContext) => {
    throwIfCancelled(context)
    if (reply === undefined) return undefined
    pending = undefined
    if (reply.kind === "failure") return reply
    if (reply.value.tag === "Nothing") {
      eof = true
      return undefined
    }
    const chunk = reply.value.value
    if (chunk.length === 0)
      throw new TypeError("stdin byte source returned an empty chunk")
    buffered = new Uint8Array(chunk)
    return undefined
  }

  const withLease = async <Value>(
    context: EffectContext,
    operation: () => Promise<ServiceResult<StdinError, Value>>
  ): Promise<ServiceResult<StdinError, Value>> => {
    if (overflow) return serviceFailure(StdinPositionOverflow)
    const previous = active
    if (previous && !previous.signal.aborted)
      return serviceFailure(ConcurrentStdinRead)
    const done = deferredSignal()
    const lease = { signal: context.signal, done: done.promise }
    active = lease
    try {
      // Wait only for cursor cleanup, not for the cancelled host operation.
      if (previous) await previous.done
      throwIfCancelled(context)
      return await operation()
    } finally {
      if (active === lease) active = undefined
      done.resolve()
    }
  }

  return Object.freeze({
    readChunk(size, context) {
      return withLease<Maybe<Bytes>>(context, async () => {
        const error = accept(await fill(size.value, context), context)
        completeWait(context)
        if (error) return error
        if (eof) return serviceSuccess(Nothing)
        const count = Math.min(size.value, buffered.length)
        const value = fromUint8Array(buffered.subarray(0, count))
        const failure = consume(count)
        return failure === undefined
          ? serviceSuccess(Just(value))
          : serviceFailure(failure)
      })
    },
    readLine(limit, context) {
      return withLease<Maybe<string>>(context, async () => {
        const startOffset = offset
        const parts: Uint8Array[] = []
        let length = 0
        let terminated = false
        let tooLong = false

        while (true) {
          try {
            const error = accept(
              await fill(DEFAULT_READ_SIZE, context),
              context
            )
            if (error) {
              completeWait(context)
              return error
            }
          } catch (error) {
            // A partial line has no terminator yet. Its bytes precede any
            // outstanding reply. Discarded over-limit bytes cannot be replayed.
            if (context.signal.aborted && !tooLong && length > 0) {
              buffered = concatenate(parts, length)
              offset = startOffset
            }
            throw error
          }
          if (eof) break

          const newline = buffered.indexOf(0x0a)
          const count = newline < 0 ? buffered.length : newline + 1
          const segment = buffered.subarray(0, newline < 0 ? count : newline)
          if (!tooLong) {
            if (length + segment.length <= limit.value + 1) {
              parts.push(new Uint8Array(segment))
              length += segment.length
            } else {
              tooLong = true
              parts.length = 0
            }
          }
          const failure = consume(count)
          if (failure !== undefined) {
            completeWait(context)
            return serviceFailure(failure)
          }
          if (newline >= 0) {
            terminated = true
            break
          }
        }

        completeWait(context)
        if (!terminated && length === 0 && !tooLong) {
          return serviceSuccess(Nothing)
        }
        if (tooLong) {
          return serviceFailure(StdinLineTooLong({ limitBytes: limit.value }))
        }

        let bytes = concatenate(parts, length)
        if (terminated && bytes.at(-1) === 0x0d) {
          bytes = bytes.subarray(0, bytes.length - 1)
        }
        if (bytes.length > limit.value) {
          return serviceFailure(StdinLineTooLong({ limitBytes: limit.value }))
        }
        const invalid = invalidUtf8Offset(bytes)
        if (invalid !== undefined) {
          return serviceFailure(
            InvalidStdinUtf8({ offset: startOffset + invalid })
          )
        }
        return serviceSuccess(
          Just(
            new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(
              bytes
            )
          )
        )
      })
    },
  })
}

function concatenate(parts: readonly Uint8Array[], length: number): Uint8Array {
  if (parts.length === 1) return parts[0] as Uint8Array
  const result = new Uint8Array(length)
  let cursor = 0
  for (const part of parts) {
    result.set(part, cursor)
    cursor += part.length
  }
  return result
}

function invalidUtf8Offset(bytes: Uint8Array): number | undefined {
  let index = 0
  while (index < bytes.length) {
    const first = bytes[index] as number
    if (first <= 0x7f) {
      index += 1
      continue
    }
    const width =
      first >= 0xc2 && first <= 0xdf
        ? 2
        : first >= 0xe0 && first <= 0xef
          ? 3
          : first >= 0xf0 && first <= 0xf4
            ? 4
            : 0
    if (width === 0 || index + width > bytes.length) return index
    const second = bytes[index + 1] as number
    if (second < 0x80 || second > 0xbf) return index
    if (first === 0xe0 && second < 0xa0) return index
    if (first === 0xed && second > 0x9f) return index
    if (first === 0xf0 && second < 0x90) return index
    if (first === 0xf4 && second > 0x8f) return index
    for (let continuation = 2; continuation < width; continuation += 1) {
      const value = bytes[index + continuation] as number
      if (value < 0x80 || value > 0xbf) return index
    }
    index += width
  }
  return undefined
}
