import { providerFactoryOf } from "@seseragi/runtime/provider-package"
import pg from "pg"
import Cursor from "pg-cursor"
import {
  createPostgresProvider,
  type DriverClient,
  type DriverQuery,
} from "./adapter"

type Parse = (text: string) => unknown

const number: Parse = (text) => Number(text)

/** The column types that have a decoder of their own, by type OID. */
const parsers = new Map<number, Parse>([
  [16, (text) => text === "t"], // bool
  [17, bytes], // bytea
  [20, (text) => BigInt(text)], // int8
  [21, number], // int2
  [23, number], // int4
  [26, number], // oid
  [700, number], // float4
  [701, number], // float8
])

/** Every other type keeps the text that PostgreSQL sends. */
const types = {
  getTypeParser: (oid: number): Parse => parsers.get(oid) ?? ((text) => text),
}

function bytes(text: string): Uint8Array {
  if (text.startsWith("\\x"))
    return new Uint8Array(Buffer.from(text.slice(2), "hex"))
  // The form of a server whose bytea_output is "escape".
  const result: number[] = []
  for (let index = 0; index < text.length; index += 1) {
    if (text[index] !== "\\") result.push(text.charCodeAt(index))
    else if (text[index + 1] === "\\") {
      result.push(0x5c)
      index += 1
    } else {
      result.push(Number.parseInt(text.slice(index + 1, index + 4), 8))
      index += 3
    }
  }
  return new Uint8Array(result)
}

/** The driver would write a negative zero as "0". */
const boundValue = (value: unknown): unknown =>
  Object.is(value, -0) ? "-0" : value

const connections = new WeakMap<DriverClient, pg.PoolClient>()

const ignore = (): void => undefined

/** The extended protocol makes PostgreSQL refuse a text of several statements. */
const statement = (
  text: string,
  values: ReadonlyArray<unknown> = []
): pg.QueryConfig & { queryMode: "extended" } => ({
  text,
  values: values.map(boundValue),
  queryMode: "extended",
})

function driverClient(connection: pg.PoolClient): DriverClient {
  const client: DriverClient = {
    query: (text, values) => connection.query(statement(text, values)),
    inTransaction: () => connection.getTransactionStatus() !== "I",
    release: (discard) => connection.release(discard),
  }
  connections.set(client, connection)
  return client
}

const create = () =>
  createPostgresProvider({
    createPool(config) {
      const pool = new pg.Pool({
        connectionString: config.connectionString,
        max: config.maxConnections,
        types,
      })
      // An unhandled "error" event would end the process. The pool replaces a
      // lost connection, and the running operation reports the failure.
      pool.on("error", ignore)
      pool.on("connect", (client) => client.on("error", ignore))
      return {
        query: (text, values) => pool.query(statement(text, values)),
        connect: async () => driverClient(await pool.connect()),
        end: () => pool.end(),
      }
    },
    openCursor(client: DriverClient, query: DriverQuery) {
      const connection = connections.get(client)
      if (connection === undefined)
        throw new TypeError("PostgreSQL connection is not owned by this driver")
      const cursor = connection.query(
        new Cursor(query.text, query.values.map(boundValue), { types })
      )
      let failed = false
      let fail = ignore
      const failure = new Promise<void>((resolve) => {
        fail = () => {
          failed = true
          resolve()
        }
      })
      cursor.on("error", fail)
      connection.once("error", fail)
      connection.once("end", fail)
      return {
        read: (limit) => cursor.read(limit),
        async close() {
          try {
            // The driver would wait forever for a connection that is lost.
            await Promise.race([cursor.close(), failure])
          } finally {
            connection.off("error", fail)
            connection.off("end", fail)
          }
        },
        failed: () => failed,
      }
    },
  })

export const provider = create()
export const createProvider = providerFactoryOf(provider, create)
