import { Database } from "bun:sqlite"
import { providerFactoryOf } from "@seseragi/runtime/provider-package"
import {
  createSqliteProvider,
  type DriverDatabase,
  type DriverStatement,
  type DriverValue,
} from "./adapter"

const create = () =>
  createSqliteProvider({
    openMemory: (busyTimeoutMillis) =>
      openDatabase(":memory:", { busyTimeoutMillis }),
    openFile: (config) => openDatabase(config.filename, config),
  })

export const provider = create()
export const createProvider = providerFactoryOf(provider, create)

function openDatabase(
  filename: string,
  options: {
    readonly readOnly?: boolean
    readonly create?: boolean
    readonly busyTimeoutMillis: number
  }
): DriverDatabase {
  const database = new Database(filename, {
    readonly: options.readOnly ?? false,
    readwrite: !(options.readOnly ?? false),
    create: options.create ?? true,
    safeIntegers: true,
    strict: true,
  })
  try {
    database.exec(`PRAGMA busy_timeout = ${options.busyTimeoutMillis}`)
  } catch (cause) {
    database.close()
    throw cause
  }
  return Object.freeze({
    query: (statement) => query(database, statement),
    execute: (statement) => {
      const result = execute(database, statement)
      return Object.freeze({
        changes: result.changes,
        lastInsertRowId: result.lastInsertRowid,
      })
    },
    beginImmediate: () => {
      database.exec("BEGIN IMMEDIATE")
    },
    commit: () => {
      database.exec("COMMIT")
    },
    rollback: () => {
      database.exec("ROLLBACK")
    },
    lastInsertRowId: () => {
      const prepared = database.prepare<{ id: bigint }, []>(
        "SELECT last_insert_rowid() AS id"
      )
      try {
        return prepared.get()?.id ?? 0n
      } finally {
        prepared.finalize()
      }
    },
    inTransaction: () => database.inTransaction,
    close: () => database.close(true),
  })
}

function query(
  database: Database,
  statement: DriverStatement
): ReadonlyArray<unknown> {
  return withPrepared(database, statement, (prepared, values, names) => {
    if (names === undefined) return prepared.all(...values)
    return prepared.values(...values).map((row) => {
      const record = {}
      row.forEach((value, index) => {
        Object.defineProperty(record, names[index] as string, {
          value,
          configurable: true,
          enumerable: true,
          writable: true,
        })
      })
      return record
    })
  })
}

function execute(database: Database, statement: DriverStatement) {
  return withPrepared(database, statement, (prepared, values) =>
    prepared.run(...values)
  )
}

type BoundValue = string | number | null | Uint8Array
type Prepared = ReturnType<typeof prepare>

/**
 * Calls `use` with the prepared statement and the values to bind. The names are
 * those of the columns when the prepared statement does not have them itself.
 */
function withPrepared<Result>(
  database: Database,
  statement: DriverStatement,
  use: (
    prepared: Prepared,
    values: BoundValue[],
    names: ReadonlyArray<string> | undefined
  ) => Result
): Result {
  const values = statement.values.map((value) =>
    isReal(value) ? value.value : value
  )
  let prepared = prepare(database, statement.sql)
  try {
    if (
      statement.sql.includes(";") &&
      hasMoreStatements(prepared.toString(), sqlTokens(statement.sql))
    ) {
      throw new TypeError("The SQL must be one statement")
    }
    if (prepared.paramsCount !== values.length) {
      throw new TypeError(
        `The SQL takes ${prepared.paramsCount} values, but ${values.length} were given`
      )
    }
    let names: ReadonlyArray<string> | undefined
    if (statement.values.some(isReal)) {
      names = prepared.columnNames
      prepared.finalize()
      prepared = prepare(database, castReals(statement))
      const cast = prepared.columnNames
      if (names.every((name, index) => name === cast[index])) names = undefined
    }
    return use(prepared, values, names)
  } finally {
    prepared.finalize()
  }
}

function prepare(database: Database, sql: string) {
  return database.prepare<Record<string, unknown>, BoundValue[]>(sql)
}

function isReal(
  value: DriverValue
): value is Extract<DriverValue, { tag: "Float" }> {
  return (
    typeof value === "object" &&
    value !== null &&
    !(value instanceof Uint8Array)
  )
}

type SqlToken = Readonly<{
  kind: "blank" | "parameter" | "semicolon" | "other"
  text: string
}>

/**
 * Splits SQL only as far as parameters and semicolons can be told from text. A
 * doubled quote inside a string gives two strings, which makes no difference.
 */
function sqlTokens(sql: string): ReadonlyArray<SqlToken> {
  const pattern =
    /(?<blank>[ \t\n\f\r]+|--[^\n]*|\/\*[\s\S]*?(?:\*\/|$))|(?<semicolon>;)|(?<parameter>\?\d*|[$@:#](?:[\w$\u0080-\uffff]|::)+(?:\([^)\s]*\))?)|'[^']*'|"[^"]*"|`[^`]*`|\[[^\]]*\]|[\w$\u0080-\uffff]+|[\s\S]/gu
  let length = 0
  const tokens = [...sql.matchAll(pattern)].map((match): SqlToken => {
    length += match[0].length
    const { blank, semicolon, parameter } = match.groups ?? {}
    const kind =
      blank !== undefined
        ? "blank"
        : semicolon !== undefined
          ? "semicolon"
          : parameter !== undefined
            ? "parameter"
            : "other"
    return { kind, text: match[0] }
  })
  // The regular expression engine may give up on a very long token.
  if (length !== sql.length) throw new TypeError("The SQL is too long to read")
  return tokens
}

/**
 * SQLite prepares the first statement and ignores what follows it. A trigger
 * has semicolons of its own, so the text that SQLite read tells where the
 * first statement ends.
 */
function hasMoreStatements(
  prepared: string,
  tokens: ReadonlyArray<SqlToken>
): boolean {
  let left = sqlTokens(prepared).filter(
    ({ kind }) => kind === "semicolon"
  ).length
  if (left === 0) return false
  const end = tokens.findIndex(({ kind }) => {
    if (kind === "semicolon") left -= 1
    return left === 0
  })
  return tokens
    .slice(end + 1)
    .some(({ kind }) => kind !== "blank" && kind !== "semicolon")
}

/**
 * `bun:sqlite` binds a number without a fraction as an integer. The cast makes
 * it a real, and the plus sign keeps the cast from giving a type to the column
 * that it is compared with.
 */
function castReals(statement: DriverStatement): string {
  const numbers = new Map<string, number>()
  let last = 0
  return sqlTokens(statement.sql)
    .map(({ kind, text }) => {
      if (kind !== "parameter") return text
      const number =
        text === "?"
          ? last + 1
          : text.startsWith("?")
            ? Number(text.slice(1))
            : (numbers.get(text) ?? last + 1)
      if (text !== "?") numbers.set(text, number)
      last = Math.max(last, number)
      const value = statement.values[number - 1]
      return value !== undefined && isReal(value)
        ? `(+CAST(${text} AS REAL))`
        : text
    })
    .join("")
}
