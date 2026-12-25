import { Database } from "bun:sqlite"
import { describe, expect, test } from "bun:test"
import * as d1 from "../ts/src/d1"
import { run } from "../ts/src/effect"
import { createProviderD1 } from "../ts/src/provider-d1"
import { ProviderPackageLoader } from "../ts/src/provider-package"
import type { D1Binding, D1BindingStatement } from "./workers/d1"

/** SQLite with the values and the errors that D1 has. */
function database() {
  const sqlite = new Database(":memory:")
  sqlite.run("create table t (id integer primary key, v text not null)")
  const batches: number[] = []
  const all = (sql: string, values: ReadonlyArray<unknown>) => {
    try {
      const results = sqlite.query(sql).all(...(values as string[]))
      const meta = sqlite
        .query("select changes() changes, last_insert_rowid() last_row_id")
        .get() as { changes: number; last_row_id: number }
      return {
        results: results.map((row) =>
          Object.fromEntries(
            Object.entries(row as object).map(([name, value]) => [
              name,
              value instanceof Uint8Array ? [...value] : value,
            ])
          )
        ),
        meta,
      }
    } catch (cause) {
      throw new Error(
        `D1_ERROR: ${(cause as Error).message}: SQLITE_CONSTRAINT (extended: SQLITE_CONSTRAINT_NOTNULL)`
      )
    }
  }
  type Prepared = D1BindingStatement & { now: () => ReturnType<typeof all> }
  const statement = (sql: string, values: unknown[]): Prepared => ({
    bind: (...next) => statement(sql, next),
    all: async () => all(sql, values),
    now: () => all(sql, values),
  })
  const binding: D1Binding = {
    prepare: (sql) => statement(sql, []),
    batch: async (statements) => {
      batches.push(statements.length)
      return sqlite.transaction(() =>
        statements.map((item) => (item as Prepared).now())
      )()
    },
  }
  return { binding, batches }
}

async function open(binding: D1Binding) {
  const module = await import("./workers/d1")
  const { provider, service } = module.createProvider
  const loader = new ProviderPackageLoader("workers", [
    {
      provider,
      service,
      target: "workers",
      module: provider,
      exportName: "provider",
      factoryExportName: "createProvider",
      loadMode: "eager",
      importModule: async () => ({ createProvider: module.createProvider }),
      bindings: binding,
    },
  ])
  await loader.start()
  return { d1: createProviderD1(await loader.load(provider)) }
}

const sql = (text: string, ...values: ReadonlyArray<never>) => ({
  sql: text,
  values,
})
const insert = (value: string | null) => ({
  sql: "insert into t(v) values (?)",
  values: [value],
})
const count = d1.query(sql("select count(*) n from t"), d1.int("n"))

describe("D1 on Workers", () => {
  test("queries and executes with the values of SQLite", async () => {
    const environment = await open(database().binding)
    expect(await run(d1.execute(insert("a")), environment)).toEqual({
      kind: "success",
      value: { changes: 1, lastInsertRowId: 1 },
    })
    const blob = { sql: "select ? b", values: [new Uint8Array([1, 255])] }
    expect(await run(d1.query(blob, d1.bytes("b")), environment)).toEqual({
      kind: "success",
      value: { rows: [new Uint8Array([1, 255])] as never },
    })
  })

  test("rejects an integer that a number cannot hold", async () => {
    const environment = await open(database().binding)
    const query = sql("select 9007199254740993 n")
    expect(await run(d1.query(query, d1.int("n")), environment)).toEqual({
      kind: "failure",
      error: {
        tag: "RowDecodeFailure",
        value: { tag: "IntOutsideRange", value: "n" },
      },
    })
  })

  test("a Float without a fraction reaches the database as a number", async () => {
    const environment = await open(database().binding)
    const query = { sql: "select ? + 0.5 n", values: [d1.floatValue(2)] }
    expect(await run(d1.query(query, d1.float("n")), environment)).toEqual({
      kind: "success",
      value: { rows: [2.5] },
    })
  })

  test("a value or SQL that D1 cannot take fails without running", async () => {
    const environment = await open(database().binding)
    for (const value of [NaN, Infinity, -Infinity]) {
      const bad = { ...insert("a"), values: [d1.floatValue(value)] }
      expect(
        await run(d1.batch([insert("a"), bad]), environment)
      ).toMatchObject({
        kind: "failure",
        error: { tag: "DriverFailure", value: { operation: "batch" } },
      })
    }
    expect(await run(d1.execute(sql("")), environment)).toMatchObject({
      kind: "failure",
      error: { tag: "DriverFailure", value: { operation: "execute" } },
    })
    expect(await run(count, environment)).toEqual({
      kind: "success",
      value: { rows: [0] },
    })
  })

  test("a row id that a number cannot hold is 0", async () => {
    const environment = await open(database().binding)
    const statement = sql("insert into t values (9007199254740993, 'a')")
    expect(await run(d1.execute(statement), environment)).toEqual({
      kind: "success",
      value: { changes: 1, lastInsertRowId: 0 },
    })
  })

  test("a batch returns one result for each statement", async () => {
    const environment = await open(database().binding)
    const result = await run(
      d1.batch([insert("a"), sql("select v from t")]),
      environment
    )
    if (result.kind !== "success") throw new Error("the batch failed")
    expect(result.value.map(({ changes }) => changes)[0]).toBe(1)
    const [, second] = result.value
    if (second === undefined) throw new Error("the result is missing")
    expect(d1.batchRows(d1.string("v"), second)).toEqual({
      tag: "Right",
      value: ["a"],
    })
    expect(d1.batchRows(d1.string("x"), second)).toEqual({
      tag: "Left",
      value: { tag: "MissingColumn", value: "x" },
    })
  })

  test("a failed batch changes nothing and reports the code", async () => {
    const environment = await open(database().binding)
    const failed = await run(d1.batch([insert("a"), insert(null)]), environment)
    expect(failed).toMatchObject({
      kind: "failure",
      error: {
        tag: "DriverFailure",
        value: { operation: "batch", code: "SQLITE_CONSTRAINT_NOTNULL" },
      },
    })
    expect(await run(count, environment)).toEqual({
      kind: "success",
      value: { rows: [0] },
    })
  })

  test("an empty batch does not reach the database", async () => {
    const { binding, batches } = database()
    expect(await run(d1.batch([]), await open(binding))).toEqual({
      kind: "success",
      value: [],
    })
    expect(batches).toEqual([])
  })
})
