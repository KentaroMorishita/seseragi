import { expect, test } from "bun:test"
import { run } from "../src/effect"
import {
  type Postgres,
  type PostgresError,
  type PostgresPool,
  type PostgresTransaction,
  postgresFailure,
  postgresSuccess,
  transaction,
  transactionQuery,
} from "../src/postgres"
import { int as sqliteInt } from "../src/sqlite"

function driverError(
  operation: "commit" | "rollback",
  message: string
): PostgresError {
  return {
    tag: "DriverFailure",
    value: { operation, code: "XX000", message },
  }
}

test("postgres transaction rolls back when commit fails and keeps commit error if rollback succeeds", async () => {
  const calls: string[] = []
  const pool = {} as PostgresPool
  const tx = {} as PostgresTransaction
  const commitError = driverError("commit", "commit failed")
  const postgres: Postgres = {
    openPool: async () => postgresSuccess(pool),
    query: async () =>
      postgresSuccess({ rows: [], rowCount: 0, command: "SELECT" }),
    begin: async () => {
      calls.push("begin")
      return postgresSuccess(tx)
    },
    transactionQuery: async () => {
      calls.push("transactionQuery")
      return postgresSuccess({ rows: [], rowCount: 0, command: "SELECT" })
    },
    commit: async () => {
      calls.push("commit")
      return postgresFailure(commitError)
    },
    rollback: async () => {
      calls.push("rollback")
      return postgresSuccess(undefined)
    },
    openCursor: async () => {
      throw new Error("unused")
    },
    fetch: async () => {
      throw new Error("unused")
    },
    closeCursor: async () => {
      throw new Error("unused")
    },
    closePool: async () => {
      throw new Error("unused")
    },
  }

  const outcome = await run(
    transaction(
      pool,
      transactionQuery({ text: "SELECT 1", values: [] }, (row) => ({
        tag: "Decoded" as const,
        value: row,
      }))
    ),
    { postgres }
  )

  expect(calls).toEqual(["begin", "transactionQuery", "commit", "rollback"])
  expect(outcome).toEqual({ kind: "failure", error: commitError })
})

test("postgres transaction returns rollback error when both commit and rollback fail", async () => {
  const calls: string[] = []
  const pool = {} as PostgresPool
  const tx = {} as PostgresTransaction
  const commitError = driverError("commit", "commit failed")
  const rollbackError = driverError("rollback", "rollback failed")
  const postgres: Postgres = {
    openPool: async () => postgresSuccess(pool),
    query: async () =>
      postgresSuccess({ rows: [], rowCount: 0, command: "SELECT" }),
    begin: async () => {
      calls.push("begin")
      return postgresSuccess(tx)
    },
    transactionQuery: async () => {
      calls.push("transactionQuery")
      return postgresSuccess({ rows: [], rowCount: 0, command: "SELECT" })
    },
    commit: async () => {
      calls.push("commit")
      return postgresFailure(commitError)
    },
    rollback: async () => {
      calls.push("rollback")
      return postgresFailure(rollbackError)
    },
    openCursor: async () => {
      throw new Error("unused")
    },
    fetch: async () => {
      throw new Error("unused")
    },
    closeCursor: async () => {
      throw new Error("unused")
    },
    closePool: async () => {
      throw new Error("unused")
    },
  }

  const outcome = await run(
    transaction(
      pool,
      transactionQuery({ text: "SELECT 1", values: [] }, (row) => ({
        tag: "Decoded" as const,
        value: row,
      }))
    ),
    { postgres }
  )

  expect(calls).toEqual(["begin", "transactionQuery", "commit", "rollback"])
  expect(outcome).toEqual({ kind: "failure", error: rollbackError })
})

test("postgres transaction returns rollback error once when program and rollback both fail", async () => {
  const calls: string[] = []
  const pool = {} as PostgresPool
  const tx = {} as PostgresTransaction
  const queryError = {
    tag: "DriverFailure" as const,
    value: {
      operation: "transactionQuery" as const,
      code: "XX000",
      message: "query failed",
    },
  }
  const rollbackError = driverError("rollback", "rollback failed")
  const postgres: Postgres = {
    openPool: async () => postgresSuccess(pool),
    query: async () =>
      postgresSuccess({ rows: [], rowCount: 0, command: "SELECT" }),
    begin: async () => {
      calls.push("begin")
      return postgresSuccess(tx)
    },
    transactionQuery: async () => {
      calls.push("transactionQuery")
      return postgresFailure(queryError)
    },
    commit: async () => {
      calls.push("commit")
      return postgresSuccess(undefined)
    },
    rollback: async () => {
      calls.push("rollback")
      return postgresFailure(rollbackError)
    },
    openCursor: async () => {
      throw new Error("unused")
    },
    fetch: async () => {
      throw new Error("unused")
    },
    closeCursor: async () => {
      throw new Error("unused")
    },
    closePool: async () => {
      throw new Error("unused")
    },
  }

  const outcome = await run(
    transaction(
      pool,
      transactionQuery({ text: "SELECT 1", values: [] }, (row) => ({
        tag: "Decoded" as const,
        value: row,
      }))
    ),
    { postgres }
  )

  expect(calls).toEqual(["begin", "transactionQuery", "rollback"])
  expect(outcome).toEqual({ kind: "failure", error: rollbackError })
})

test("sqlite int decoder normalizes negative zero to positive zero", () => {
  const decoder = sqliteInt("n")
  if (typeof decoder !== "object" || !("tag" in decoder)) {
    throw new Error("expected Decoder object")
  }
  const result = decoder.value({ n: -0 })
  expect(result.tag).toBe("Decoded")
  if (result.tag === "Decoded") {
    expect(Object.is(result.value, 0)).toBe(true)
  }
})
