import net, { type AddressInfo } from "node:net"

type Column = readonly [name: string, oid: number, text: string]

/** What the server answers to a statement. Other texts succeed without rows. */
export const answers: Readonly<Record<string, ReadonlyArray<Column>>> = {
  int4: [["n", 23, "5"]],
  int8: [["n", 20, "5"]],
  bigInt8: [["n", 20, "9007199254740993"]],
  numeric: [["n", 1700, "1.50"]],
  bytea: [["n", 17, "\\x00ff"]],
  bool: [["n", 16, "t"]],
  nan: [["n", 701, "NaN"]],
  negativeZero: [["n", 701, "-0"]],
  half: [["n", 701, "0.5"]],
  infinity: [["n", 701, "-Infinity"]],
  unread: [
    ["n", 23, "5"],
    ["at", 1184, "2024-01-01 00:00:00+00"],
    ["day", 1082, "2024-01-01"],
    ["json", 3802, '{"a": 1}'],
    ["list", 1007, "{1,2}"],
    ["span", 1186, "1 day"],
    ["point", 600, "(1,2)"],
  ],
}

const message = (type: string, ...parts: Buffer[]) => {
  const body = Buffer.concat(parts)
  const head = Buffer.alloc(5)
  head.write(type)
  head.writeInt32BE(body.length + 4, 1)
  return Buffer.concat([head, body])
}
const text = (value: string) => Buffer.from(`${value}\0`)
const int16 = (value: number) => {
  const buffer = Buffer.alloc(2)
  buffer.writeInt16BE(value)
  return buffer
}
const int32 = (value: number) => {
  const buffer = Buffer.alloc(4)
  buffer.writeInt32BE(value)
  return buffer
}
const ready = (status: string) => message("Z", Buffer.from(status))
const description = (columns: ReadonlyArray<Column>) =>
  message(
    "T",
    int16(columns.length),
    ...columns.flatMap(([name, oid]) => [
      text(name),
      int32(0),
      int16(0),
      int32(oid),
      int16(-1),
      int32(-1),
      int16(0),
    ])
  )
const row = (columns: ReadonlyArray<Column>) =>
  message(
    "D",
    int16(columns.length),
    ...columns.flatMap(([, , value]) => [
      int32(Buffer.byteLength(value)),
      Buffer.from(value),
    ])
  )
const error = (code: string, detail: string) =>
  message(
    "E",
    text("SERROR"),
    text(`C${code}`),
    text(`M${detail}`),
    Buffer.from([0])
  )

/**
 * A server that speaks enough of the PostgreSQL protocol for the driver.
 * `fail` is refused, `drop` ends the connection, and `three` has three rows.
 */
export async function startServer() {
  const log: string[] = []
  const sockets = new Set<net.Socket>()
  const server = net.createServer((socket) => {
    sockets.add(socket)
    socket.on("close", () => sockets.delete(socket))
    socket.on("error", () => undefined)
    let buffer = Buffer.alloc(0)
    let started = false
    let current = ""
    let sent = 0
    let skipping = false
    let status = "I"
    const receive = (type: string, body: Buffer) => {
      if (type === "S") {
        skipping = false
        socket.write(ready(status))
      } else if (skipping) return
      else if (type === "P") {
        const start = body.indexOf(0) + 1
        current = body.toString("utf8", start, body.indexOf(0, start))
        sent = 0
        log.push(current)
        if (current === "drop") {
          socket.destroy()
        } else if (current === "fail" || current.includes(";")) {
          skipping = true
          if (status === "T") status = "E"
          socket.write(error("42601", `refused ${current}`))
        } else socket.write(message("1"))
      } else if (type === "B") {
        log.push(
          body
            .toString("latin1")
            .replace(/[^ -~]+/g, " ")
            .trim()
        )
        socket.write(message("2"))
      } else if (type === "D") {
        const columns = answers[current === "three" ? "int4" : current]
        socket.write(
          columns === undefined ? message("n") : description(columns)
        )
      } else if (type === "E") {
        const limit = body.readInt32BE(body.indexOf(0) + 1)
        const columns = answers[current === "three" ? "int4" : current]
        const total = columns === undefined ? 0 : current === "three" ? 3 : 1
        while (columns !== undefined && sent < total) {
          socket.write(row(columns))
          sent += 1
          if (sent === limit) {
            socket.write(message("s"))
            return
          }
        }
        if (current === "BEGIN" || current.endsWith("AND CHAIN")) status = "T"
        else if (/^(COMMIT|ROLLBACK)$/.test(current)) status = "I"
        socket.write(
          message(
            "C",
            text(columns === undefined ? current : `SELECT ${total}`)
          )
        )
      } else if (type === "C") socket.write(message("3"))
    }
    socket.on("data", (chunk) => {
      buffer = Buffer.concat([buffer, chunk])
      while (buffer.length >= (started ? 5 : 4)) {
        const offset = started ? 1 : 0
        const length = buffer.readInt32BE(offset) + offset
        if (buffer.length < length) return
        const type = String.fromCharCode(buffer[0] as number)
        const body = buffer.subarray(offset + 4, length)
        buffer = buffer.subarray(length)
        if (started) receive(type, body)
        else {
          started = true
          socket.write(Buffer.concat([message("R", int32(0)), ready(status)]))
        }
      }
    })
  })
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve))
  return {
    log,
    url: `postgres://user:secret@127.0.0.1:${(server.address() as AddressInfo).port}/db`,
    connections: () => sockets.size,
    dropConnections: () => {
      for (const socket of sockets) socket.destroy()
    },
    close: () => {
      for (const socket of sockets) socket.destroy()
      return new Promise<void>((resolve) => server.close(() => resolve()))
    },
  }
}
