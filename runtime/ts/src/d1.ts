import { type Effect, type EffectContext, fail, run } from "./effect"
import {
  type ServiceResult,
  serviceEffect,
  serviceFailure,
  serviceSuccess,
} from "./service"
import {
  decodeRows,
  type SqliteDecoder,
  type SqliteRow,
  type SqliteRowDecodeError,
  type SqliteStatement,
} from "./sqlite"
import { type Either, Left, Right } from "./sum"

// D1 stores the values of SQLite, so both packages share them.
export {
  bool,
  boolValue,
  bytes,
  bytesValue,
  emptyValues,
  float,
  floatValue,
  int,
  intValue,
  nullValue,
  string,
  textValue,
} from "./sqlite"

export type D1Operation = "query" | "execute" | "batch"
export type D1DriverError = Readonly<{
  operation: D1Operation
  code: string
  message: string
}>
export type D1Error =
  | Readonly<{ tag: "DriverFailure"; value: D1DriverError }>
  | Readonly<{ tag: "RowDecodeFailure"; value: SqliteRowDecodeError }>
export type D1RawQueryResult = Readonly<{ rows: ReadonlyArray<SqliteRow> }>
export type D1QueryResult<Value> = Readonly<{ rows: ReadonlyArray<Value> }>
export type D1ExecuteResult = Readonly<{
  changes: number
  lastInsertRowId: number
}>
export type D1BatchResult = D1RawQueryResult & D1ExecuteResult

export type D1 = Readonly<{
  query: (
    statement: SqliteStatement,
    context: EffectContext
  ) => Promise<ServiceResult<D1Error, D1RawQueryResult>>
  execute: (
    statement: SqliteStatement,
    context: EffectContext
  ) => Promise<ServiceResult<D1Error, D1ExecuteResult>>
  batch: (
    statements: ReadonlyArray<SqliteStatement>,
    context: EffectContext
  ) => Promise<ServiceResult<D1Error, ReadonlyArray<D1BatchResult>>>
}>
export type D1Environment = Readonly<{ d1: D1 }>

export function query<Value>(
  statement: SqliteStatement,
  decoder: SqliteDecoder<Value>
): Effect<D1Environment, D1Error, D1QueryResult<Value>> {
  const raw = serviceEffect<D1Environment, D1Error, D1RawQueryResult>(
    (environment, context) => environment.d1.query(statement, context)
  )
  return async (environment, context) => {
    const result = await run(raw, environment, context)
    if (result.kind === "failure")
      return fail(result.error)(environment, context)
    const rows = decodeRows(result.value.rows, decoder)
    if (rows.tag === "DecodeFailure") {
      return fail<D1Error>(
        Object.freeze({ tag: "RowDecodeFailure", value: rows.value })
      )(environment, context)
    }
    return Object.freeze({ rows: rows.value })
  }
}

export function execute(
  statement: SqliteStatement
): Effect<D1Environment, D1Error, D1ExecuteResult> {
  return serviceEffect((environment, context) =>
    environment.d1.execute(statement, context)
  )
}

export function batch(
  statements: ReadonlyArray<SqliteStatement>
): Effect<D1Environment, D1Error, ReadonlyArray<D1BatchResult>> {
  return serviceEffect((environment, context) =>
    environment.d1.batch(statements, context)
  )
}

export function batchRows<Value>(
  decoder: SqliteDecoder<Value>,
  result: D1BatchResult
): Either<SqliteRowDecodeError, ReadonlyArray<Value>> {
  const rows = decodeRows(result.rows, decoder)
  return rows.tag === "DecodeFailure" ? Left(rows.value) : Right(rows.value)
}

export const d1Success = <Success>(
  value: Success
): ServiceResult<never, Success> => serviceSuccess(value)

export const d1Failure = (error: D1Error): ServiceResult<D1Error, never> =>
  serviceFailure(error)
