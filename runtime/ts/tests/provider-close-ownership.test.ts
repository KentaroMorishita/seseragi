import { describe, expect, test } from "bun:test"
import { createEffectExecution } from "../src/effect"
import { createProviderHttpServer } from "../src/provider-http-server"
import { createProviderPostgres } from "../src/provider-postgres"
import { createProviderSqlite } from "../src/provider-sqlite"

const success = (value?: unknown) => ({ kind: "success", value })

function opened<Value>(
  result: { kind: "success"; value: Value } | { kind: "failure" }
): Value {
  if (result.kind !== "success") throw new Error("not opened")
  return result.value
}

async function expectScopeWaitsForClose(
  start: (closeImpl: () => Promise<unknown>) => Promise<{
    scope: ReturnType<typeof createEffectExecution>
    closePromise: Promise<unknown>
  }>
) {
  let resolveClose: (value: unknown) => void = () => {}
  let closeFinished = false
  let scopeFinishedWhileClosePending = false
  const { scope, closePromise } = await start(
    () =>
      new Promise((resolve) => {
        resolveClose = resolve
      })
  )
  const trackedClose = closePromise.then(() => {
    closeFinished = true
  })
  const scopeClose = scope.close().then(() => {
    scopeFinishedWhileClosePending = !closeFinished
  })
  await new Promise((resolve) => setTimeout(resolve, 15))
  expect(scopeFinishedWhileClosePending).toBe(false)
  resolveClose(success())
  await Promise.all([trackedClose, scopeClose])
  expect(closeFinished).toBe(true)
  expect(scopeFinishedWhileClosePending).toBe(false)
}

describe("provider close keeps scope ownership until completion", () => {
  test("HttpServer scope close waits for pending close", async () => {
    await expectScopeWaitsForClose(async (closeImpl) => {
      const scope = createEffectExecution()
      const server = createProviderHttpServer({
        provider: "test/http#server",
        service: "std/http/server::HttpServer",
        entry: {
          listen: async () => success({}),
          close: closeImpl,
        } as never,
      })
      const handle = opened(
        await server.listen(
          {
            port: 0,
            handler: async () => ({
              status: 200,
              headers: [],
              body: new Uint8Array(),
            }),
          },
          scope.context
        )
      )
      return { scope, closePromise: server.close(handle, scope.context) }
    })
  })

  test("Postgres pool scope close waits for pending closePool", async () => {
    await expectScopeWaitsForClose(async (closeImpl) => {
      const scope = createEffectExecution()
      const postgres = createProviderPostgres({
        provider: "test/postgres#pool",
        service: "seseragi/postgres::Postgres",
        entry: {
          openPool: async () => success({}),
          closePool: closeImpl,
        } as never,
      })
      const pool = opened(
        await postgres.openPool(
          { connectionString: "postgres://test", maxConnections: 1 },
          scope.context
        )
      )
      return { scope, closePromise: postgres.closePool(pool, scope.context) }
    })
  })

  test("Postgres cursor scope close waits for pending closeCursor independently of pool", async () => {
    await expectScopeWaitsForClose(async (closeImpl) => {
      const poolScope = createEffectExecution()
      const cursorScope = createEffectExecution()
      const postgres = createProviderPostgres({
        provider: "test/postgres#cursor",
        service: "seseragi/postgres::Postgres",
        entry: {
          openPool: async () => success({}),
          openCursor: async () => success({}),
          closeCursor: closeImpl,
          closePool: async () => success(),
        } as never,
      })
      const pool = opened(
        await postgres.openPool(
          { connectionString: "postgres://test", maxConnections: 1 },
          poolScope.context
        )
      )
      const cursor = opened(
        await postgres.openCursor(
          pool,
          { text: "select 1", values: [] },
          cursorScope.context
        )
      )
      return {
        scope: cursorScope,
        closePromise: postgres.closeCursor(cursor, cursorScope.context),
      }
    })
  })

  test("SQLite database scope close waits for pending close", async () => {
    await expectScopeWaitsForClose(async (closeImpl) => {
      const scope = createEffectExecution()
      const sqlite = createProviderSqlite({
        provider: "test/sqlite#db",
        service: "seseragi/sqlite::Sqlite",
        entry: {
          openMemory: async () => success({}),
          close: closeImpl,
        } as never,
      })
      const database = opened(await sqlite.openMemory(0, scope.context))
      return { scope, closePromise: sqlite.close(database, scope.context) }
    })
  })
})
