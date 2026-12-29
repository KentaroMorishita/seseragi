import { type Bytes, fromUint8Array, toUint8Array } from "./bytes"
import {
  attempt,
  type Effect,
  EffectCancellation,
  type EffectContext,
  fail,
  type Unit,
} from "./effect"
import type { ServiceResult } from "./service"
import { serviceEffect, serviceFailure, serviceSuccess } from "./service"
import {
  empty as emptyStream,
  fromPull,
  mapError as mapStreamError,
  type PullStreamSource,
  runForEach,
  type Stream,
  singleton as singletonStream,
} from "./stream"
import { type Either, Left, Right } from "./sum"

declare const methodBrand: unique symbol
declare const statusBrand: unique symbol
declare const headersBrand: unique symbol
declare const urlBrand: unique symbol
declare const requestBrand: unique symbol
declare const bodyLimitBrand: unique symbol
declare const bodyBrand: unique symbol

export type Method = string & { readonly [methodBrand]: true }
export type Status = number & { readonly [statusBrand]: true }
export type Headers = ReadonlyArray<HttpClientHeader> & {
  readonly [headersBrand]: true
}
export type HttpUrl = string & { readonly [urlBrand]: true }
export type Request = Readonly<{
  readonly method: Method
  readonly url: HttpUrl
  readonly headers: Headers
  readonly [requestBrand]: true
}>
export type HttpVersion =
  | Readonly<{ tag: "HttpVersionUnknown" }>
  | Readonly<{ tag: "Http1_0" }>
  | Readonly<{ tag: "Http1_1" }>
  | Readonly<{ tag: "Http2" }>
  | Readonly<{ tag: "Http3" }>
export type ResponseHead = Readonly<{
  version: HttpVersion
  status: Status
  headers: Headers
}>
export type Response = Readonly<{
  head: ResponseHead
  body: Bytes
  trailers: Headers
}>
export type HttpEvent =
  | Readonly<{ tag: "InformationalResponse"; value: ResponseHead }>
  | Readonly<{ tag: "ResponseStarted"; value: ResponseHead }>
  | Readonly<{ tag: "ResponseBodyChunk"; value: Bytes }>
  | Readonly<{ tag: "ResponseTrailers"; value: Headers }>
export type Body<Environment, Failure> = Readonly<{
  readonly [bodyBrand]: true
  readonly stream: Stream<Environment, Failure, Bytes>
  readonly knownLength?: number
}>
export type HttpBodyLimit = number & { readonly [bodyLimitBrand]: true }

export type InvalidHttpUrl = Readonly<{
  tag: "InvalidHttpUrl"
  value: Readonly<{ offset: number }>
}>
export type UnsupportedHttpScheme = Readonly<{
  tag: "UnsupportedHttpScheme"
  value: string
}>
export type HttpUrlContainsUserInfo = Readonly<{
  tag: "HttpUrlContainsUserInfo"
}>
export type HttpUrlContainsFragment = Readonly<{
  tag: "HttpUrlContainsFragment"
}>
export type InvalidHttpMethod = Readonly<{
  tag: "InvalidHttpMethod"
  value: string
}>
export type InvalidHeaderName = Readonly<{
  tag: "InvalidHeaderName"
  value: string
}>
export type InvalidHeaderValue = Readonly<{
  tag: "InvalidHeaderValue"
  value: Readonly<{ name: string; offset: number }>
}>
export type ManagedHttpHeader = Readonly<{
  tag: "ManagedHttpHeader"
  value: string
}>
export type InvalidHttpStatus = Readonly<{
  tag: "InvalidHttpStatus"
  value: number
}>
export type InvalidHttpBodyLimit = Readonly<{
  tag: "InvalidHttpBodyLimit"
  value: number
}>
export type HttpBuildError =
  | InvalidHttpUrl
  | UnsupportedHttpScheme
  | HttpUrlContainsUserInfo
  | HttpUrlContainsFragment
  | InvalidHttpMethod
  | InvalidHeaderName
  | InvalidHeaderValue
  | ManagedHttpHeader
  | InvalidHttpStatus
  | InvalidHttpBodyLimit

export type HttpDnsFailure = Readonly<{
  tag: "HttpDnsFailure"
  value: string
}>
export type HttpConnectionFailure = Readonly<{
  tag: "HttpConnectionFailure"
  value: string
}>
export type HttpTlsFailure = Readonly<{
  tag: "HttpTlsFailure"
  value: string
}>
export type HttpProtocolFailure = Readonly<{
  tag: "HttpProtocolFailure"
  value: string
}>
export type HttpRequestBodyFailure = Readonly<{
  tag: "HttpRequestBodyFailure"
  value: string
}>
export type HttpRequestLengthMismatch = Readonly<{
  tag: "HttpRequestLengthMismatch"
  value: Readonly<{ declared: number; actual: number }>
}>
export type HttpResponseBodyLimitExceeded = Readonly<{
  tag: "HttpResponseBodyLimitExceeded"
  value: Readonly<{ limitBytes: number }>
}>
export type HttpClientUnavailable = Readonly<{
  tag: "HttpClientUnavailable"
}>
export type HttpError =
  | HttpDnsFailure
  | HttpConnectionFailure
  | HttpTlsFailure
  | HttpProtocolFailure
  | HttpRequestBodyFailure
  | HttpRequestLengthMismatch
  | HttpResponseBodyLimitExceeded
  | HttpClientUnavailable

export type HttpClientHeader = Readonly<{ name: string; value: string }>
export type HttpClientRequest = Readonly<{
  method: string
  url: string
  headers: ReadonlyArray<HttpClientHeader>
  body: Uint8Array
}>
export type HttpClientResponse = Readonly<{
  status: number
  headers: ReadonlyArray<HttpClientHeader>
  body: Uint8Array
}>
export type HttpClientVersion =
  | "HttpVersionUnknown"
  | "Http1_0"
  | "Http1_1"
  | "Http2"
  | "Http3"
export type HttpClientResponseHead = Readonly<{
  version: HttpClientVersion
  status: number
  headers: ReadonlyArray<HttpClientHeader>
}>
export type HttpClientEvent =
  | Readonly<{ kind: "InformationalResponse"; head: HttpClientResponseHead }>
  | Readonly<{ kind: "ResponseStarted"; head: HttpClientResponseHead }>
  | Readonly<{ kind: "ResponseBodyChunk"; bytes: Uint8Array }>
  | Readonly<{
      kind: "ResponseTrailers"
      headers: ReadonlyArray<HttpClientHeader>
    }>
export type HttpClientRequestBody = Readonly<{
  pull: () => Promise<IteratorResult<Uint8Array>>
  cancel: () => Promise<void>
  knownLength?: number
}>
export type HttpClientError = HttpError
export type HttpClient = Readonly<{
  send: (
    request: HttpClientRequest,
    context: EffectContext
  ) => Promise<ServiceResult<HttpClientError, HttpClientResponse>>
  exchange: (
    request: Omit<HttpClientRequest, "body">,
    body: HttpClientRequestBody,
    context: EffectContext
  ) => PullStreamSource<HttpClientEvent>
}>
export type HttpClientEnvironment = Readonly<{ httpClient: HttpClient }>

const method = (value: string): Method => value as Method
const statusValue = (value: number): Status => value as Status
const urlValue = (value: string): HttpUrl => value as HttpUrl
const limitValue = (value: number): HttpBodyLimit => value as HttpBodyLimit

export const get: Method = method("GET")
export const head: Method = method("HEAD")
export const post: Method = method("POST")
export const put: Method = method("PUT")
export const patch: Method = method("PATCH")
export const delete_: Method = method("DELETE")
export { delete_ as delete }
export const options: Method = method("OPTIONS")
export const connect: Method = method("CONNECT")
export const trace: Method = method("TRACE")

export const HttpVersionUnknown: HttpVersion = /* @__PURE__ */ Object.freeze({
  tag: "HttpVersionUnknown",
})
export const Http1_0: HttpVersion = /* @__PURE__ */ Object.freeze({
  tag: "Http1_0",
})
export const Http1_1: HttpVersion = /* @__PURE__ */ Object.freeze({
  tag: "Http1_1",
})
export const Http2: HttpVersion = /* @__PURE__ */ Object.freeze({
  tag: "Http2",
})
export const Http3: HttpVersion = /* @__PURE__ */ Object.freeze({
  tag: "Http3",
})

export const InformationalResponse = (value: ResponseHead): HttpEvent =>
  Object.freeze({ tag: "InformationalResponse", value })
export const ResponseStarted = (value: ResponseHead): HttpEvent =>
  Object.freeze({ tag: "ResponseStarted", value })
export const ResponseBodyChunk = (value: Bytes): HttpEvent =>
  Object.freeze({ tag: "ResponseBodyChunk", value })
export const ResponseTrailers = (value: Headers): HttpEvent =>
  Object.freeze({ tag: "ResponseTrailers", value })

export const emptyHeaders: Headers = freezeHeaders([])
const defaultBodyLimitValue: HttpBodyLimit = limitValue(8 * 1024 * 1024)
const MAX_HTTP_CHUNK_BYTES = 64 * 1024
// An empty chunk that resolves immediately stays on the microtask queue.
// Pause after this many skips so the socket can read an early final response
// and cancel the body before the next pull.
const emptyRequestBodyYieldInterval = 128
const decodedResponseBodies = new WeakSet<object>()

/** Runtime-provider bridge marker; not part of std/http. */
export function shouldDecodeHttpClientResponse(attachment: unknown): boolean {
  return (
    typeof attachment === "object" &&
    attachment !== null &&
    decodedResponseBodies.has(attachment)
  )
}

const TOKEN_CHAR_TABLE = /* @__PURE__ */ (() => {
  const table = new Uint8Array(128)
  const chars =
    "!#$%&'*+-.^_`|~0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz"
  for (let index = 0; index < chars.length; index += 1) {
    table[chars.charCodeAt(index)] = 1
  }
  return table
})()

function isHttpToken(text: string): boolean {
  const length = text.length
  if (length === 0) return false
  for (let index = 0; index < length; index += 1) {
    const code = text.charCodeAt(index)
    if (code >= 128 || TOKEN_CHAR_TABLE[code] === 0) return false
  }
  return true
}

function isAsciiHexDigit(code: number): boolean {
  return (
    (code >= 0x30 && code <= 0x39) ||
    (code >= 0x41 && code <= 0x46) ||
    (code >= 0x61 && code <= 0x66)
  )
}

const managedHeaders = new Set([
  "connection",
  "proxy-connection",
  "keep-alive",
  "transfer-encoding",
  "upgrade",
  "te",
  "host",
])

export const InvalidHttpUrl = (value: {
  readonly offset: number
}): InvalidHttpUrl => Object.freeze({ tag: "InvalidHttpUrl", value })
export const UnsupportedHttpScheme = (value: string): UnsupportedHttpScheme =>
  Object.freeze({ tag: "UnsupportedHttpScheme", value })
export const HttpUrlContainsUserInfo: HttpUrlContainsUserInfo =
  /* @__PURE__ */ Object.freeze({
    tag: "HttpUrlContainsUserInfo",
  })
export const HttpUrlContainsFragment: HttpUrlContainsFragment =
  /* @__PURE__ */ Object.freeze({
    tag: "HttpUrlContainsFragment",
  })
export const InvalidHttpMethod = (value: string): InvalidHttpMethod =>
  Object.freeze({ tag: "InvalidHttpMethod", value })
export const InvalidHeaderName = (value: string): InvalidHeaderName =>
  Object.freeze({ tag: "InvalidHeaderName", value })
export const InvalidHeaderValue = (value: {
  readonly name: string
  readonly offset: number
}): InvalidHeaderValue => Object.freeze({ tag: "InvalidHeaderValue", value })
export const ManagedHttpHeader = (value: string): ManagedHttpHeader =>
  Object.freeze({ tag: "ManagedHttpHeader", value })
export const InvalidHttpStatus = (value: number): InvalidHttpStatus =>
  Object.freeze({ tag: "InvalidHttpStatus", value })
export const InvalidHttpBodyLimit = (value: number): InvalidHttpBodyLimit =>
  Object.freeze({ tag: "InvalidHttpBodyLimit", value })

export const HttpDnsFailure = (value: string): HttpDnsFailure =>
  Object.freeze({ tag: "HttpDnsFailure", value })
export const HttpConnectionFailure = (value: string): HttpConnectionFailure =>
  Object.freeze({ tag: "HttpConnectionFailure", value })
export const HttpTlsFailure = (value: string): HttpTlsFailure =>
  Object.freeze({ tag: "HttpTlsFailure", value })
export const HttpProtocolFailure = (value: string): HttpProtocolFailure =>
  Object.freeze({ tag: "HttpProtocolFailure", value })
export const HttpRequestBodyFailure = (value: string): HttpRequestBodyFailure =>
  Object.freeze({ tag: "HttpRequestBodyFailure", value })
export const HttpRequestLengthMismatch = (value: {
  readonly declared: number
  readonly actual: number
}): HttpRequestLengthMismatch =>
  Object.freeze({ tag: "HttpRequestLengthMismatch", value })
export const HttpResponseBodyLimitExceeded = (value: {
  readonly limitBytes: number
}): HttpResponseBodyLimitExceeded =>
  Object.freeze({ tag: "HttpResponseBodyLimitExceeded", value })
export const HttpClientUnavailable: HttpClientUnavailable =
  /* @__PURE__ */ Object.freeze({
    tag: "HttpClientUnavailable",
  })

const httpErrorTags: ReadonlySet<unknown> = /* @__PURE__ */ new globalThis.Set<
  HttpError["tag"]
>([
  "HttpDnsFailure",
  "HttpConnectionFailure",
  "HttpTlsFailure",
  "HttpProtocolFailure",
  "HttpRequestBodyFailure",
  "HttpRequestLengthMismatch",
  "HttpResponseBodyLimitExceeded",
  "HttpClientUnavailable",
])

/** Whether a client rejected with a failure and not with a defect. */
function isHttpError(cause: unknown): cause is HttpError {
  return (
    typeof cause === "object" &&
    cause !== null &&
    !(cause instanceof Error) &&
    "tag" in cause &&
    httpErrorTags.has(cause.tag)
  )
}

export function customMethod(text: string): Either<HttpBuildError, Method> {
  const length = text.length
  if (length === 0) return Left(InvalidHttpMethod(text))
  for (let index = 0; index < length; index += 1) {
    const code = text.charCodeAt(index)
    if (
      code >= 128 ||
      TOKEN_CHAR_TABLE[code] === 0 ||
      (code >= 0x61 && code <= 0x7a)
    ) {
      return Left(InvalidHttpMethod(text))
    }
  }
  return Right(method(text))
}

export function methodText(value: Method): string {
  return value
}

export function status(code: number): Either<HttpBuildError, Status> {
  return Number.isSafeInteger(code) && code >= 100 && code <= 999
    ? Right(statusValue(code))
    : Left(InvalidHttpStatus(code))
}

export function statusCode(value: Status): number {
  return value
}

export function isInformational(value: Status): boolean {
  return value >= 100 && value < 200
}

export function isSuccess(value: Status): boolean {
  return value >= 200 && value < 300
}

export function isRedirection(value: Status): boolean {
  return value >= 300 && value < 400
}

export function isClientError(value: Status): boolean {
  return value >= 400 && value < 500
}

export function isServerError(value: Status): boolean {
  return value >= 500 && value < 600
}

export function parseUrl(text: string): Either<HttpBuildError, HttpUrl> {
  const length = text.length
  for (let offset = 0; offset < length; offset += 1) {
    const code = text.charCodeAt(offset)
    if (code > 127) {
      return Left(InvalidHttpUrl({ offset }))
    }
    if (
      code === 0x25 &&
      (offset + 2 >= length ||
        !isAsciiHexDigit(text.charCodeAt(offset + 1)) ||
        !isAsciiHexDigit(text.charCodeAt(offset + 2)))
    ) {
      return Left(InvalidHttpUrl({ offset }))
    }
  }
  let parsed: URL
  try {
    parsed = new URL(text)
  } catch {
    return Left(InvalidHttpUrl({ offset: 0 }))
  }
  if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
    return Left(UnsupportedHttpScheme(parsed.protocol.slice(0, -1)))
  }
  if (parsed.username !== "" || parsed.password !== "" || hasUserInfo(text)) {
    return Left(HttpUrlContainsUserInfo)
  }
  // An empty fragment leaves `hash` empty but keeps the `#` in `href`. Any
  // other `#` in `href` is percent encoded.
  if (parsed.href.includes("#")) return Left(HttpUrlContainsFragment)
  return Right(urlValue(uppercasePercentEscapes(parsed.toString())))
}

// The WHATWG URL parser drops an empty user name and password, so a URL such
// as `http://@host/` or `http://:@host/` parses without credentials. The
// standard URL types reject any userinfo, empty or not, so this looks for the
// `@` in the authority of the text itself.
//
// `baseScheme` is the scheme of the base URL when the text is resolved
// against one. A reference without a scheme, or with the base's scheme, has an
// authority only after two slashes; `https:/@x` against an https base is the
// path `/@x`. A reference with another special scheme always has one.
export function hasUserInfo(text: string, baseScheme?: string): boolean {
  // The parser ignores tabs and newlines, and C0 controls and spaces at
  // either end.
  let start = 0
  let end = text.length
  while (start < end && text.charCodeAt(start) <= 0x20) start += 1
  while (end > start && text.charCodeAt(end - 1) <= 0x20) end -= 1
  const input = text.slice(start, end).replace(/[\t\n\r]/g, "")
  const scheme = /^([A-Za-z][A-Za-z0-9+.-]*):/.exec(input)
  let rest = scheme === null ? input : input.slice(scheme[0].length)
  const relative =
    scheme === null || scheme[1]!.toLowerCase() === baseScheme?.toLowerCase()
  if (relative && !/^[/\\]{2}/.test(rest)) return false
  rest = rest.replace(/^[/\\]*/, "")
  const authorityEnd = rest.search(/[/\\?#]/)
  const authority = authorityEnd < 0 ? rest : rest.slice(0, authorityEnd)
  return authority.includes("@")
}

export function renderUrl(value: HttpUrl): string {
  return value
}

export function appendHeader(
  name: string,
  value: string,
  headers: Headers
): Either<HttpBuildError, Headers> {
  const validated = validateHeaderNameAndValue(name, value)
  if (typeof validated !== "string") return Left(validated)
  const next = new Array<HttpClientHeader>(headers.length + 1)
  for (let index = 0; index < headers.length; index += 1) {
    next[index] = headers[index]!
  }
  next[headers.length] = Object.freeze({ name: validated, value })
  return Right(Object.freeze(next) as Headers)
}

export function setHeader(
  name: string,
  value: string,
  headers: Headers
): Either<HttpBuildError, Headers> {
  const validated = validateHeaderNameAndValue(name, value)
  if (typeof validated !== "string") return Left(validated)
  const entry = Object.freeze({ name: validated, value })
  const next: HttpClientHeader[] = []
  let replaced = false
  for (let index = 0; index < headers.length; index += 1) {
    const current = headers[index]!
    if (current.name === validated) {
      if (!replaced) {
        next.push(entry)
        replaced = true
      }
    } else {
      next.push(current)
    }
  }
  if (!replaced) next.push(entry)
  return Right(Object.freeze(next) as Headers)
}

export function removeHeader(name: string, headers: Headers): Headers {
  if (headers.length === 0 || !isHttpToken(name)) return headers
  const normalized = name.toLowerCase()
  let firstMatch = -1
  for (let index = 0; index < headers.length; index += 1) {
    if (headers[index]!.name === normalized) {
      firstMatch = index
      break
    }
  }
  if (firstMatch < 0) return headers
  const next: HttpClientHeader[] = new Array(firstMatch)
  for (let index = 0; index < firstMatch; index += 1) {
    next[index] = headers[index]!
  }
  for (let index = firstMatch + 1; index < headers.length; index += 1) {
    const current = headers[index]!
    if (current.name !== normalized) next.push(current)
  }
  return Object.freeze(next) as Headers
}

const EMPTY_STRINGS: ReadonlyArray<string> = /* @__PURE__ */ Object.freeze([])

export function headerValues(
  name: string,
  headers: Headers
): ReadonlyArray<string> {
  if (headers.length === 0 || !isHttpToken(name)) return EMPTY_STRINGS
  const normalized = name.toLowerCase()
  const values: string[] = []
  for (let index = 0; index < headers.length; index += 1) {
    const entry = headers[index]!
    if (entry.name === normalized) values.push(entry.value)
  }
  return values.length === 0 ? EMPTY_STRINGS : Object.freeze(values)
}

export function headerEntries(
  headers: Headers
): ReadonlyArray<readonly [string, string]> {
  return Object.freeze(
    headers.map((entry) => Object.freeze([entry.name, entry.value] as const))
  )
}

export function request(methodValue: Method, url: HttpUrl): Request {
  return Object.freeze({
    method: methodValue,
    url,
    headers: emptyHeaders,
  }) as Request
}

export function withRequestHeader(
  name: string,
  value: string,
  requestValue: Request
): Either<HttpBuildError, Request> {
  const result = appendHeader(name, value, requestValue.headers)
  return result.tag === "Left"
    ? result
    : Right(
        Object.freeze({
          method: requestValue.method,
          url: requestValue.url,
          headers: result.value,
        }) as Request
      )
}

export function withoutRequestHeader(
  name: string,
  requestValue: Request
): Request {
  return Object.freeze({
    method: requestValue.method,
    url: requestValue.url,
    headers: removeHeader(name, requestValue.headers),
  }) as Request
}

export function emptyBody<Environment, Failure>(
  _unit?: Unit
): Body<Environment, Failure> {
  return bodyValue(emptyStream() as Stream<Environment, Failure, Bytes>, 0)
}

export function bytesBody<Environment, Failure>(
  content: Bytes
): Body<Environment, Failure> {
  return bodyValue(
    singletonStream(fromUint8Array(toUint8Array(content))) as Stream<
      Environment,
      Failure,
      Bytes
    >,
    toUint8Array(content).length
  )
}

export function streamBody<Environment, Failure>(
  content: Stream<Environment, Failure, Bytes>
): Body<Environment, Failure> {
  return bodyValue(content)
}

export function exchange<Environment, Failure>(
  body: Body<Environment, Failure>,
  requestValue: Request
): Stream<
  Environment & HttpClientEnvironment,
  Either<Failure, HttpError>,
  HttpEvent
> {
  return exchangeImpl(body, requestValue, false)
}

function exchangeImpl<Environment, Failure>(
  body: Body<Environment, Failure>,
  requestValue: Request,
  decodeContent: boolean
): Stream<
  Environment & HttpClientEnvironment,
  Either<Failure, HttpError>,
  HttpEvent
> {
  return fromPull(async (environment, context) => {
    const openedBody = await attempt((() =>
      body.stream.open(environment, context)) as Effect<
      Environment,
      Failure,
      Awaited<ReturnType<typeof body.stream.open>>
    >)(environment, context)
    if (openedBody.tag === "Left") {
      return await fail(Left(openedBody.value))(environment, context)
    }
    const bodyCursor = openedBody.value
    const declaredLength = parseContentLength(requestValue.headers)
    if (typeof declaredLength !== "number" && declaredLength !== undefined) {
      await bodyCursor.close()
      return await fail(Right(declaredLength))(environment, context)
    }

    let pendingBody: Uint8Array<ArrayBufferLike> = new Uint8Array()
    let skippedEmpty = 0
    let sentBytes = 0
    let observation = 0
    let bodyFailure: Readonly<{ order: number; error: Failure }> | undefined
    let requestFailure:
      | Readonly<{ order: number; error: HttpError }>
      | undefined

    let bodyDefect: Readonly<{ cause: unknown }> | undefined
    let bodyStopped = false

    const observeBodyFailure = (error: Failure): void => {
      bodyFailure ??= { order: observation++, error }
    }
    const observeRequestFailure = (error: HttpError): void => {
      requestFailure ??= { order: observation++, error }
    }

    const requestBody: HttpClientRequestBody = Object.freeze({
      ...(body.knownLength === undefined
        ? {}
        : { knownLength: body.knownLength }),
      async pull() {
        if (pendingBody.length > 0) {
          const chunk = pendingBody.slice(0, MAX_HTTP_CHUNK_BYTES)
          pendingBody = pendingBody.slice(chunk.length)
          sentBytes += chunk.length
          return { done: false, value: chunk }
        }
        while (true) {
          let bodyResult: Either<Failure, IteratorResult<Bytes>>
          try {
            bodyResult = await attempt((() => bodyCursor.next()) as Effect<
              Environment,
              Failure,
              IteratorResult<Bytes>
            >)(environment, context)
          } catch (cause) {
            // The provider only sees a rejected pull, so a defect is kept to
            // end the exchange. A body cancelled from inside stays a failure,
            // and what a stopped body still raises does not matter.
            if (!bodyStopped && !(cause instanceof EffectCancellation)) {
              bodyDefect ??= { cause }
            }
            throw cause
          }
          if (bodyResult.tag === "Left") {
            observeBodyFailure(bodyResult.value)
            throw bodyResult.value
          }
          const next = bodyResult.value
          if (next.done) {
            if (declaredLength !== undefined && declaredLength !== sentBytes) {
              const failure = HttpRequestLengthMismatch({
                declared: declaredLength,
                actual: sentBytes,
              })
              observeRequestFailure(failure)
              throw failure
            }
            return { done: true, value: undefined }
          }
          const bytes = toUint8Array(next.value)
          if (bytes.length === 0) {
            skippedEmpty += 1
            if (skippedEmpty % emptyRequestBodyYieldInterval === 0) {
              await yieldForSocketIo()
            }
            continue
          }
          pendingBody = bytes
          const chunk = pendingBody.slice(0, MAX_HTTP_CHUNK_BYTES)
          pendingBody = pendingBody.slice(chunk.length)
          sentBytes += chunk.length
          return { done: false, value: chunk }
        }
      },
      async cancel() {
        bodyStopped = true
        await bodyCursor.close()
      },
    })

    // Only small-response helpers opt into native content decoding. The opaque
    // attachment retains its closed shape and identity through the provider
    // bridge; public exchange keeps transfer-decoded, content-encoded bytes.
    if (decodeContent) decodedResponseBodies.add(requestBody)

    let source: PullStreamSource<HttpClientEvent>
    try {
      source = environment.httpClient.exchange(
        {
          method: requestValue.method,
          url: requestValue.url,
          headers: requestValue.headers,
        },
        requestBody,
        context
      )
    } catch (cause) {
      await bodyCursor.close()
      if (!isHttpError(cause)) throw cause
      return await fail(Right(cause))(environment, context)
    }

    return Object.freeze({
      async pull(pullContext: EffectContext) {
        try {
          const next = await source.pull(pullContext)
          if (next.done) return { done: true, value: undefined }
          return {
            done: false,
            value: publicEvent(next.value),
          } as IteratorResult<HttpEvent>
        } catch (cause) {
          if (bodyDefect !== undefined) throw bodyDefect.cause
          if (!isHttpError(cause)) throw cause
          const providerFailure: Readonly<{
            order: number
            error: HttpError
          }> = {
            order: observation++,
            error: cause,
          }
          let failure: Either<Failure, HttpError>
          if (
            bodyFailure !== undefined &&
            bodyFailure.order < providerFailure.order &&
            (requestFailure === undefined ||
              bodyFailure.order < requestFailure.order)
          ) {
            failure = Left(bodyFailure.error)
          } else if (
            requestFailure !== undefined &&
            requestFailure.order < providerFailure.order
          ) {
            failure = Right(requestFailure.error)
          } else {
            failure = Right(providerFailure.error)
          }
          return await fail(failure)(environment, pullContext)
        }
      },
      async close() {
        let defect: unknown
        try {
          await source.close()
        } catch (cause) {
          defect = cause
        }
        try {
          await bodyCursor.close()
        } catch (cause) {
          defect ??= cause
        }
        if (defect !== undefined) throw defect
      },
    })
  })
}

export function bodyLimit(
  bytes: number
): Either<HttpBuildError, HttpBodyLimit> {
  return Number.isSafeInteger(bytes) && bytes > 0
    ? Right(limitValue(bytes))
    : Left(InvalidHttpBodyLimit(bytes))
}

export function defaultBodyLimit(_unit?: Unit): HttpBodyLimit {
  return defaultBodyLimitValue
}

export function sendBytes(
  limit: HttpBodyLimit,
  body: Bytes,
  requestValue: Request
): Effect<HttpClientEnvironment, HttpError, Response> {
  return sendApplicationRequest(limit, body, requestValue)
}

export function sendEmpty(
  limit: HttpBodyLimit,
  requestValue: Request
): Effect<HttpClientEnvironment, HttpError, Response> {
  return sendApplicationRequest(
    limit,
    fromUint8Array(new Uint8Array()),
    requestValue
  )
}

export function responseStatus(response: Response): Status {
  return response.head.status
}

export function responseHeaders(response: Response): Headers {
  return response.head.headers
}

export function responseBody(response: Response): Bytes {
  return fromUint8Array(toUint8Array(response.body))
}

/** Internal Provider Contract projection used by runtime conformance probes. */
export function send(
  request: HttpClientRequest
): Effect<HttpClientEnvironment, HttpClientError, HttpClientResponse> {
  return serviceEffect((environment, context) =>
    environment.httpClient.send(request, context)
  )
}

export function errorMessage(error: HttpError): string {
  if (error.tag === "HttpClientUnavailable") return error.tag
  if (error.tag === "HttpRequestLengthMismatch") {
    return `${error.tag}: declared ${error.value.declared}, actual ${error.value.actual}`
  }
  if (error.tag === "HttpResponseBodyLimitExceeded") {
    return `${error.tag}: ${error.value.limitBytes} bytes`
  }
  return `${error.tag}: ${error.value}`
}

export function httpClientSuccess(
  response: HttpClientResponse
): ServiceResult<never, HttpClientResponse> {
  return serviceSuccess(response)
}

export function httpClientFailure(
  error: HttpClientError
): ServiceResult<HttpClientError, never> {
  return serviceFailure(error)
}

function sendApplicationRequest(
  limit: HttpBodyLimit,
  body: Bytes,
  requestValue: Request
): Effect<HttpClientEnvironment, HttpError, Response> {
  return serviceEffect(async (environment, context) => {
    const requestBody = toUint8Array(body)
    const lengthValidation = validateContentLength(
      requestValue.headers,
      requestBody.length
    )
    if (lengthValidation !== undefined) return serviceFailure(lengthValidation)
    let head: ResponseHead | undefined
    let trailers: Headers = emptyHeaders
    let length = 0
    const chunks: Uint8Array[] = []
    const events = mapStreamError(
      (error: Either<never, HttpError>) => error.value,
      exchangeImpl(bytesBody<unknown, never>(body), requestValue, true)
    )
    const collected = await attempt(
      runForEach(
        (event) => async (environment, context) => {
          if (event.tag === "ResponseStarted") {
            head = event.value
          } else if (event.tag === "ResponseBodyChunk") {
            // Check before retaining or copying the next chunk. runForEach closes
            // the exchange on failure, cancelling the response before more reads.
            if (event.value.length > limit - length) {
              return await fail(
                HttpResponseBodyLimitExceeded({ limitBytes: limit })
              )(environment, context)
            }
            chunks.push(toUint8Array(event.value))
            length += event.value.length
          } else if (event.tag === "ResponseTrailers") {
            trailers = event.value
          }
        },
        events
      )
    )(environment, context)
    if (collected.tag === "Left") return serviceFailure(collected.value)
    if (head === undefined) {
      return serviceFailure(
        HttpProtocolFailure("HTTP response has no final head")
      )
    }
    const content = new Uint8Array(length)
    let offset = 0
    for (const chunk of chunks) {
      content.set(chunk, offset)
      offset += chunk.length
    }
    const response: Response = Object.freeze({
      head,
      body: fromUint8Array(content),
      trailers,
    })
    return serviceSuccess(response)
  })
}

function yieldForSocketIo(): Promise<void> {
  return new Promise((resolve) => {
    // Bun and Node read an early final response before this callback.
    // A browser schedules the same pause with a timer.
    const schedule = globalThis.setImmediate
    if (typeof schedule === "function") {
      schedule(resolve)
      return
    }
    setTimeout(resolve, 0)
  })
}

function validateContentLength(
  headers: Headers,
  actual: number
): HttpError | undefined {
  const declared = parseContentLength(headers)
  if (declared === undefined) return undefined
  if (typeof declared !== "number") return declared
  return declared === actual
    ? undefined
    : HttpRequestLengthMismatch({ declared, actual })
}

function bodyValue<Environment, Failure>(
  stream: Stream<Environment, Failure, Bytes>,
  knownLength?: number
): Body<Environment, Failure> {
  return Object.freeze({
    stream,
    ...(knownLength === undefined ? {} : { knownLength }),
  }) as Body<Environment, Failure>
}

function parseContentLength(headers: Headers): number | HttpError | undefined {
  const values = headerValues("content-length", headers)
  if (values.length === 0) return undefined
  if (values.length !== 1 || !/^(0|[1-9][0-9]*)$/.test(values[0] ?? "")) {
    return HttpProtocolFailure("invalid Content-Length header")
  }
  const declared = Number(values[0])
  return Number.isSafeInteger(declared)
    ? declared
    : HttpProtocolFailure("Content-Length exceeds the safe integer range")
}

function publicEvent(event: HttpClientEvent): HttpEvent {
  switch (event.kind) {
    case "InformationalResponse":
      return InformationalResponse(publicHead(event.head))
    case "ResponseStarted":
      return ResponseStarted(publicHead(event.head))
    case "ResponseBodyChunk":
      if (
        event.bytes.length === 0 ||
        event.bytes.length > MAX_HTTP_CHUNK_BYTES
      ) {
        throw HttpProtocolFailure("response body chunk size is invalid")
      }
      return ResponseBodyChunk(fromUint8Array(event.bytes))
    case "ResponseTrailers":
      return ResponseTrailers(freezeHeaders(event.headers))
  }
}

function publicHead(head: HttpClientResponseHead): ResponseHead {
  return Object.freeze({
    version: versionValue(head.version),
    status: statusValue(head.status),
    headers: freezeHeaders(head.headers),
  })
}

function versionValue(version: HttpClientVersion): HttpVersion {
  switch (version) {
    case "HttpVersionUnknown":
      return HttpVersionUnknown
    case "Http1_0":
      return Http1_0
    case "Http1_1":
      return Http1_1
    case "Http2":
      return Http2
    case "Http3":
      return Http3
  }
}

function freezeHeaders(entries: ReadonlyArray<HttpClientHeader>): Headers {
  return Object.freeze(
    entries.map(({ name, value }) =>
      Object.freeze({ name: name.toLowerCase(), value })
    )
  ) as Headers
}

function validateHeaderNameAndValue(
  name: string,
  value: string
): string | HttpBuildError {
  if (
    name.length > 1 &&
    name.charCodeAt(0) === 0x3a &&
    isHttpToken(name.slice(1))
  ) {
    return ManagedHttpHeader(name.toLowerCase())
  }
  if (!isHttpToken(name)) return InvalidHeaderName(name)
  const normalized = name.toLowerCase()
  if (managedHeaders.has(normalized)) {
    return ManagedHttpHeader(normalized)
  }
  const length = value.length
  for (let offset = 0; offset < length; offset += 1) {
    const code = value.charCodeAt(offset)
    if ((code < 0x20 && code !== 0x09) || code === 0x7f || code > 255) {
      return InvalidHeaderValue({ name: normalized, offset })
    }
  }
  return normalized
}

function uppercasePercentEscapes(value: string): string {
  if (value.indexOf("%") < 0) return value
  return value.replace(/%[0-9a-f]{2}/gi, (sequence) => sequence.toUpperCase())
}
