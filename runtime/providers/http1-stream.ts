import * as net from "node:net"
import * as tls from "node:tls"
import {
  type HttpClientRequestBody,
  shouldDecodeHttpClientResponse,
} from "@seseragi/runtime/http-client"
import type {
  ProviderSubscriptionObserver,
  ProviderSubscriptionRegistration,
} from "@seseragi/runtime/provider"
import { discardSocket, type HttpConnectionPool } from "./http-connection-pool"
import { createHttpProxyConnection } from "./http-proxy-connection"
import { selectHttpProxy } from "./http-proxy-environment"
import { originFormRequestTarget } from "./http-request-url"

type Header = Readonly<{ name: string; value: string }>
type RequestValue = Readonly<{
  method: string
  url: string
  headers: ReadonlyArray<Header>
}>

type BodyMode =
  | Readonly<{ kind: "none" }>
  | { kind: "fixed"; remaining: number }
  | {
      kind: "chunked"
      remaining: number | undefined
      expectCrlf: boolean
      readingTrailers: boolean
    }
  | Readonly<{ kind: "until-close" }>

const headLimitBytes = 16 * 1024
const trailerLimitBytes = 16 * 1024
const chunkLineLimitBytes = 1024
const informationalResponseLimit = 16
// A write that the socket accepts, and an empty chunk that is skipped, stay
// on the microtask queue. Pause after this many chunks so an early final
// response can be read and cancel the body.
const requestBodyYieldInterval = 128
const headDelimiter = Buffer.from("\r\n\r\n")
const lineDelimiter = Buffer.from("\r\n")

export function createBunHttp1Exchange(
  value: unknown,
  observerValue: unknown,
  attachment: unknown,
  pool?: HttpConnectionPool
): ProviderSubscriptionRegistration {
  const requestValue = validateRequest(value)
  const observer = observerValue as ProviderSubscriptionObserver
  const body = attachment as HttpClientRequestBody
  validateBridge(observer, body)

  const url = new URL(requestValue.url)
  const proxy = shouldDecodeHttpClientResponse(body)
    ? selectHttpProxy(url)
    : undefined
  const connection =
    proxy === undefined
      ? undefined
      : createHttpProxyConnection(url, proxy, requestValue.headers)
  // Only a request that may be sent twice takes a connection from the pool,
  // since the server can close it at any time.
  const repeatable = isRepeatable(requestValue, body)
  const kept = proxy === undefined && repeatable ? pool?.take(url) : undefined
  let socket = kept ?? (proxy === undefined ? connect(url) : undefined)
  let repeatAfterClose = kept !== undefined
  let keepsAlive = false
  let offeredWait: number | undefined
  let buffer: Buffer = Buffer.alloc(0)
  let demand = 0
  let bodyMode: BodyMode | undefined
  let responseComplete = false
  let socketEnded = false
  let terminal = false
  let stopped = false
  let requestBodyDone = false
  let requestBodyCancelled = false
  let requestBodyCancellation: Promise<void> | undefined
  let bodyPumped = false
  // Takes off what this exchange listens to on its current socket.
  let detachSocket = (): void => undefined
  let draining = false
  let informationalResponses = 0
  let switched = false

  const cancelBody = (): Promise<void> => {
    if (requestBodyCancellation !== undefined) return requestBodyCancellation
    requestBodyCancelled = true
    requestBodyCancellation = Promise.resolve().then(() => body.cancel())
    return requestBodyCancellation
  }
  const fail = (cause: unknown): void => {
    if (terminal || stopped) return
    terminal = true
    buffer = Buffer.alloc(0)
    observer.failure(httpFailure(cause))
    socket?.destroy()
    connection?.cancel()
    void cancelBody().catch(() => undefined)
  }
  const finish = (): void => {
    if (terminal || stopped) return
    terminal = true
    buffer = Buffer.alloc(0)
    const finished = socket
    // The end reports a released connection, so the next request may use it.
    if (
      pool !== undefined &&
      proxy === undefined &&
      keepsAlive &&
      requestBodyDone &&
      !socketEnded &&
      finished !== undefined
    ) {
      socket = undefined
      detachSocket()
      pool.put(url, finished, offeredWait)
    }
    observer.complete()
    socket?.destroy()
    connection?.cancel()
  }
  // The server closed a connection from the pool before it answered.
  const repeat = (): boolean => {
    if (!repeatAfterClose || terminal || stopped) return false
    repeatAfterClose = false
    if (socket !== undefined) {
      detachSocket()
      discardSocket(socket)
    }
    socket = connect(url)
    attachSocket(socket, false, requestValue.headers)
    return true
  }
  const stopRequestBody = (): void => {
    if (requestBodyDone || requestBodyCancelled) return
    void cancelBody().catch(observer.defect)
  }

  const drain = (): void => {
    if (draining || terminal || stopped) return
    draining = true
    try {
      while (demand > 0 && !terminal && !stopped) {
        const event = nextEvent()
        if (event === undefined) break
        demand -= 1
        observer.next(event)
      }
      if (socketEnded && demand > 0 && !responseComplete) {
        throw new TypeError("HTTP response ended early")
      }
      if (responseComplete) {
        if (buffer.length > 0) {
          throw new TypeError("HTTP response contains bytes after its body")
        }
        finish()
      }
      if (demand > 0 && !terminal && !stopped) socket?.resume()
      else socket?.pause()
    } catch (cause) {
      fail(protocolFailure(cause))
    } finally {
      draining = false
    }
  }

  const nextEvent = (): unknown | undefined => {
    if (bodyMode === undefined) return parseHead()
    switch (bodyMode.kind) {
      case "none":
        responseComplete = true
        return undefined
      case "fixed":
        if (bodyMode.remaining === 0) {
          responseComplete = true
          return undefined
        }
        if (buffer.length === 0) return undefined
        return bodyChunk(
          Math.min(buffer.length, bodyMode.remaining, 64 * 1024),
          bodyMode
        )
      case "until-close":
        if (buffer.length > 0) {
          return bodyChunk(Math.min(buffer.length, 64 * 1024))
        }
        if (socketEnded) responseComplete = true
        return undefined
      case "chunked":
        return parseChunked(bodyMode)
    }
  }

  const parseHead = (): unknown | undefined => {
    const end = buffer.indexOf("\r\n\r\n")
    checkMetadataSize(buffer.length, end, 4, headLimitBytes, "headers")
    if (end < 0) return undefined
    const lines = buffer.subarray(0, end).toString("latin1").split("\r\n")
    buffer = buffer.subarray(end + 4)
    const statusLine = lines.shift() ?? ""
    const matched =
      /^HTTP\/(1\.0|1\.1) ([0-9]{3})(?: [\t\x20-\x7e\x80-\xff]*)?$/.exec(
        statusLine
      )
    if (matched === null) throw new TypeError("invalid HTTP status line")
    const status = Number(matched[2])
    if (status < 100 || status > 999) {
      throw new TypeError("invalid HTTP response status")
    }
    const headers = lines.map(parseHeader)
    const mode = responseBodyMode(requestValue.method, status, headers)
    const head = {
      version: matched[1] === "1.0" ? "Http1_0" : "Http1_1",
      status,
      headers,
    }
    if (status >= 100 && status < 200) {
      informationalResponses += 1
      if (status === 101) switched = true
      if (informationalResponses > informationalResponseLimit) {
        throw new TypeError("HTTP informational response limit exceeded")
      }
      return { kind: "InformationalResponse", head }
    }

    stopRequestBody()
    bodyMode = mode
    keepsAlive =
      mode.kind !== "until-close" &&
      matched[1] === "1.1" &&
      !switched &&
      !listed(headers, "connection").some(
        (option) => option.toLowerCase() === "close"
      )
    offeredWait = keepAliveSeconds(headers)
    return { kind: "ResponseStarted", head }
  }

  const parseChunked = (mode: Extract<BodyMode, { kind: "chunked" }>) => {
    if (mode.readingTrailers) return parseTrailers()
    if (mode.expectCrlf) {
      if (buffer.length < 2) return undefined
      if (buffer[0] !== 13 || buffer[1] !== 10) {
        throw new TypeError("invalid chunk terminator")
      }
      buffer = buffer.subarray(2)
      mode.expectCrlf = false
      mode.remaining = undefined
    }
    if (mode.remaining === undefined) {
      const lineEnd = buffer.indexOf("\r\n")
      checkMetadataSize(
        buffer.length,
        lineEnd,
        2,
        chunkLineLimitBytes,
        "chunk size line"
      )
      if (lineEnd < 0) return undefined
      const line = buffer.subarray(0, lineEnd).toString("ascii")
      const sizeText = line.split(";", 1)[0] ?? ""
      if (!/^[0-9A-Fa-f]+$/.test(sizeText)) {
        throw new TypeError("invalid chunk size")
      }
      const size = Number.parseInt(sizeText, 16)
      if (!Number.isSafeInteger(size))
        throw new TypeError("chunk size is too large")
      buffer = buffer.subarray(lineEnd + 2)
      if (size === 0) {
        mode.readingTrailers = true
        return parseTrailers()
      }
      mode.remaining = size
    }
    if (mode.remaining === 0) {
      mode.expectCrlf = true
      return parseChunked(mode)
    }
    if (buffer.length === 0) return undefined
    const size = Math.min(buffer.length, mode.remaining, 64 * 1024)
    const event = bodyChunk(size)
    mode.remaining -= size
    if (mode.remaining === 0) mode.expectCrlf = true
    return event
  }

  const parseTrailers = (): unknown | undefined => {
    if (buffer.length >= 2 && buffer[0] === 13 && buffer[1] === 10) {
      buffer = buffer.subarray(2)
      responseComplete = true
      return undefined
    }
    const end = buffer.indexOf("\r\n\r\n")
    checkMetadataSize(buffer.length, end, 4, trailerLimitBytes, "trailers")
    if (end < 0) return undefined
    const trailers = buffer
      .subarray(0, end)
      .toString("latin1")
      .split("\r\n")
      .map(parseHeader)
    buffer = buffer.subarray(end + 4)
    responseComplete = true
    return { kind: "ResponseTrailers", headers: trailers }
  }

  const bodyChunk = (
    size: number,
    fixed?: Extract<BodyMode, { kind: "fixed" }>
  ) => {
    const bytes = new Uint8Array(buffer.subarray(0, size))
    buffer = buffer.subarray(size)
    if (fixed !== undefined) {
      fixed.remaining -= size
      if (fixed.remaining === 0) responseComplete = true
    }
    return { kind: "ResponseBodyChunk", bytes }
  }

  const attachSocket = (
    connectedSocket: net.Socket,
    connected: boolean,
    headers: ReadonlyArray<Header>,
    requestTarget?: string
  ): void => {
    connectedSocket.pause()
    const onData = (chunk: Buffer): void => {
      if (terminal || stopped) return
      repeatAfterClose = false
      try {
        if (bodyMode === undefined) {
          checkMetadataAppend(
            buffer,
            chunk,
            headDelimiter,
            headLimitBytes,
            "headers"
          )
        } else if (bodyMode.kind === "chunked") {
          if (bodyMode.readingTrailers) {
            const emptyTrailers =
              buffer.length > 0
                ? buffer[0] === 13 && (buffer[1] ?? chunk[0]) === 10
                : chunk[0] === 13 && chunk[1] === 10
            if (!emptyTrailers) {
              checkMetadataAppend(
                buffer,
                chunk,
                headDelimiter,
                trailerLimitBytes,
                "trailers"
              )
            }
          } else if (bodyMode.remaining === undefined && !bodyMode.expectCrlf) {
            checkMetadataAppend(
              buffer,
              chunk,
              lineDelimiter,
              chunkLineLimitBytes,
              "chunk size line"
            )
          }
        }
      } catch (cause) {
        fail(protocolFailure(cause))
        return
      }
      buffer = buffer.length === 0 ? chunk : Buffer.concat([buffer, chunk])
      drain()
    }
    const onEnd = (): void => {
      if (repeat()) return
      socketEnded = true
      drain()
    }
    const onError = (cause: Error): void => {
      if (!repeat()) fail(cause)
    }
    connectedSocket.on("data", onData)
    connectedSocket.on("end", onEnd)
    connectedSocket.on("error", onError)
    detachSocket = () => {
      connectedSocket.off("data", onData)
      connectedSocket.off("end", onEnd)
      connectedSocket.off("error", onError)
    }
    const send = () => {
      void (async () => {
        const framing = requestFraming(
          headers,
          body.knownLength,
          pool === undefined || proxy !== undefined
        )
        await writeSocket(
          connectedSocket,
          requestHead(url, requestValue, framing.headers, requestTarget)
        )
        if (!bodyPumped) {
          bodyPumped = true
          await pumpBody(
            connectedSocket,
            body,
            framing.chunked,
            () => {
              requestBodyDone = true
            },
            () => requestBodyCancelled
          )
        }
        if (demand > 0) connectedSocket.resume()
      })().catch((cause) => {
        if (requestBodyCancelled || stopped || connectedSocket !== socket)
          return
        if (repeat()) return
        fail({
          tag: "HttpRequestBodyFailure",
          value: cause instanceof Error ? cause.message : "request body failed",
        })
      })
    }
    if (connected) send()
    else connectedSocket.once("connect", send)
  }

  if (connection === undefined) {
    attachSocket(socket!, kept !== undefined, requestValue.headers)
  } else {
    void connection.ready
      .then((opened) => {
        if (stopped || terminal) {
          connection.cancel()
          return
        }
        socket = opened.socket
        attachSocket(opened.socket, true, opened.headers, opened.target)
      })
      .catch(fail)
  }

  return Object.freeze({
    demand(count: number) {
      demand += count
      drain()
    },
    async unsubscribe() {
      if (stopped) {
        await cancelBody()
        return
      }
      stopped = true
      socket?.destroy()
      connection?.cancel()
      buffer = Buffer.alloc(0)
      await cancelBody()
    },
  })
}

// A GET or HEAD without a body.
function isRepeatable(
  request: RequestValue,
  body: HttpClientRequestBody
): boolean {
  return (
    (request.method === "GET" || request.method === "HEAD") &&
    body.knownLength === 0 &&
    !request.headers.some(({ name }) =>
      ["content-length", "transfer-encoding"].includes(name.toLowerCase())
    )
  )
}

function listed(headers: ReadonlyArray<Header>, name: string): string[] {
  return headers
    .filter((header) => header.name === name)
    .flatMap((header) => header.value.split(","))
    .map((value) => value.trim())
}

function keepAliveSeconds(headers: ReadonlyArray<Header>): number | undefined {
  for (const value of listed(headers, "keep-alive")) {
    const matched = /^timeout[ \t]*=[ \t]*([0-9]+)$/i.exec(value)
    if (matched !== null) return Number(matched[1])
  }
  return undefined
}

function checkMetadataAppend(
  pending: Buffer,
  incoming: Buffer,
  delimiter: Buffer,
  limit: number,
  section: string
): void {
  let end = pending.indexOf(delimiter)
  if (end < 0) {
    const tailSize = Math.min(pending.length, delimiter.length - 1)
    const boundary = Buffer.concat([
      pending.subarray(pending.length - tailSize),
      incoming.subarray(0, delimiter.length - 1),
    ])
    const boundaryEnd = boundary.indexOf(delimiter)
    if (boundaryEnd >= 0) end = pending.length - tailSize + boundaryEnd
    if (end < 0) {
      const incomingEnd = incoming.indexOf(delimiter)
      if (incomingEnd >= 0) end = pending.length + incomingEnd
    }
  }
  checkMetadataSize(
    pending.length + incoming.length,
    end,
    delimiter.length,
    limit,
    section
  )
}

function checkMetadataSize(
  buffered: number,
  end: number,
  delimiterBytes: number,
  limit: number,
  section: string
): void {
  const size = end < 0 ? buffered : end + delimiterBytes
  if (size > limit) {
    throw new TypeError(`HTTP response ${section} exceeds ${limit} bytes`)
  }
}

function protocolFailure(cause: unknown) {
  return {
    tag: "HttpProtocolFailure",
    value: cause instanceof Error ? cause.message : "invalid HTTP response",
  }
}

function connect(url: URL): net.Socket | tls.TLSSocket {
  const port = Number(url.port || (url.protocol === "https:" ? 443 : 80))
  const host = url.hostname.startsWith("[")
    ? url.hostname.slice(1, -1)
    : url.hostname
  return url.protocol === "https:"
    ? tls.connect({
        host,
        port,
        servername: net.isIP(host) === 0 ? host : "",
        rejectUnauthorized: true,
      })
    : net.connect({ host, port })
}

function validateRequest(value: unknown): RequestValue {
  if (typeof value !== "object" || value === null) {
    throw new TypeError("HTTP stream request is invalid")
  }
  const request = value as Partial<RequestValue>
  if (
    typeof request.method !== "string" ||
    typeof request.url !== "string" ||
    !Array.isArray(request.headers)
  ) {
    throw new TypeError("HTTP stream request is invalid")
  }
  return request as RequestValue
}

function validateBridge(
  observer: ProviderSubscriptionObserver,
  body: HttpClientRequestBody
): void {
  if (
    typeof observer?.next !== "function" ||
    typeof observer.complete !== "function" ||
    typeof observer.failure !== "function" ||
    typeof observer.defect !== "function" ||
    typeof body?.pull !== "function" ||
    typeof body.cancel !== "function"
  ) {
    throw new TypeError("HTTP exchange bridge is invalid")
  }
}

function requestFraming(
  headers: ReadonlyArray<Header>,
  knownLength: number | undefined,
  closes: boolean
) {
  const output = [...headers]
  const hasLength = headers.some((header) => header.name === "content-length")
  const chunked = !hasLength && knownLength === undefined
  if (!hasLength && knownLength !== undefined) {
    output.push({ name: "content-length", value: String(knownLength) })
  }
  if (chunked) output.push({ name: "transfer-encoding", value: "chunked" })
  if (closes) output.push({ name: "connection", value: "close" })
  return { headers: output, chunked }
}

function requestHead(
  url: URL,
  request: RequestValue,
  headers: ReadonlyArray<Header>,
  requestTarget?: string
) {
  const target = requestTarget ?? originFormRequestTarget(url)
  const defaultPort = url.protocol === "https:" ? "443" : "80"
  const host =
    url.port !== "" && url.port !== defaultPort
      ? `${url.hostname}:${url.port}`
      : url.hostname
  const rendered = [
    `${request.method} ${target} HTTP/1.1`,
    `Host: ${host}`,
    ...headers.map(({ name, value }) => `${name}: ${value}`),
    "",
    "",
  ]
  return rendered.join("\r\n")
}

async function pumpBody(
  socket: net.Socket | tls.TLSSocket,
  body: HttpClientRequestBody,
  chunked: boolean,
  completed: () => void,
  cancelled: () => boolean
): Promise<void> {
  let written = 0
  let skipped = 0
  while (!cancelled()) {
    if (written > 0 && written % requestBodyYieldInterval === 0) {
      await yieldForSocketIo()
      if (cancelled()) return
    }
    const next = await body.pull()
    if (cancelled()) return
    if (next.done) {
      if (chunked) await writeSocket(socket, "0\r\n\r\n")
      completed()
      return
    }
    const bytes = Buffer.from(next.value)
    if (bytes.length === 0) {
      skipped += 1
      if (skipped % requestBodyYieldInterval === 0) {
        await yieldForSocketIo()
        if (cancelled()) return
      }
      continue
    }
    if (chunked) {
      await writeSocket(
        socket,
        Buffer.concat([
          Buffer.from(`${bytes.length.toString(16)}\r\n`, "ascii"),
          bytes,
          Buffer.from("\r\n", "ascii"),
        ])
      )
    } else {
      await writeSocket(socket, bytes)
    }
    written += 1
  }
}

function yieldForSocketIo(): Promise<void> {
  return new Promise((resolve) => {
    setImmediate(resolve)
  })
}

function writeSocket(
  socket: net.Socket | tls.TLSSocket,
  value: string | Uint8Array
): Promise<void> {
  if (socket.destroyed)
    return Promise.reject(new Error("HTTP connection is closed"))
  if (socket.write(value)) return Promise.resolve()
  return new Promise((resolve, reject) => {
    const cleanup = () => {
      socket.off("drain", onDrain)
      socket.off("error", onError)
      socket.off("close", onClose)
    }
    const onDrain = () => {
      cleanup()
      resolve()
    }
    const onError = (cause: Error) => {
      cleanup()
      reject(cause)
    }
    const onClose = () => {
      cleanup()
      reject(new Error("HTTP connection closed before the request was written"))
    }
    socket.once("drain", onDrain)
    socket.once("error", onError)
    socket.once("close", onClose)
  })
}

function parseHeader(line: string): Header {
  const separator = line.indexOf(":")
  if (separator <= 0) throw new TypeError("invalid HTTP header")
  const name = line.slice(0, separator)
  const value = line.slice(separator + 1)
  if (
    !/^[!#$%&'*+\-.^_`|~0-9A-Za-z]+$/.test(name) ||
    !/^[\t\x20-\x7e\x80-\xff]*$/.test(value)
  ) {
    throw new TypeError("invalid HTTP header")
  }
  return Object.freeze({
    name: name.toLowerCase(),
    value: value.replace(/^[ \t]+|[ \t]+$/g, ""),
  })
}

function responseBodyMode(
  method: string,
  status: number,
  headers: ReadonlyArray<Header>
): BodyMode {
  const transferHeaders = headers.filter(
    (header) => header.name === "transfer-encoding"
  )
  const lengths = headers.filter((header) => header.name === "content-length")
  if (transferHeaders.length > 0 && lengths.length > 0) {
    throw new TypeError(
      "HTTP response contains both Transfer-Encoding and Content-Length"
    )
  }
  let length: number | undefined
  if (lengths.length > 0) {
    length = Number(lengths[0]?.value)
    if (
      lengths.length !== 1 ||
      !/^(0|[1-9][0-9]*)$/.test(lengths[0]?.value ?? "") ||
      !Number.isSafeInteger(length)
    ) {
      throw new TypeError("invalid response Content-Length")
    }
  }
  const transfer = transferHeaders
    .flatMap((header) => transferCodings(header.value))
    .filter((part) => part.length > 0)
  if (transfer.filter((coding) => coding === "chunked").length > 1) {
    throw new TypeError(
      "HTTP response applies chunked transfer coding more than once"
    )
  }
  if (method === "HEAD" || status === 204 || status === 304)
    return { kind: "none" }
  // A non-final chunked coding does not delimit a response. Preserve all of
  // its body until EOF, including unknown transfer codings, per RFC 9112 6.3.
  if (transferHeaders.length > 0) {
    return transfer.at(-1) === "chunked"
      ? {
          kind: "chunked",
          remaining: undefined,
          expectCrlf: false,
          readingTrailers: false,
        }
      : { kind: "until-close" }
  }
  if (length !== undefined) return { kind: "fixed", remaining: length }
  return { kind: "until-close" }
}

function transferCodings(value: string): string[] {
  const codings: string[] = []
  let start = 0
  let quoted = false
  let escaped = false
  const append = (end: number) => {
    const coding = value.slice(start, end).split(";", 1)[0] ?? ""
    codings.push(coding.trim().toLowerCase())
    start = end + 1
  }
  for (let index = 0; index < value.length; index++) {
    const character = value[index]
    if (escaped) escaped = false
    else if (quoted && character === "\\") escaped = true
    else if (character === '"') quoted = !quoted
    else if (character === "," && !quoted) append(index)
  }
  if (quoted) throw new TypeError("invalid HTTP Transfer-Encoding parameter")
  append(value.length)
  return codings
}

function httpFailure(cause: unknown) {
  if (typeof cause === "object" && cause !== null && "tag" in cause)
    return cause
  const code =
    typeof cause === "object" && cause !== null && "code" in cause
      ? String(cause.code)
      : ""
  const message = cause instanceof Error ? cause.message : "HTTP request failed"
  if (["ENOTFOUND", "EAI_AGAIN"].includes(code)) {
    return { tag: "HttpDnsFailure", value: message }
  }
  if (code.startsWith("ERR_TLS") || code.includes("CERT")) {
    return { tag: "HttpTlsFailure", value: message }
  }
  return { tag: "HttpConnectionFailure", value: message }
}
