//! An in-memory SQLite provider implementing `seseragi/sqlite::Sqlite@1.0`
//! through `seseragi-provider-abi` for native acceptance tests.
use seseragi_provider_abi::{Completion, HandleToken, Outcome, Provider, ProviderError, Value};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

#[derive(Clone)]
enum Cell {
    Null,
    Int(i64),
    Float(f64),
    Text(String),
    Bytes(Vec<u8>),
}

impl Cell {
    fn from_value(value: &Value) -> Result<Self, &'static str> {
        match value {
            Value::Unit => Ok(Self::Null),
            Value::Int(n) => Ok(Self::Int(*n)),
            Value::Float(f) if f.is_finite() => Ok(Self::Float(*f)),
            Value::String(s) => Ok(Self::Text(s.clone())),
            Value::Bytes(b) => Ok(Self::Bytes(b.clone())),
            _ => Err("invalid SQLite bind value"),
        }
    }

    fn to_value(&self) -> Value {
        match self {
            Self::Null => Value::Unit,
            Self::Int(n) => Value::Int(*n),
            Self::Float(f) => Value::Float(*f),
            Self::Text(s) => Value::String(s.clone()),
            Self::Bytes(b) => Value::Bytes(b.clone()),
        }
    }
}

#[derive(Clone, Default)]
struct Table {
    rows: Vec<BTreeMap<String, Cell>>,
}

struct DbInner {
    file: Option<String>,
    read_only: bool,
    committed: BTreeMap<String, Table>,
    staged: Option<BTreeMap<String, Table>>,
    closed: bool,
}

struct DatabaseHandle(Arc<Mutex<DbInner>>);

struct TransactionHandle {
    db: Arc<Mutex<DbInner>>,
    active: Mutex<bool>,
}

type SharedFiles = Arc<Mutex<BTreeMap<String, BTreeMap<String, Table>>>>;

fn done(value: Value) -> Completion {
    Completion::Done(Ok(Outcome::Success(value)))
}

fn fail(operation: &str, code: &str, message: &str) -> Completion {
    Completion::Done(Ok(Outcome::Failure(Value::variant(
        "QueryFailed",
        Value::record([
            ("operation", Value::String(operation.into())),
            ("code", Value::String(code.into())),
            ("message", Value::String(message.into())),
        ]),
    ))))
}

fn defect(message: &str) -> Completion {
    Completion::Done(Err(ProviderError::new(message)))
}

fn parse_statement(input: &Value) -> Option<(String, Vec<Cell>)> {
    let stmt = input.field("statement")?;
    let sql = match stmt.field("sql")? {
        Value::String(s) => s.clone(),
        _ => return None,
    };
    let values = match stmt.field("values")? {
        Value::Array(items) => items
            .iter()
            .map(Cell::from_value)
            .collect::<Result<Vec<_>, _>>()
            .ok()?,
        _ => return None,
    };
    Some((sql, values))
}

fn exec_sql(
    tables: &mut BTreeMap<String, Table>,
    read_only: bool,
    operation: &str,
    sql: &str,
    values: Vec<Cell>,
) -> Completion {
    if sql.contains("/*BUSY*/") {
        return fail(operation, "SQLITE_BUSY", "database is locked");
    }
    if read_only {
        return fail(
            operation,
            "SQLITE_READONLY",
            "attempt to write a readonly database",
        );
    }
    let normalized = sql.trim().to_ascii_lowercase();
    if normalized.starts_with("create table people") {
        tables.entry("people".into()).or_default();
        return done(Value::record([
            ("changes", Value::Int(0)),
            ("lastInsertRowId", Value::Int(0)),
        ]));
    }
    if normalized.starts_with("create table items") {
        tables.entry("items".into()).or_default();
        return done(Value::record([
            ("changes", Value::Int(0)),
            ("lastInsertRowId", Value::Int(0)),
        ]));
    }
    if normalized.starts_with("insert into people") {
        let Some(table) = tables.get_mut("people") else {
            return fail(operation, "SQLITE_ERROR", "no such table: people");
        };
        if values.len() != 3 {
            return fail(
                operation,
                "SQLITE_ERROR",
                "expected 3 bind values for people",
            );
        }
        let row_id = match &values[0] {
            Cell::Int(id) => *id,
            _ => (table.rows.len() as i64) + 1,
        };
        table.rows.push(BTreeMap::from([
            ("id".into(), values[0].clone()),
            ("name".into(), values[1].clone()),
            ("active".into(), values[2].clone()),
        ]));
        return done(Value::record([
            ("changes", Value::Int(1)),
            ("lastInsertRowId", Value::Int(row_id)),
        ]));
    }
    if normalized.starts_with("insert into items") {
        let Some(table) = tables.get_mut("items") else {
            return fail(operation, "SQLITE_ERROR", "no such table: items");
        };
        if values.len() != 4 {
            return fail(
                operation,
                "SQLITE_ERROR",
                "expected 4 bind values for items",
            );
        }
        let row_id = match &values[0] {
            Cell::Int(id) => *id,
            _ => (table.rows.len() as i64) + 1,
        };
        table.rows.push(BTreeMap::from([
            ("id".into(), values[0].clone()),
            ("score".into(), values[1].clone()),
            ("payload".into(), values[2].clone()),
            ("note".into(), values[3].clone()),
        ]));
        return done(Value::record([
            ("changes", Value::Int(1)),
            ("lastInsertRowId", Value::Int(row_id)),
        ]));
    }
    fail(
        operation,
        "SQLITE_ERROR",
        &format!("no such table or unsupported SQL: {sql}"),
    )
}

fn query_sql(tables: &BTreeMap<String, Table>, operation: &str, sql: &str) -> Completion {
    if sql.contains("/*BUSY*/") {
        return fail(operation, "SQLITE_BUSY", "database is locked");
    }
    let trimmed = sql.trim();
    if trimmed == "select_overflow" {
        return done(Value::record([(
            "rows",
            Value::Array(vec![Value::record([(
                "id",
                Value::Float(9_007_199_254_740_992.0),
            )])]),
        )]));
    }
    if trimmed == "select_invalid_cell" {
        return done(Value::record([(
            "rows",
            Value::Array(vec![Value::record([("id", Value::Bool(true))])]),
        )]));
    }
    let normalized = trimmed.to_ascii_lowercase();
    let table_name = if normalized.contains("from people") {
        "people"
    } else if normalized.contains("from items") {
        "items"
    } else {
        return fail(operation, "SQLITE_ERROR", &format!("no such table: {sql}"));
    };
    let Some(table) = tables.get(table_name) else {
        return fail(
            operation,
            "SQLITE_ERROR",
            &format!("no such table: {table_name}"),
        );
    };
    let mut rows = table.rows.clone();
    if normalized.contains("order by id") {
        rows.sort_by_key(|row| match row.get("id") {
            Some(Cell::Int(id)) => *id,
            _ => i64::MAX,
        });
    }
    let encoded = rows
        .into_iter()
        .map(|row| Value::Record(row.into_iter().map(|(k, v)| (k, v.to_value())).collect()))
        .collect();
    done(Value::record([("rows", Value::Array(encoded))]))
}

pub fn sqlite_provider() -> Provider {
    let files: SharedFiles = Arc::new(Mutex::new(BTreeMap::new()));
    let open_files = Arc::clone(&files);
    let close_files = Arc::clone(&files);

    Provider::new()
        .resource("openMemory", move |input, _| match input.as_int() {
            Some(ms) if (0..=0x7fff_ffff).contains(&ms) => done(Value::Handle(HandleToken::new(
                DatabaseHandle(Arc::new(Mutex::new(DbInner {
                    file: None,
                    read_only: false,
                    committed: BTreeMap::new(),
                    staged: None,
                    closed: false,
                }))),
            ))),
            _ => fail("openMemory", "SQLITE_MISUSE", "invalid busy timeout"),
        })
        .resource("openFile", move |input, _| {
            let Some(Value::String(filename)) = input.field("filename") else {
                return fail("openFile", "SQLITE_MISUSE", "missing filename");
            };
            let Some(Value::Bool(read_only)) = input.field("readOnly") else {
                return fail("openFile", "SQLITE_MISUSE", "missing readOnly");
            };
            let Some(Value::Bool(create)) = input.field("create") else {
                return fail("openFile", "SQLITE_MISUSE", "missing create");
            };
            let Some(ms) = input.field("busyTimeoutMillis").and_then(Value::as_int) else {
                return fail("openFile", "SQLITE_MISUSE", "missing busyTimeoutMillis");
            };
            if ms < 0 || ms > 0x7fff_ffff {
                return fail("openFile", "SQLITE_MISUSE", "invalid busyTimeoutMillis");
            }
            if filename == "busy.db" {
                return fail("openFile", "SQLITE_BUSY", "database file is locked");
            }
            let mut store = open_files.lock().unwrap();
            let committed = if let Some(existing) = store.get(filename) {
                existing.clone()
            } else if *create {
                store.insert(filename.clone(), BTreeMap::new());
                BTreeMap::new()
            } else {
                return fail(
                    "openFile",
                    "SQLITE_CANTOPEN",
                    "unable to open database file",
                );
            };
            done(Value::Handle(HandleToken::new(DatabaseHandle(Arc::new(
                Mutex::new(DbInner {
                    file: Some(filename.clone()),
                    read_only: *read_only,
                    committed,
                    staged: None,
                    closed: false,
                }),
            )))))
        })
        .one_shot("query", move |input, _| {
            let Some(Value::Handle(token)) = input.field("database") else {
                return defect("expected database handle");
            };
            let Some(db) = token.get::<DatabaseHandle>() else {
                return fail("query", "RESOURCE_NOT_OWNED", "unknown database handle");
            };
            let Some((sql, _)) = parse_statement(&input) else {
                return defect("invalid statement");
            };
            let guard = db.0.lock().unwrap();
            if guard.closed {
                return fail("query", "RESOURCE_CLOSED", "SQLite database is closed");
            }
            if guard.staged.is_some() {
                return fail(
                    "query",
                    "TRANSACTION_ACTIVE",
                    "SQLite database has an active transaction",
                );
            }
            query_sql(&guard.committed, "query", &sql)
        })
        .one_shot("execute", move |input, _| {
            let Some(Value::Handle(token)) = input.field("database") else {
                return defect("expected database handle");
            };
            let Some(db) = token.get::<DatabaseHandle>() else {
                return fail("execute", "RESOURCE_NOT_OWNED", "unknown database handle");
            };
            let Some((sql, values)) = parse_statement(&input) else {
                return defect("invalid statement");
            };
            let mut guard = db.0.lock().unwrap();
            if guard.closed {
                return fail("execute", "RESOURCE_CLOSED", "SQLite database is closed");
            }
            if guard.staged.is_some() {
                return fail(
                    "execute",
                    "TRANSACTION_ACTIVE",
                    "SQLite database has an active transaction",
                );
            }
            let read_only = guard.read_only;
            exec_sql(&mut guard.committed, read_only, "execute", &sql, values)
        })
        .resource("begin", move |input, _| {
            let Value::Handle(token) = input else {
                return defect("expected database handle");
            };
            let Some(db) = token.get::<DatabaseHandle>() else {
                return fail("begin", "RESOURCE_NOT_OWNED", "unknown database handle");
            };
            let mut guard = db.0.lock().unwrap();
            if guard.closed {
                return fail("begin", "RESOURCE_CLOSED", "SQLite database is closed");
            }
            if guard.staged.is_some() {
                return fail(
                    "begin",
                    "TRANSACTION_ACTIVE",
                    "SQLite database has an active transaction",
                );
            }
            guard.staged = Some(guard.committed.clone());
            done(Value::Handle(HandleToken::new(TransactionHandle {
                db: Arc::clone(&db.0),
                active: Mutex::new(true),
            })))
        })
        .one_shot("transactionQuery", move |input, _| {
            let Some(Value::Handle(token)) = input.field("transaction") else {
                return defect("expected transaction handle");
            };
            let Some(tx) = token.get::<TransactionHandle>() else {
                return fail(
                    "transactionQuery",
                    "RESOURCE_NOT_OWNED",
                    "unknown transaction handle",
                );
            };
            if !*tx.active.lock().unwrap() {
                return fail(
                    "transactionQuery",
                    "RESOURCE_CLOSED",
                    "SQLite transaction is closed",
                );
            }
            let Some((sql, _)) = parse_statement(&input) else {
                return defect("invalid statement");
            };
            let guard = tx.db.lock().unwrap();
            let Some(staged) = &guard.staged else {
                return fail(
                    "transactionQuery",
                    "RESOURCE_CLOSED",
                    "SQLite transaction is closed",
                );
            };
            query_sql(staged, "transactionQuery", &sql)
        })
        .one_shot("transactionExecute", move |input, _| {
            let Some(Value::Handle(token)) = input.field("transaction") else {
                return defect("expected transaction handle");
            };
            let Some(tx) = token.get::<TransactionHandle>() else {
                return fail(
                    "transactionExecute",
                    "RESOURCE_NOT_OWNED",
                    "unknown transaction handle",
                );
            };
            if !*tx.active.lock().unwrap() {
                return fail(
                    "transactionExecute",
                    "RESOURCE_CLOSED",
                    "SQLite transaction is closed",
                );
            }
            let Some((sql, values)) = parse_statement(&input) else {
                return defect("invalid statement");
            };
            let mut guard = tx.db.lock().unwrap();
            let read_only = guard.read_only;
            let Some(staged) = guard.staged.as_mut() else {
                return fail(
                    "transactionExecute",
                    "RESOURCE_CLOSED",
                    "SQLite transaction is closed",
                );
            };
            exec_sql(staged, read_only, "transactionExecute", &sql, values)
        })
        .one_shot("commit", move |input, _| {
            let Value::Handle(token) = input else {
                return defect("expected transaction handle");
            };
            let Some(tx) = token.get::<TransactionHandle>() else {
                return fail("commit", "RESOURCE_NOT_OWNED", "unknown transaction handle");
            };
            let mut active = tx.active.lock().unwrap();
            if !*active {
                return done(Value::Unit);
            }
            let mut guard = tx.db.lock().unwrap();
            if let Some(staged) = guard.staged.take() {
                guard.committed = staged;
            }
            *active = false;
            done(Value::Unit)
        })
        .one_shot("rollback", move |input, _| {
            let Value::Handle(token) = input else {
                return defect("expected transaction handle");
            };
            let Some(tx) = token.get::<TransactionHandle>() else {
                return fail(
                    "rollback",
                    "RESOURCE_NOT_OWNED",
                    "unknown transaction handle",
                );
            };
            let mut active = tx.active.lock().unwrap();
            if !*active {
                return done(Value::Unit);
            }
            let mut guard = tx.db.lock().unwrap();
            guard.staged = None;
            *active = false;
            eprintln!("sqlite-provider: rollback");
            done(Value::Unit)
        })
        .one_shot("close", move |input, _| {
            let Value::Handle(token) = input else {
                return defect("expected database handle");
            };
            let Some(db) = token.get::<DatabaseHandle>() else {
                return fail("close", "RESOURCE_NOT_OWNED", "unknown database handle");
            };
            let mut guard = db.0.lock().unwrap();
            if !guard.closed {
                guard.staged = None;
                if let Some(filename) = &guard.file {
                    if !guard.read_only {
                        close_files
                            .lock()
                            .unwrap()
                            .insert(filename.clone(), guard.committed.clone());
                    }
                }
                guard.closed = true;
                eprintln!("sqlite-provider: close");
            }
            done(Value::Unit)
        })
}
