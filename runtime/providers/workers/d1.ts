import {
  type ProviderResult,
  providerRuntimeAbi,
} from "@seseragi/runtime/provider"
import {
  defineProviderFactory,
  defineProviderPackage,
} from "@seseragi/runtime/provider-package"

type Value = string | number | null | Uint8Array
type Statement = Readonly<{ sql: string; values: ReadonlyArray<Value> }>

/** The part of a `D1Database` that this provider uses. */
export interface D1Binding {
  prepare(sql: string): D1BindingStatement
  batch(statements: D1BindingStatement[]): Promise<D1BindingResult[]>
}
export interface D1BindingStatement {
  bind(...values: unknown[]): D1BindingStatement
  all(): Promise<D1BindingResult>
}
export interface D1BindingResult {
  results: unknown[]
  meta: { changes: number; last_row_id: number }
}

const identity = {
  abi: providerRuntimeAbi,
  provider: "seseragi/runtime-workers#d1",
  service: "seseragi/d1::D1",
  targets: ["workers"],
} as const

const entry = (binding: () => D1Binding) => {
  const prepare = ({ sql, values }: Statement) => {
    // D1 would store NULL without an error.
    if (
      values.some(
        (value) => typeof value === "number" && !Number.isFinite(value)
      )
    )
      throw new Error("D1 cannot take NaN or an infinity")
    const statement = binding().prepare(sql)
    return values.length === 0 ? statement : statement.bind(...values)
  }
  const operation =
    (name: string, call: (input: never) => Promise<unknown>) =>
    async (input: unknown): Promise<ProviderResult> => {
      try {
        return { kind: "success", value: await call(input as never) }
      } catch (cause) {
        return failure(name, cause)
      }
    }
  return defineProviderPackage({
    ...identity,
    operations: {
      query: operation("query", async (statement: Statement) => ({
        rows: rows(await prepare(statement).all()),
      })),
      execute: operation("execute", async (statement: Statement) =>
        changes(await prepare(statement).all())
      ),
      batch: operation("batch", async (statements: ReadonlyArray<Statement>) =>
        (await binding().batch(statements.map(prepare))).map((result) => ({
          rows: rows(result),
          ...changes(result),
        }))
      ),
    },
  })
}

/** Without a binding there is no database: only `createProvider` has one. */
export const provider = entry(() => {
  throw new TypeError("D1 needs a binding of the host")
})

export const createProvider = defineProviderFactory<D1Binding>({
  ...identity,
  create: (database) => entry(() => database),
})

/**
 * D1 rounds a row id that a number cannot hold, and repeats the last one for
 * statements that insert nothing. A failure here would hide their changes.
 */
const changes = ({ meta }: D1BindingResult) => ({
  changes: meta.changes,
  lastInsertRowId: Number.isSafeInteger(meta.last_row_id)
    ? meta.last_row_id
    : 0,
})

const rows = ({ results }: D1BindingResult) => results.map(row)

/** D1 returns a BLOB as an array of numbers. */
const row = (value: unknown) =>
  typeof value === "object" && value !== null
    ? Object.fromEntries(
        Object.entries(value).map(([column, item]) => [
          column,
          Array.isArray(item) ? Uint8Array.from(item) : item,
        ])
      )
    : value

/** D1 reports the code of SQLite only as a part of the message. */
function failure(operation: string, cause: unknown): ProviderResult {
  const text = cause instanceof Error ? cause.message : "D1 failed"
  const message = text.replace(/^D1_ERROR: /, "")
  const codes = message.match(/\bSQLITE_[A-Z_]+\b/g)
  return {
    kind: "failure",
    failure: Object.freeze({
      tag: "QueryFailed",
      operation,
      code: codes?.at(-1) ?? "D1_ERROR",
      message,
    }),
  }
}
