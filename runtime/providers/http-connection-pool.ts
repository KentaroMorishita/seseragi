import type * as net from "node:net"

// Shorter than the 5 seconds after which a Node server closes a connection.
export const longestConnectionWaitMs = 4000
export const waitingConnectionsPerOrigin = 8
const totalLimit = 32

type Waiting = Readonly<{
  origin: string
  socket: net.Socket
  timer: ReturnType<typeof setTimeout>
  close: () => void
}>

const events = ["data", "end", "error", "close"]

/** Connections that wait for the next request to the same origin. */
export interface HttpConnectionPool {
  take(url: URL): net.Socket | undefined
  /** Keeps a connection. The server said it waits `offeredSeconds`. */
  put(url: URL, socket: net.Socket, offeredSeconds: number | undefined): void
}

export function createHttpConnectionPool(): HttpConnectionPool {
  // The connection that came last is at the end.
  const waiting: Waiting[] = []

  const remove = (entry: Waiting): void => {
    const index = waiting.indexOf(entry)
    if (index < 0) return
    waiting.splice(index, 1)
    clearTimeout(entry.timer)
    for (const event of events) entry.socket.off(event, entry.close)
  }

  return Object.freeze({
    take(url: URL) {
      for (;;) {
        const entry = waiting
          .filter(({ origin }) => origin === url.origin)
          .at(-1)
        if (entry === undefined) return undefined
        if (entry.socket.destroyed || !entry.socket.writable) {
          entry.close()
          continue
        }
        remove(entry)
        entry.socket.pause()
        entry.socket.ref()
        return entry.socket
      }
    },
    put(url: URL, socket: net.Socket, offeredSeconds: number | undefined) {
      const wait = Math.min(
        longestConnectionWaitMs,
        (offeredSeconds ?? Number.POSITIVE_INFINITY) * 1000
      )
      if (wait === 0 || socket.destroyed) {
        socket.destroy()
        return
      }
      const same = waiting.filter(({ origin }) => origin === url.origin)
      if (same.length >= waitingConnectionsPerOrigin) same[0]?.close()
      if (waiting.length >= totalLimit) waiting[0]?.close()
      const close = (): void => {
        remove(entry)
        discardSocket(socket)
      }
      const entry: Waiting = {
        origin: url.origin,
        socket,
        timer: setTimeout(close, wait),
        close,
      }
      waiting.push(entry)
      // Neither the timer nor the connection holds back the end of a program.
      entry.timer.unref()
      socket.unref()
      // Whatever comes now belongs to no request.
      for (const event of events) socket.on(event, close)
      socket.resume()
    },
  })
}

/** Closes a socket that nothing listens to any more. */
export function discardSocket(socket: net.Socket): void {
  socket.on("error", () => undefined)
  socket.destroy()
}

/** Whether a request may be sent twice: a GET or HEAD without a body. */
export function isRepeatableHttpRequest(
  request: Readonly<{
    method: string
    headers: ReadonlyArray<Readonly<{ name: string }>>
  }>,
  body: Readonly<{ knownLength?: number | undefined }>
): boolean {
  return (
    (request.method === "GET" || request.method === "HEAD") &&
    body.knownLength === 0 &&
    !request.headers.some(({ name }) =>
      ["content-length", "transfer-encoding"].includes(name.toLowerCase())
    )
  )
}
