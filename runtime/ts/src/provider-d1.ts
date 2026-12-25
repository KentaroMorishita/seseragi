import {
  type D1,
  type D1BatchResult,
  type D1Error,
  type D1ExecuteResult,
  type D1Operation,
  type D1RawQueryResult,
  d1Failure,
  d1Success,
} from "./d1"
import { type EffectContext, throwIfCancelled } from "./effect"
import {
  invokeProviderOperation,
  ProviderCodecRegistry,
  type ProviderOperationContract,
} from "./provider"
import type { LoadedProviderEntry } from "./provider-package"
import type { ServiceResult } from "./service"
import type { SqliteColumnValue, SqliteRow, SqliteStatement } from "./sqlite"

const service = "seseragi/d1::D1"
const named = (name: string) =>
  Object.freeze({ kind: "named", identity: `seseragi/d1::${name}` } as const)
const array = (items: ReturnType<typeof named>) =>
  Object.freeze({ kind: "array", items } as const)
const statementType = named("Statement")
const queryResultType = named("RawQueryResult")
const executeResultType = named("ExecuteResult")
const batchResultType = named("BatchResult")
const errorType = named("Error")
const operation = (
  name: D1Operation,
  input: ProviderOperationContract["input"],
  success: ProviderOperationContract["success"]
): ProviderOperationContract =>
  Object.freeze({
    identity: `${service}#${name}`,
    kind: "one-shot",
    input,
    success,
    failure: errorType,
  })
const contracts = /* @__PURE__ */ Object.freeze({
  query: operation("query", statementType, queryResultType),
  execute: operation("execute", statementType, executeResultType),
  batch: operation("batch", array(statementType), array(batchResultType)),
})
const codec = <Value>(
  type: ReturnType<typeof named>,
  snapshot: (value: unknown) => Value
) => ({ identity: type.identity, encode: snapshot, decode: snapshot })
const codecs = new ProviderCodecRegistry([
  codec(statementType, snapshotStatement),
  codec(queryResultType, snapshotQueryResult),
  codec(executeResultType, snapshotExecuteResult),
  codec(batchResultType, snapshotBatchResult),
  {
    identity: errorType.identity,
    encode: (value) => value,
    decode: decodeError,
  },
])

export function createProviderD1(loaded: LoadedProviderEntry): D1 {
  if (loaded.service !== service) {
    throw new TypeError(`resolved provider does not implement ${service}`)
  }
  async function invoke<Success>(
    contract: ProviderOperationContract,
    input: unknown,
    context: EffectContext
  ): Promise<ServiceResult<D1Error, Success>> {
    const outcome = await invokeProviderOperation({
      provider: loaded.provider,
      service: loaded.service,
      operation: contract,
      entry: loaded.entry,
      input,
      codecs,
      context,
    })
    throwIfCancelled(context)
    if (outcome.kind === "defect") throw outcome.defect
    return outcome.kind === "failure"
      ? d1Failure(outcome.failure as D1Error)
      : d1Success(outcome.value as Success)
  }
  return Object.freeze({
    query: (statement: SqliteStatement, context: EffectContext) =>
      invoke<D1RawQueryResult>(contracts.query, statement, context),
    execute: (statement: SqliteStatement, context: EffectContext) =>
      invoke<D1ExecuteResult>(contracts.execute, statement, context),
    async batch(
      statements: ReadonlyArray<SqliteStatement>,
      context: EffectContext
    ) {
      // D1 rejects a batch without statements.
      if (statements.length === 0) {
        return d1Success<ReadonlyArray<D1BatchResult>>(Object.freeze([]))
      }
      const result = await invoke<ReadonlyArray<D1BatchResult>>(
        contracts.batch,
        statements,
        context
      )
      if (
        result.kind === "success" &&
        result.value.length !== statements.length
      ) {
        throw new TypeError("D1 batch must return one result per statement")
      }
      return result
    },
  })
}

function rows(value: unknown): ReadonlyArray<SqliteRow> {
  if (!Array.isArray(value)) throw new TypeError("D1 rows are invalid")
  return Object.freeze(value.map(snapshotRow))
}

function changes(result: Record<string, unknown>): D1ExecuteResult {
  if (
    !Number.isSafeInteger(result.changes) ||
    (result.changes as number) < 0 ||
    !Number.isSafeInteger(result.lastInsertRowId)
  ) {
    throw new TypeError("D1 execute result is invalid")
  }
  return Object.freeze({
    changes: result.changes as number,
    lastInsertRowId: result.lastInsertRowId as number,
  })
}

function snapshotQueryResult(value: unknown): D1RawQueryResult {
  return Object.freeze({ rows: rows(dataRecord(value, ["rows"]).rows) })
}

function snapshotExecuteResult(value: unknown): D1ExecuteResult {
  return changes(dataRecord(value, ["changes", "lastInsertRowId"]))
}

function snapshotBatchResult(value: unknown): D1BatchResult {
  const result = dataRecord(value, ["rows", "changes", "lastInsertRowId"])
  return Object.freeze({ rows: rows(result.rows), ...changes(result) })
}

function decodeError(value: unknown): D1Error {
  const error = dataRecord(value, ["code", "message", "operation", "tag"])
  if (
    error.tag !== "QueryFailed" ||
    !["query", "execute", "batch"].includes(error.operation as string) ||
    typeof error.code !== "string" ||
    typeof error.message !== "string"
  ) {
    throw new TypeError("D1 failure is invalid")
  }
  return Object.freeze({
    tag: "DriverFailure",
    value: Object.freeze({
      operation: error.operation as D1Operation,
      code: error.code,
      message: error.message,
    }),
  })
}

function snapshotStatement(value: unknown): SqliteStatement {
  const statement = dataRecord(value, ["sql", "values"])
  if (typeof statement.sql !== "string" || !Array.isArray(statement.values)) {
    throw new TypeError("D1 statement is invalid")
  }
  return Object.freeze({
    sql: statement.sql,
    values: Object.freeze(statement.values.map(snapshotBoundValue)),
  })
}

function snapshotRow(value: unknown): SqliteRow {
  if (!isPlainRecord(value)) throw new TypeError("D1 row must be a record")
  const row: Record<string, SqliteColumnValue> = {}
  for (const key of Reflect.ownKeys(value)) {
    if (typeof key !== "string") throw new TypeError("D1 row key is invalid")
    const descriptor = Object.getOwnPropertyDescriptor(value, key)
    if (
      descriptor === undefined ||
      !("value" in descriptor) ||
      !descriptor.enumerable
    ) {
      throw new TypeError("D1 row fields must be enumerable data values")
    }
    Object.defineProperty(row, key, {
      enumerable: true,
      writable: true,
      configurable: true,
      value: snapshotValue(descriptor.value),
    })
  }
  return Object.freeze(row)
}

/** D1 binds every number as a real, so a `Float` needs no mark of its own. */
function snapshotBoundValue(
  value: unknown
): string | number | null | Uint8Array {
  if (!isPlainRecord(value)) return snapshotValue(value)
  const real = dataRecord(value, ["tag", "value"])
  if (real.tag !== "Float" || typeof real.value !== "number")
    throw new TypeError("D1 value is outside the declared boundary")
  return real.value
}

function snapshotValue(value: unknown): string | number | null | Uint8Array {
  if (
    value === null ||
    typeof value === "string" ||
    typeof value === "number"
  ) {
    return value
  }
  if (value instanceof Uint8Array) return new Uint8Array(value)
  throw new TypeError("D1 value is outside the declared boundary")
}

function dataRecord(
  value: unknown,
  keys: ReadonlyArray<string>
): Record<string, unknown> {
  if (!isPlainRecord(value)) throw new TypeError("D1 value must be a record")
  const actual = Reflect.ownKeys(value)
  if (
    actual.length !== keys.length ||
    actual.some((key) => typeof key !== "string" || !keys.includes(key))
  ) {
    throw new TypeError("D1 record shape is invalid")
  }
  const record: Record<string, unknown> = {}
  for (const key of keys) {
    const descriptor = Object.getOwnPropertyDescriptor(value, key)
    if (
      descriptor === undefined ||
      !("value" in descriptor) ||
      !descriptor.enumerable
    ) {
      throw new TypeError("D1 fields must be enumerable data values")
    }
    record[key] = descriptor.value
  }
  return record
}

function isPlainRecord(value: unknown): value is Record<string, unknown> {
  return (
    typeof value === "object" &&
    value !== null &&
    [Object.prototype, null].includes(Object.getPrototypeOf(value))
  )
}
