import { afterAll, beforeAll, describe, expect, mock, test } from "bun:test"
import { createEffectExecution, type Effect, run } from "../src/effect"
import * as pg from "../src/postgres"
import * as providerAbi from "../src/provider"
import * as providerPackage from "../src/provider-package"
import { createProviderPostgres } from "../src/provider-postgres"
import type { Either } from "../src/sum"
import { startServer } from "./postgres-server"

mock.module("@seseragi/runtime/provider", () => providerAbi)
mock.module("@seseragi/runtime/provider-package", () => providerPackage)

const execution = createEffectExecution()
let server: Awaited<ReturnType<typeof startServer>>
let environment: pg.PostgresEnvironment

beforeAll(async () => {
  server = await startServer()
  const loader = new providerPackage.ProviderPackageLoader("bun-process", [
    {
      provider: "seseragi/runtime-postgres#pg",
      service: "seseragi/postgres::Postgres",
      target: "bun-process",
      module: "seseragi/runtime-postgres/pg",
      exportName: "provider",
      loadMode: "lazy",
      importModule: () => import("../../providers/postgres/pg"),
    },
  ])
  environment = {
    postgres: createProviderPostgres(
      await loader.load("seseragi/runtime-postgres#pg")
    ),
  }
})

afterAll(async () => {
  await execution.close()
  await server.close()
})

const execute = <Value>(
  effect: Effect<pg.PostgresEnvironment, pg.PostgresError, Value>
) => run(effect, environment, execution.context)

async function succeed<Value>(
  effect: Effect<pg.PostgresEnvironment, pg.PostgresError, Value>
): Promise<Value> {
  const result = await execute(effect)
  if (result.kind === "failure") throw new Error(JSON.stringify(result.error))
  return result.value
}

const openPool = () =>
  succeed(pg.openPool({ connectionString: server.url, maxConnections: 1 }))

async function withPool(use: (pool: pg.PostgresPool) => Promise<void>) {
  const pool = await openPool()
  await use(pool)
  expect(await execute(pg.closePool(pool))).toMatchObject({ kind: "success" })
}

const rows = async <Value>(
  pool: pg.PostgresPool,
  text: string,
  decoder: pg.PostgresDecoder<Value>
) => (await succeed(pg.query(pool, { text, values: [] }, decoder))).rows

const driverFailure = (operation: string, code: string, message?: string) => ({
  kind: "failure",
  error: {
    tag: "DriverFailure",
    value: { operation, code, ...(message === undefined ? {} : { message }) },
  },
})

const decodeFailure = (tag: string) => ({
  kind: "failure",
  error: { tag: "RowDecodeFailure", value: { tag, value: "n" } },
})

describe("PostgreSQL column values", () => {
  test("bigint is an Int inside the range of Int", () =>
    withPool(async (pool) => {
      expect(await rows(pool, "int8", pg.int("n"))).toEqual([5])
      expect(await rows(pool, "int8", pg.string("n"))).toEqual(["5"])
      expect(await rows(pool, "bigInt8", pg.string("n"))).toEqual([
        "9007199254740993",
      ])
      expect(
        await execute(
          pg.query(pool, { text: "bigInt8", values: [] }, pg.int("n"))
        )
      ).toMatchObject(decodeFailure("IntOutsideRange"))
    }))

  test("int reads a double precision column that holds an integer", () =>
    withPool(async (pool) => {
      expect(await rows(pool, "negativeZero", pg.int("n"))).toEqual([0])
      expect(await rows(pool, "negativeZero", pg.float("n"))).toEqual([-0])
      expect(
        await execute(pg.query(pool, { text: "half", values: [] }, pg.int("n")))
      ).toMatchObject(decodeFailure("IntOutsideRange"))
    }))

  test("other columns are read as before", () =>
    withPool(async (pool) => {
      expect(await rows(pool, "int4", pg.int("n"))).toEqual([5])
      expect(await rows(pool, "bool", pg.bool("n"))).toEqual([true])
      expect(await rows(pool, "numeric", pg.string("n"))).toEqual(["1.50"])
      expect([...(await rows(pool, "bytea", pg.bytes("n")))[0]!]).toEqual([
        0, 255,
      ])
    }))

  test("Float keeps NaN and infinity", () =>
    withPool(async (pool) => {
      expect(await rows(pool, "nan", pg.float("n"))).toEqual([Number.NaN])
      expect(await rows(pool, "infinity", pg.float("n"))).toEqual([-Infinity])
      const values = [Number.NaN, Infinity, -0, 3].map(pg.floatValue)
      await succeed(pg.query(pool, { text: "int4", values }, pg.int("n")))
      expect(server.log.at(-1)).toBe("NaN Infinity -0 3")
    }))

  test("a type without a decoder does not disturb the row and reads as text", () =>
    withPool(async (pool) => {
      expect(await rows(pool, "unread", pg.int("n"))).toEqual([5])
      for (const [column, text] of [
        ["at", "2024-01-01 00:00:00+00"],
        ["day", "2024-01-01"],
        ["json", '{"a": 1}'],
        ["list", "{1,2}"],
        ["span", "1 day"],
        ["point", "(1,2)"],
      ] as const)
        expect(await rows(pool, "unread", pg.string(column))).toEqual([text])
    }))
})

describe("PostgreSQL input", () => {
  test("a value that PostgreSQL cannot take is a typed failure", async () => {
    const open = (connectionString: string, maxConnections: number) =>
      execute(pg.openPool({ connectionString, maxConnections }))
    const refused = (operation: string, message: string) =>
      driverFailure(operation, "POSTGRES_MISUSE", message)
    expect(await open("", 1)).toMatchObject(
      refused("openPool", "the connection string is empty")
    )
    expect(await open("a\0b", 1)).toMatchObject(
      refused("openPool", "the connection string contains NUL")
    )
    for (const count of [0, -1, 2 ** 31])
      expect(await open(server.url, count)).toMatchObject(
        refused("openPool", "the maximum number of connections is out of range")
      )
    await withPool(async (pool) => {
      for (const [text, message] of [
        ["", "the SQL is empty"],
        ["int4\0", "the SQL contains NUL"],
      ] as const) {
        const query = { text, values: [] }
        expect(await execute(pg.query(pool, query, pg.int("n")))).toMatchObject(
          refused("query", message)
        )
        expect(await execute(pg.openCursor(query, pool))).toMatchObject(
          refused("openCursor", message)
        )
        expect(
          await execute(
            pg.transaction(pool, pg.transactionQuery(query, pg.int("n")))
          )
        ).toMatchObject(refused("transactionQuery", message))
      }
      const cursor = await succeed(
        pg.openCursor({ text: "int4", values: [] }, pool)
      )
      expect(await execute(pg.fetch(0, pg.int("n"), cursor))).toMatchObject(
        refused("fetch", "the fetch limit is out of range")
      )
      await succeed(pg.closeCursor(cursor))
    })
  })

  test("the server refuses a text of several statements", () =>
    withPool(async (pool) => {
      expect(
        await execute(
          pg.query(pool, { text: "int4; int4", values: [] }, pg.int("n"))
        )
      ).toMatchObject(driverFailure("query", "42601"))
      expect(await rows(pool, "int4", pg.int("n"))).toEqual([5])
    }))
})

describe("PostgreSQL connections", () => {
  test("a lost idle connection is replaced", () =>
    withPool(async (pool) => {
      expect(await rows(pool, "int4", pg.int("n"))).toEqual([5])
      server.dropConnections()
      await Bun.sleep(50)
      expect(await rows(pool, "int4", pg.int("n"))).toEqual([5])
    }))

  test("a transaction reports its own failure", () =>
    withPool(async (pool) => {
      const start = server.log.length
      for (const [text, code] of [
        ["fail", "42601"],
        ["drop", "POSTGRES_ERROR"],
      ] as const) {
        expect(
          await execute(
            pg.transaction(
              pool,
              pg.transactionQuery({ text, values: [] }, pg.int("n"))
            )
          )
        ).toMatchObject(driverFailure("transactionQuery", code))
        expect(await rows(pool, "int4", pg.int("n"))).toEqual([5])
      }
      expect(server.log.slice(start)).toContain("ROLLBACK")
    }))

  test("a statement that ends the transaction is a failure", () =>
    withPool(async (pool) => {
      const program = (text: string) =>
        pg.transactionQuery({ text, values: [] }, pg.int("n"))
      for (const text of ["COMMIT", "ROLLBACK", "COMMIT AND CHAIN"]) {
        expect(
          await execute(pg.transaction(pool, program(text)))
        ).toMatchObject(driverFailure("transactionQuery", "TRANSACTION_ENDED"))
        expect(await rows(pool, "int4", pg.int("n"))).toEqual([5])
      }
      const start = server.log.length
      await succeed(
        pg.transaction(pool, program("ROLLBACK TO SAVEPOINT before"))
      )
      expect(server.log.slice(start)).toContain("COMMIT")
    }))

  test("a Left rolls back, also when the connection is lost", () =>
    withPool(async (pool) => {
      const program = (
        value: Either<string, number>,
        before: () => Promise<void> = async () => {}
      ): pg.PostgresTransactionProgram<Either<string, number>> => ({
        tag: "TransactionProgram",
        value: () => async () => {
          await before()
          return value
        },
      })
      const refused = { tag: "Left", value: "no" } as const
      const accepted = { tag: "Right", value: 1 } as const
      const ended = async (
        used: pg.PostgresTransactionProgram<Either<string, number>>
      ) => {
        const start = server.log.length
        const value = await succeed(pg.transactionEither(pool, used))
        const log = server.log.slice(start)
        return [value, log.includes("COMMIT"), log.includes("ROLLBACK")]
      }
      expect(await ended(program(refused))).toEqual([refused, false, true])
      expect(await ended(program(accepted))).toEqual([accepted, true, false])
      // Nothing was committed, so the server undoes the changes.
      const lost = program(refused, async () => {
        server.dropConnections()
        await Bun.sleep(50)
      })
      expect((await ended(lost)).slice(0, 2)).toEqual([refused, false])
      expect(await rows(pool, "int4", pg.int("n"))).toEqual([5])
      // `transaction` takes a Left for a success.
      const start = server.log.length
      expect(await succeed(pg.transaction(pool, program(refused)))).toEqual(
        refused
      )
      expect(server.log.slice(start)).toContain("COMMIT")
    }))

  test("a failed commit gives the connection back", () =>
    withPool(async (pool) => {
      const program: pg.PostgresTransactionProgram<string> = {
        tag: "TransactionProgram",
        value: () => async () => {
          server.dropConnections()
          await Bun.sleep(50)
          return "done"
        },
      }
      expect(await execute(pg.transaction(pool, program))).toMatchObject({
        kind: "failure",
        error: { value: { operation: "commit" } },
      })
      expect(await rows(pool, "int4", pg.int("n"))).toEqual([5])
    }))

  test("a cursor ends after its rows, a failure or a lost connection", () =>
    withPool(async (pool) => {
      const open = (text: string) =>
        succeed(pg.openCursor({ text, values: [] }, pool))
      const fetch = (cursor: pg.PostgresCursor) =>
        execute(pg.fetch(2, pg.int("n"), cursor))

      const complete = await open("three")
      expect(await fetch(complete)).toMatchObject({ value: [5, 5] })
      expect(await fetch(complete)).toMatchObject({ value: [5] })
      await succeed(pg.closeCursor(complete))

      const partial = await open("three")
      expect(await fetch(partial)).toMatchObject({ value: [5, 5] })
      await succeed(pg.closeCursor(partial))

      const failed = await open("fail")
      expect(await fetch(failed)).toMatchObject(driverFailure("fetch", "42601"))
      await succeed(pg.closeCursor(failed))

      const unread = await open("fail")
      await Bun.sleep(50)
      await succeed(pg.closeCursor(unread))

      const lost = await open("three")
      expect(await fetch(lost)).toMatchObject({ value: [5, 5] })
      server.dropConnections()
      await Bun.sleep(50)
      expect(await fetch(lost)).toMatchObject({ kind: "failure" })
      await succeed(pg.closeCursor(lost))

      expect(await rows(pool, "int4", pg.int("n"))).toEqual([5])
    }))
})
