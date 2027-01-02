import type { Bytes } from "./bytes"
import type { Unit } from "./effect"
import { type Body, streamBody } from "./http-client"
import { fromPull, type Stream, type StreamCursor, singleton } from "./stream"
import { type Either, Left, type Maybe, Right } from "./sum"

const MULTIPART = Symbol("seseragi.multipart")
const encoder = new TextEncoder()
const CRLF_BYTES = /* @__PURE__ */ new Uint8Array([13, 10]) as Bytes
const HEX_CHARS = "0123456789abcdef"
const MIME_TYPE_RE =
  // biome-ignore lint/suspicious/noControlCharactersInRegex: quoted values must reject control characters
  /^[!#$%&'*+.^_`|~0-9A-Za-z-]+\/[!#$%&'*+.^_`|~0-9A-Za-z-]+(?:[ \t]*;[ \t]*[!#$%&'*+.^_`|~0-9A-Za-z-]+=(?:[!#$%&'*+.^_`|~0-9A-Za-z-]+|"[^"\u0000-\u0008\u000a-\u001f\u007f]*"))*$/u
const TEXT_PLAIN_UTF8: Maybe<string> = /* @__PURE__ */ Object.freeze({
  tag: "Just" as const,
  value: "text/plain; charset=utf-8",
})
const NOTHING_STRING: Maybe<string> = /* @__PURE__ */ Object.freeze({
  tag: "Nothing" as const,
})

export type Multipart<Environment, Failure> = Readonly<{
  readonly [MULTIPART]: true
  readonly boundary: string
  readonly parts: AddedParts<Environment, Failure> | undefined
}>

// The last part and those before it, so that adding a part copies none of the
// others.
type AddedParts<Environment, Failure> = Readonly<{
  readonly before: AddedParts<Environment, Failure> | undefined
  readonly part: MultipartPart<Environment, Failure>
}>

export type MultipartBuildError =
  | Readonly<{
      readonly tag: "InvalidMultipartFieldName"
      readonly value: string
    }>
  | Readonly<{
      readonly tag: "InvalidMultipartFileName"
      readonly value: string
    }>
  | Readonly<{
      readonly tag: "InvalidMultipartMimeType"
      readonly value: string
    }>

type MultipartPart<Environment, Failure> = Readonly<{
  readonly name: string
  readonly filename: string | undefined
  readonly mimeType: string | undefined
  readonly body: Body<Environment, Failure>
}>

export const InvalidMultipartFieldName = (value: string): MultipartBuildError =>
  Object.freeze({ tag: "InvalidMultipartFieldName", value })

export const InvalidMultipartFileName = (value: string): MultipartBuildError =>
  Object.freeze({ tag: "InvalidMultipartFileName", value })

export const InvalidMultipartMimeType = (value: string): MultipartBuildError =>
  Object.freeze({ tag: "InvalidMultipartMimeType", value })

export function empty<Environment, Failure>(
  _unit: Unit
): Multipart<Environment, Failure> {
  return multipartValue(randomBoundary(), undefined)
}

export function appendText<Environment, Failure>(
  name: string,
  value: string,
  multipart: Multipart<Environment, Failure>
): Either<MultipartBuildError, Multipart<Environment, Failure>> {
  return appendBytes(
    name,
    NOTHING_STRING,
    TEXT_PLAIN_UTF8,
    encoder.encode(value) as Bytes,
    multipart
  )
}

export function appendBytes<Environment, Failure>(
  name: string,
  filename: Maybe<string>,
  mimeType: Maybe<string>,
  content: Bytes,
  multipart: Multipart<Environment, Failure>
): Either<MultipartBuildError, Multipart<Environment, Failure>> {
  return appendBody(
    name,
    filename,
    mimeType,
    streamBody(singleton(content) as Stream<Environment, Failure, Bytes>),
    multipart
  )
}

export function appendBody<Environment, Failure>(
  name: string,
  filename: Maybe<string>,
  mimeType: Maybe<string>,
  content: Body<Environment, Failure>,
  multipart: Multipart<Environment, Failure>
): Either<MultipartBuildError, Multipart<Environment, Failure>> {
  const nameFailure = validateDispositionValue(name, InvalidMultipartFieldName)
  if (nameFailure !== undefined) return Left(nameFailure)
  const resolvedFilename = maybeValue(filename)
  if (resolvedFilename !== undefined) {
    const filenameFailure = validateDispositionValue(
      resolvedFilename,
      InvalidMultipartFileName
    )
    if (filenameFailure !== undefined) return Left(filenameFailure)
  }
  const resolvedMime = maybeValue(mimeType)
  if (resolvedMime !== undefined && !validMimeType(resolvedMime)) {
    return Left(InvalidMultipartMimeType(resolvedMime))
  }
  const part = Object.freeze({
    name,
    filename: resolvedFilename,
    mimeType: resolvedMime,
    body: content,
  })
  return Right(
    multipartValue(
      multipart.boundary,
      Object.freeze({ before: multipart.parts, part })
    )
  )
}

export function contentType<Environment, Failure>(
  multipart: Multipart<Environment, Failure>
): string {
  return `multipart/form-data; boundary=${multipart.boundary}`
}

export function body<Environment, Failure>(
  multipart: Multipart<Environment, Failure>
): Body<Environment, Failure> {
  const content = fromPull<Environment, Failure, Bytes>(
    async (environment, context) => {
      const parts = partsInOrder(multipart)
      let index = 0
      let phase: "header" | "body" | "ending" | "final" = "header"
      let cursor: StreamCursor<Bytes> | undefined
      let closed = false
      const closeCursor = async (): Promise<void> => {
        const current = cursor
        cursor = undefined
        if (current !== undefined) await current.close()
      }
      const close = async (): Promise<void> => {
        if (closed) return
        closed = true
        await closeCursor()
      }
      return Object.freeze({
        async pull() {
          if (closed) return { done: true, value: undefined }
          while (true) {
            if (index >= parts.length) {
              if (phase === "final") {
                await close()
                return { done: true, value: undefined }
              }
              phase = "final"
              return item(bytes(`--${multipart.boundary}--\r\n`))
            }
            const part = parts[index] as MultipartPart<Environment, Failure>
            if (phase === "header") {
              phase = "body"
              const opened = await part.body.stream.open(environment, context)
              if (closed) {
                await opened.close()
                return { done: true, value: undefined }
              }
              cursor = opened
              return item(partHeader(multipart.boundary, part))
            }
            if (phase === "body") {
              const next = await (cursor as StreamCursor<Bytes>).next()
              if (closed) {
                await closeCursor()
                return { done: true, value: undefined }
              }
              if (!next.done) {
                if (next.value.length === 0) continue
                return item(next.value)
              }
              await closeCursor()
              phase = "ending"
            }
            if (phase === "ending") {
              index += 1
              phase = "header"
              return item(CRLF_BYTES)
            }
          }
        },
        close,
      })
    }
  )
  return streamBody(content)
}

function multipartValue<Environment, Failure>(
  boundary: string,
  parts: AddedParts<Environment, Failure> | undefined
): Multipart<Environment, Failure> {
  return Object.freeze({
    [MULTIPART]: true as const,
    boundary,
    parts,
  })
}

function partsInOrder<Environment, Failure>(
  multipart: Multipart<Environment, Failure>
): MultipartPart<Environment, Failure>[] {
  const parts: MultipartPart<Environment, Failure>[] = []
  for (let rest = multipart.parts; rest !== undefined; rest = rest.before) {
    parts.push(rest.part)
  }
  return parts.reverse()
}

function randomBoundary(): string {
  const random = new Uint8Array(18)
  globalThis.crypto.getRandomValues(random)
  let out = "seseragi-"
  for (let i = 0; i < 18; i += 1) {
    const byte = random[i] as number
    out += HEX_CHARS.charAt(byte >> 4) + HEX_CHARS.charAt(byte & 0x0f)
  }
  return out
}

function partHeader<Environment, Failure>(
  boundary: string,
  part: MultipartPart<Environment, Failure>
): Bytes {
  let disposition = `Content-Disposition: form-data; name="${quote(part.name)}"`
  if (part.filename !== undefined) {
    disposition += `; filename="${quote(part.filename)}"`
  }
  const mime =
    part.mimeType === undefined ? "" : `Content-Type: ${part.mimeType}\r\n`
  return bytes(`--${boundary}\r\n${disposition}\r\n${mime}\r\n`)
}

function validateDispositionValue(
  value: string,
  failure: (value: string) => MultipartBuildError
): MultipartBuildError | undefined {
  if (value.length === 0) return failure(value)
  for (let i = 0; i < value.length; i += 1) {
    const code = value.charCodeAt(i)
    if (code < 0x20 || code === 0x7f) return failure(value)
  }
  return undefined
}

function validMimeType(value: string): boolean {
  return MIME_TYPE_RE.test(value)
}

function quote(value: string): string {
  if (!value.includes("\\") && !value.includes('"')) return value
  return value.replaceAll("\\", "\\\\").replaceAll('"', '\\"')
}

function maybeValue<Value>(value: Maybe<Value>): Value | undefined {
  return value.tag === "Just" ? value.value : undefined
}

function bytes(value: string): Bytes {
  return encoder.encode(value) as Bytes
}

function item<Value>(value: Value): IteratorResult<Value> {
  return { done: false, value }
}
