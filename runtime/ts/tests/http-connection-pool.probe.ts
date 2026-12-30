import * as net from "node:net"
import { createHttpConnectionPool } from "../../providers/http-connection-pool"
import { createBunHttp1Exchange } from "../../providers/http1-stream"

type Exchange = (
  value: unknown,
  observer: unknown,
  body: unknown
) => ReturnType<typeof createBunHttp1Exchange>
type Send = (method: string, url: string) => Promise<string>

const hello = "HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello"
const pause = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms))

function start(
  exchange: Exchange,
  method: string,
  url: string,
  next: (event: Record<string, unknown>) => void
) {
  const chunks = method === "POST" ? [new Uint8Array(4)] : []
  let end = (_failure?: unknown): void => undefined
  const ended = new Promise<void>((resolve, reject) => {
    end = (failure) => (failure === undefined ? resolve() : reject(failure))
  })
  const registration = exchange(
    { method, url, headers: [] },
    { next, complete: () => end(), failure: end, defect: end },
    {
      knownLength: chunks.length * 4,
      async pull() {
        const value = chunks.shift()
        return { done: value === undefined, value }
      },
      async cancel() {},
    }
  )
  return { registration, ended }
}

// A client of its own, so no scenario meets the connections of another.
function client() {
  const pool = createHttpConnectionPool()
  const exchange = (value: unknown, observer: unknown, body: unknown) =>
    createBunHttp1Exchange(value, observer, body, pool)
  const send: Send = async (method, url) => {
    let text = ""
    const { registration, ended } = start(exchange, method, url, (event) => {
      if (event.kind === "ResponseBodyChunk") {
        text += Buffer.from(event.bytes as Uint8Array).toString()
      }
    })
    registration.demand(100)
    await ended
    await registration.unsubscribe()
    return text
  }
  return { send, exchange }
}

// Calls `answer` for each request, with the numbers of its connection and of
// the request on that connection.
async function server(
  answer: (socket: net.Socket, connection: number, request: number) => void
) {
  let connections = 0
  const host = net.createServer((socket) => {
    const connection = connections++
    let requests = 0
    let received = ""
    // Only the client's side may hold back the end of this process.
    socket.unref()
    socket.on("error", () => undefined)
    socket.on("data", (bytes) => {
      received += bytes.toString("latin1")
      for (;;) {
        const end = received.indexOf("\r\n\r\n")
        const size = end + 4 + (received.startsWith("POST") ? 4 : 0)
        if (end < 0 || received.length < size) return
        received = received.slice(size)
        answer(socket, connection, requests++)
      }
    })
  })
  await new Promise<void>((resolve) => host.listen(0, "127.0.0.1", resolve))
  host.unref()
  return `http://127.0.0.1:${(host.address() as net.AddressInfo).port}/`
}

const counting = (headers: string, after: (socket: net.Socket) => void) =>
  server((socket, connection) => {
    socket.write(
      `HTTP/1.1 200 OK\r\nContent-Length: 1\r\n${headers}\r\n${connection}`
    )
    after(socket)
  })

const results: Record<string, unknown> = {}

{
  const { send } = client()
  const url = await counting("", () => undefined)
  results.shared = [
    await send("GET", url),
    await send("GET", url),
    await send("POST", url),
    await send("GET", url),
    await send("POST", url),
    await client().send("GET", url),
  ].join("")
}
for (const [name, headers, after] of [
  ["closed", "", (socket: net.Socket) => socket.end()],
  [
    "reset",
    "",
    (socket: net.Socket) => setTimeout(() => socket.resetAndDestroy(), 20),
  ],
  [
    "stray",
    "",
    (socket: net.Socket) => setTimeout(() => socket.write(hello), 20),
  ],
  ["refused", "Connection: Keep-Alive, Close\r\n", () => undefined],
  ["no time", "Keep-Alive: timeout=0\r\n", () => undefined],
] as const) {
  const { send } = client()
  const url = await counting(headers, after)
  const numbers = [await send("GET", url)]
  await pause(100)
  numbers.push(await send("GET", url))
  await pause(100)
  numbers.push(await send("POST", url))
  results[name] = numbers.join("")
}
{
  // The first connection takes a second request and closes without an answer.
  const { send } = client()
  const url = await server((socket, connection, request) => {
    if (connection === 0 && request === 1) socket.destroy()
    else socket.write(hello)
  })
  results["sent again"] = [await send("GET", url), await send("GET", url)]
}
{
  const { send } = client()
  let requests = 0
  const url = await server((socket, _connection, request) => {
    requests += 1
    if (request === 0) socket.write(hello)
    else socket.end("HTTP/1.1 200")
  })
  await send("GET", url)
  results["begun answer"] = await send("GET", url).catch(
    (failure: { tag?: string }) => `${failure.tag} after ${requests}`
  )
}
{
  const { send, exchange } = client()
  let closed = false
  const url = await server((socket, connection) => {
    if (connection === 0) {
      socket.on("close", () => {
        closed = true
      })
      socket.write(hello.slice(0, -1))
    } else {
      socket.write(hello)
    }
  })
  let seen = (): void => undefined
  const head = new Promise<void>((resolve) => {
    seen = resolve
  })
  const { registration } = start(exchange, "GET", url, seen)
  registration.demand(1)
  await head
  await registration.unsubscribe()
  const next = await send("GET", url)
  await pause(50)
  results.cancelled = [closed, next]
}
{
  const { send } = client()
  let closedAfter = 0
  const url = await server((socket) => {
    const answered = Date.now()
    socket.on("close", () => {
      closedAfter = Date.now() - answered
    })
    socket.write(
      "HTTP/1.1 204 No Content\r\nKeep-Alive: max=9, timeout=1\r\n\r\n"
    )
  })
  await send("GET", url)
  await pause(1300)
  results["time is up"] = closedAfter > 900
}
{
  // The connection that this leaves must not hold back the end.
  const { send } = client()
  await send("GET", await server((socket) => socket.write(hello)))
}
process.stdout.write(JSON.stringify(results))
