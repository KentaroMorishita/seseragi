import { describe, expect, test } from "bun:test"
import { createEffectExecution } from "../src/effect"
import { createProviderPostgres } from "../src/provider-postgres"
import { createProviderSqlite } from "../src/provider-sqlite"

const success = (value?: unknown) => ({ kind: "success", value })

function entryOf(log: string[], opens: string[], closes: string[]) {
  const entry: Record<string, () => Promise<unknown>> = {
    async rollback() {
      log.push("rollback")
      throw new Error("rollback broke")
    },
  }
  for (const open of opens) entry[open] = async () => success({})
  for (const close of closes) {
    entry[close] = async () => {
      log.push(close)
      return success()
    }
  }
  return entry as never
}

function opened<Value>(
  result: { kind: "success"; value: Value } | { kind: "failure" }
): Value {
  if (result.kind !== "success") throw new Error("not opened")
  return result.value
}

describe("closing goes on after a release that broke (spec 15.29)", () => {
  test("a PostgreSQL pool still closes", async () => {
    const log: string[] = []
    const postgres = createProviderPostgres({
      provider: "test/close#postgres",
      service: "seseragi/postgres::Postgres",
      entry: entryOf(
        log,
        ["openPool", "begin", "openCursor"],
        ["closeCursor", "closePool"]
      ),
    })
    const { context } = createEffectExecution()
    const pool = opened(
      await postgres.openPool(
        { connectionString: "postgres://test", maxConnections: 2 },
        context
      )
    )
    opened(
      await postgres.openCursor(pool, { text: "select 1", values: [] }, context)
    )
    opened(await postgres.begin(pool, context))
    await expect(postgres.closePool(pool, context)).rejects.toThrow(
      "rollback broke"
    )
    expect(log).toEqual(["closeCursor", "rollback", "closePool"])
  })

  test("a SQLite database still closes", async () => {
    const log: string[] = []
    const sqlite = createProviderSqlite({
      provider: "test/close#sqlite",
      service: "seseragi/sqlite::Sqlite",
      entry: entryOf(log, ["openMemory", "begin"], ["close"]),
    })
    const { context } = createEffectExecution()
    const database = opened(await sqlite.openMemory(0, context))
    opened(await sqlite.begin(database, context))
    await expect(sqlite.close(database, context)).rejects.toThrow(
      "rollback broke"
    )
    expect(log).toEqual(["rollback", "close"])
  })
})
