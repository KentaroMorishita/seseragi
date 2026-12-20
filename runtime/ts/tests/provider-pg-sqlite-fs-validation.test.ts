import { describe, expect, test } from "bun:test"
import { createEffectExecution } from "../src/effect"
import { createProviderFileSystem } from "../src/provider-filesystem"
import { createProviderPostgres } from "../src/provider-postgres"
import { createProviderSqlite } from "../src/provider-sqlite"

describe("provider-postgres, provider-sqlite, and provider-filesystem validation (#1985)", () => {
  test("postgres query preserves __proto__ column as an own data property", async () => {
    const ctx = createEffectExecution().context
    const row = Object.defineProperty({}, "__proto__", {
      value: "col-val",
      enumerable: true,
    })
    const pg = createProviderPostgres({
      provider: "acme/pg#p",
      service: "seseragi/postgres::Postgres",
      entry: {
        openPool: async () => ({ kind: "success", value: {} }),
        query: async () => ({
          kind: "success",
          value: { command: "SELECT", rowCount: 1, rows: [row] },
        }),
        closePool: async () => ({ kind: "success", value: undefined }),
      },
    })
    const pool = await pg.openPool(
      { connectionString: "postgres://localhost/db", maxConnections: 1 },
      ctx
    )
    if (pool.kind !== "success") throw new Error("expected pool")
    const result = await pg.query(pool.value, { text: "SELECT 1", values: [] }, ctx)
    if (result.kind !== "success") throw new Error("expected success")
    const first = result.value.rows[0] as Record<string, unknown>
    expect(Object.prototype.hasOwnProperty.call(first, "__proto__")).toBe(true)
    expect(Object.getOwnPropertyDescriptor(first, "__proto__")?.value).toBe(
      "col-val"
    )
    expect(Object.getPrototypeOf(first)).toBe(Object.prototype)
  })

  test("sqlite query preserves __proto__ column as an own data property", async () => {
    const ctx = createEffectExecution().context
    const row = Object.defineProperty({}, "__proto__", {
      value: 99,
      enumerable: true,
    })
    const sqlite = createProviderSqlite({
      provider: "acme/sqlite#s",
      service: "seseragi/sqlite::Sqlite",
      entry: {
        openMemory: async () => ({ kind: "success", value: {} }),
        query: async () => ({
          kind: "success",
          value: { rows: [row] },
        }),
        close: async () => ({ kind: "success", value: undefined }),
      },
    })
    const db = await sqlite.openMemory(0, ctx)
    if (db.kind !== "success") throw new Error("expected db")
    const result = await sqlite.query(db.value, { sql: "SELECT 1", values: [] }, ctx)
    if (result.kind !== "success") throw new Error("expected success")
    const first = result.value.rows[0] as Record<string, unknown>
    expect(Object.prototype.hasOwnProperty.call(first, "__proto__")).toBe(true)
    expect(Object.getOwnPropertyDescriptor(first, "__proto__")?.value).toBe(99)
    expect(Object.getPrototypeOf(first)).toBe(Object.prototype)
  })

  test("filesystem metadata rejects negative sizeBytes", async () => {
    const ctx = createEffectExecution().context
    const fs = createProviderFileSystem(
      {
        provider: "acme/fs#f",
        service: "std/fs::FileSystem",
        entry: {
          metadata: async () => ({
            kind: "success",
            value: {
              fileType: "regular-file",
              sizeBytes: -1,
              modifiedNanoseconds: null,
              createdNanoseconds: null,
            },
          }),
        },
      },
      () => "/tmp"
    )
    await expect(fs.metadata("/tmp/a", ctx)).rejects.toThrow()
  })
})
