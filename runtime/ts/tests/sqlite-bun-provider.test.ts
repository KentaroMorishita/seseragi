import { Database } from "bun:sqlite"
import { afterAll, expect, mock, test } from "bun:test"
import { createEffectExecution, type Effect, run } from "../src/effect"
import * as providerAbi from "../src/provider"
import * as providerPackage from "../src/provider-package"
import { createProviderSqlite } from "../src/provider-sqlite"
import { serviceFailure } from "../src/service"
import * as sqlite from "../src/sqlite"
import type { Either } from "../src/sum"

// The CLI puts the provider in a package that imports the runtime by name.
mock.module("@seseragi/runtime/provider", () => providerAbi)
mock.module("@seseragi/runtime/provider-package", () => providerPackage)
const loader = new providerPackage.ProviderPackageLoader("bun-process", [
  {
    provider: "seseragi/runtime-sqlite#bun",
    service: "seseragi/sqlite::Sqlite",
    target: "bun-process",
    module: "seseragi/runtime-sqlite/bun",
    exportName: "provider",
    loadMode: "lazy",
    importModule: () => import("../../providers/sqlite/bun"),
  },
])

const execution = createEffectExecution()
const environment = {
  sqlite: createProviderSqlite(
    await loader.load("seseragi/runtime-sqlite#bun")
  ),
}
afterAll(() => execution.close())

function outcome<Value>(
  effect: Effect<sqlite.SqliteEnvironment, sqlite.SqliteError, Value>
) {
  return run(effect, environment, execution.context)
}

async function open(): Promise<sqlite.SqliteDatabase> {
  const opened = await outcome(sqlite.openMemory(100))
  if (opened.kind === "failure") throw new Error("the database did not open")
  return opened.value
}

const row: sqlite.SqliteDecoder<sqlite.SqliteRow> = (value) => ({
  tag: "Decoded",
  value,
})

async function select(
  database: sqlite.SqliteDatabase,
  sql: string,
  values: ReadonlyArray<sqlite.SqliteValue> = []
) {
  const result = await outcome(sqlite.query(database, { sql, values }, row))
  return result.kind === "success" ? result.value.rows : result.error
}

const failed = (operation: string, message: string, code = expect.anything()) =>
  expect.objectContaining({
    tag: "DriverFailure",
    value: { operation, code, message: expect.stringContaining(message) },
  })

test("a Float without a fraction stays a real", async () => {
  const database = await open()
  const three = sqlite.floatValue(3)
  const int = sqlite.intValue(3)
  expect(await select(database, "select ? / 2 as x", [three])).toEqual([
    { x: 1.5 },
  ])
  expect(await select(database, "select ? / 2 as x", [int])).toEqual([{ x: 1 }])
  // Only the parameters that take a Float change, whatever their form is.
  expect(
    await select(
      database,
      "select typeof(?) a, '?' b, typeof(:n) c, typeof(?) d, typeof(:n) e -- ?",
      [int, three, int]
    )
  ).toEqual([{ a: "integer", b: "?", c: "real", d: "integer", e: "real" }])
  expect(
    await select(database, "select typeof(?2) a, typeof(?1) b", [int, three])
  ).toEqual([{ a: "real", b: "integer" }])
  // The name of the column does not show the cast.
  expect(await select(database, "select ?, 1 as one", [three])).toEqual([
    { "?": 3, one: 1 },
  ])
  // The parameter does not turn a text column into a number.
  expect(
    await select(
      database,
      "select t = ? as same from (select cast('3' as text) as t)",
      [three]
    )
  ).toEqual([{ same: 0 }])
})

test("a statement and its values must match", async () => {
  const database = await open()
  await outcome(
    sqlite.execute(database, { sql: "create table t (a)", values: [] })
  )
  const execute = async (
    sql: string,
    values: ReadonlyArray<sqlite.SqliteValue> = []
  ) => {
    const result = await outcome(sqlite.execute(database, { sql, values }))
    return result.kind === "success" ? result.value : result.error
  }
  const two = "insert into t values (1); insert into t values (2)"
  expect(await execute(two)).toEqual(failed("execute", "one statement"))
  expect(await select(database, "select 1; select 2")).toEqual(
    failed("query", "one statement")
  )
  expect(await select(database, "select count(*) n from t")).toEqual([{ n: 0 }])
  expect(await select(database, "select ';' a; /* ; */ -- end ;")).toEqual([
    { a: ";" },
  ])
  const trigger =
    "create trigger g after insert on t begin select 1; select 2; end"
  expect(await execute(`${trigger}; select 1`)).toEqual(
    failed("execute", "one statement")
  )
  expect(await execute(`${trigger};`)).toMatchObject({ changes: 0 })

  const long = `'${"it''s ".repeat(100_000)}' /*${"; ".repeat(500_000)}*/`
  const three = [sqlite.floatValue(3)]
  expect(
    await select(database, `select length(${long}) n, ? x`, three)
  ).toEqual([{ n: 500_000, x: 3 }])
  expect(await select(database, `select ${long}; select 2`)).toEqual(
    failed("query", "one statement")
  )

  expect(await select(database, "select 1", [1])).toEqual(
    failed("query", "takes 0 values, but 1")
  )
  expect(await select(database, "select ?")).toEqual(
    failed("query", "takes 1 values, but 0")
  )
  expect(await select(database, "")).toEqual(failed("query", "empty"))
  expect(await select(database, " -- none")).toEqual(failed("query", "Invalid"))
  expect(await select(database, "select 1\0; select 2")).toEqual(
    failed("query", "NUL")
  )
  expect(await select(database, "select ?", [Number.NaN])).toEqual(
    failed("query", "NaN")
  )
})

test("a value outside the range of Int does not stop the program", async () => {
  const database = await open()
  const sql = "select 9007199254740993 as big, 1 as small, 9e999 as infinite"
  const decode = async <Value>(decoder: sqlite.SqliteDecoder<Value>) => {
    const result = await outcome(
      sqlite.query(database, { sql, values: [] }, decoder)
    )
    return result.kind === "success" ? result.value.rows : result.error
  }
  expect(await decode(sqlite.int("small"))).toEqual([1])
  expect(await decode(sqlite.int("big"))).toEqual({
    tag: "RowDecodeFailure",
    value: { tag: "IntOutsideRange", value: "big" },
  })
  expect(await decode(sqlite.float("big"))).toEqual([9007199254740992])
  expect(await decode(sqlite.float("infinite"))).toEqual({
    tag: "RowDecodeFailure",
    value: { tag: "UnexpectedColumnType", value: "infinite" },
  })
  expect(
    await select(database, "select ? > 1 as x", [Number.POSITIVE_INFINITY])
  ).toEqual([{ x: 1 }])

  const execute = async (sql: string) => {
    const result = await outcome(sqlite.execute(database, { sql, values: [] }))
    return result.kind === "success" ? result.value : result.error
  }
  await execute("create table t (a)")
  expect(
    await execute("insert into t (rowid, a) values (9007199254740993, 1)")
  ).toEqual(failed("execute", "was inserted"))
  // SQLite still reports that rowid for the statements that follow.
  expect(await execute("update t set a = 2")).toEqual({
    changes: 1,
    lastInsertRowId: 0,
  })
  // A query can insert as well.
  await select(
    database,
    "insert into t (rowid, a) values (9007199254740995, 1) returning a"
  )
  expect(await execute("update t set a = 3")).toEqual({
    changes: 2,
    lastInsertRowId: 0,
  })
})

test("a database configuration that SQLite cannot take is a failure", async () => {
  const config = {
    filename: "a.db",
    readOnly: false,
    create: true,
    busyTimeoutMillis: 1,
  }
  for (const [change, message] of [
    [{ readOnly: true }, "read-only"],
    [{ filename: "" }, "empty"],
    [{ filename: ":memory:" }, "openMemory"],
    [{ filename: "a\0b" }, "NUL"],
    [{ busyTimeoutMillis: -1 }, "timeout"],
  ] as const) {
    const opened = await outcome(sqlite.openFile({ ...config, ...change }))
    expect(opened.kind === "failure" && opened.error).toEqual(
      failed("openFile", message)
    )
  }
  const opened = await outcome(sqlite.openMemory(-1))
  expect(opened.kind === "failure" && opened.error).toEqual(
    failed("openMemory", "timeout")
  )
})

test("a database works on after a statement ends its transaction", async () => {
  const database = await open()
  const execute = (sql: string) =>
    outcome(sqlite.execute(database, { sql, values: [] }))
  await execute("create table t (a unique)")
  await execute("insert into t values (1)")
  const step = (sql: string) => sqlite.transactionExecute({ sql, values: [] })
  for (const [sql, message] of [
    ["commit", "ended the SQLite transaction"],
    ["rollback", "ended the SQLite transaction"],
    ["insert or rollback into t values (1)", "UNIQUE constraint failed"],
  ] as const) {
    const result = await outcome(
      sqlite.transaction(
        database,
        sqlite.transactionThen(
          sqlite.transactionThen(step("insert into t values (2)"), step(sql)),
          step("insert into t values (3)")
        )
      )
    )
    expect(result.kind === "failure" && result.error).toEqual(
      failed("transactionExecute", message)
    )
    // Nothing runs outside the transaction that the program asked for.
    expect(await select(database, "select a from t where a = 3")).toEqual([])
    await execute("delete from t where a = 2")
  }
  const after = await outcome(
    sqlite.transaction(database, step("insert into t values (4)"))
  )
  expect(after.kind).toBe("success")
  expect((await outcome(sqlite.close(database))).kind).toBe("success")
})

test("a Left rolls back, and a rollback that fails is the failure", async () => {
  const database = await open()
  await outcome(
    sqlite.execute(database, { sql: "create table t (a)", values: [] })
  )
  const program = (
    a: number,
    value: Either<string, number>
  ): sqlite.SqliteTransactionProgram<Either<string, number>> => ({
    tag: "TransactionProgram",
    value: (transaction) => async (environment, context) => {
      const statement = { sql: `insert into t values (${a})`, values: [] }
      await run(
        sqlite.transactionExecute(statement).value(transaction),
        environment,
        context
      )
      return value
    },
  })
  const refused = { tag: "Left", value: "no" } as const
  const accepted = { tag: "Right", value: 2 } as const
  const either = (used: ReturnType<typeof program>) =>
    outcome(sqlite.transactionEither(database, used))
  expect(await either(program(1, refused))).toMatchObject({ value: refused })
  expect(await either(program(2, accepted))).toMatchObject({ value: accepted })
  // `transaction` takes a Left for a success.
  await outcome(sqlite.transaction(database, program(3, refused)))
  expect(await select(database, "select a from t order by a")).toEqual([
    { a: 2 },
    { a: 3 },
  ])
  const error = {
    tag: "DriverFailure",
    value: { operation: "rollback", code: "SQLITE_IOERR", message: "disk" },
  } as const
  const broken = {
    sqlite: {
      ...environment.sqlite,
      rollback: async () => serviceFailure(error),
    },
  }
  expect(
    await run(
      sqlite.transactionEither(database, program(4, refused)),
      broken,
      execution.context
    )
  ).toMatchObject({ kind: "failure", error })
})

test("the driver still binds a number without a fraction as an integer", () => {
  // When this fails, the provider can bind a real without the cast.
  const database = new Database(":memory:")
  expect(database.prepare("select typeof(?) as t").get(3)).toEqual({
    t: "integer",
  })
  database.close()
})
