//! An in-memory PostgreSQL provider implementing `seseragi/postgres::Postgres@1.1`
//! through `seseragi-provider-abi` for native acceptance tests.
use seseragi_provider_abi::{Completion, HandleToken, Outcome, Provider, ProviderError, Value};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

#[derive(Clone)]
enum Cell {
    Null,
    Int(i64),
    Float(f64),
    Bool(bool),
    Text(String),
    Bytes(Vec<u8>),
}

impl Cell {
    fn from_value(value: &Value) -> Result<Self, &'static str> {
        match value {
            Value::Unit => Ok(Self::Null),
            Value::Int(n) => Ok(Self::Int(*n)),
            Value::Float(f) if f.is_finite() => Ok(Self::Float(*f)),
            Value::Bool(b) => Ok(Self::Bool(*b)),
            Value::String(s) => Ok(Self::Text(s.clone())),
            Value::Bytes(b) => Ok(Self::Bytes(b.clone())),
            _ => Err("invalid PostgreSQL bind value"),
        }
    }

    fn to_value(&self) -> Value {
        match self {
            Self::Null => Value::Unit,
            Self::Int(n) => Value::Int(*n),
            Self::Float(f) => Value::Float(*f),
            Self::Bool(b) => Value::Bool(*b),
            Self::Text(s) => Value::String(s.clone()),
            Self::Bytes(b) => Value::Bytes(b.clone()),
        }
    }
}

#[derive(Clone)]
struct PoolData {
    people: Vec<BTreeMap<String, Cell>>,
    items: Vec<BTreeMap<String, Cell>>,
    next_id: i64,
    closed: bool,
}

impl PoolData {
    fn initial() -> Self {
        Self {
            people: vec![
                BTreeMap::from([
                    ("id".into(), Cell::Int(1)),
                    ("name".into(), Cell::Text("Ada".into())),
                    ("active".into(), Cell::Bool(true)),
                ]),
                BTreeMap::from([
                    ("id".into(), Cell::Int(2)),
                    ("name".into(), Cell::Text("Grace".into())),
                    ("active".into(), Cell::Bool(false)),
                ]),
            ],
            items: Vec::new(),
            next_id: 3,
            closed: false,
        }
    }
}

struct PoolHandle(Arc<Mutex<PoolData>>);

struct TransactionHandle {
    pool: Arc<Mutex<PoolData>>,
    staged: Mutex<Option<PoolData>>,
}

struct CursorHandle {
    rows: Mutex<Vec<BTreeMap<String, Cell>>>,
    offset: Mutex<usize>,
    closed: Mutex<bool>,
}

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

fn parse_query(input: &Value) -> Option<(String, Vec<Cell>)> {
    let query = input.field("query")?;
    let text = match query.field("text")? {
        Value::String(s) => s.clone(),
        _ => return None,
    };
    let values = match query.field("values")? {
        Value::Array(items) => items
            .iter()
            .map(Cell::from_value)
            .collect::<Result<Vec<_>, _>>()
            .ok()?,
        _ => return None,
    };
    Some((text, values))
}

fn encode_rows(rows: &[BTreeMap<String, Cell>]) -> Value {
    Value::Array(
        rows.iter()
            .map(|row| Value::Record(row.iter().map(|(k, v)| (k.clone(), v.to_value())).collect()))
            .collect(),
    )
}

fn run_query(data: &mut PoolData, operation: &str, sql: &str, values: Vec<Cell>) -> Completion {
    let trimmed = sql.trim();
    if trimmed == "select_overflow" {
        return done(Value::record([
            (
                "rows",
                Value::Array(vec![Value::record([(
                    "id",
                    Value::Float(9_007_199_254_740_992.0),
                )])]),
            ),
            ("rowCount", Value::Int(1)),
            ("command", Value::String("SELECT".into())),
        ]));
    }
    if trimmed == "select_invalid_cell" {
        return done(Value::record([
            (
                "rows",
                Value::Array(vec![Value::record([("id", Value::Array(vec![]))])]),
            ),
            ("rowCount", Value::Int(1)),
            ("command", Value::String("SELECT".into())),
        ]));
    }
    let normalized = trimmed.to_ascii_lowercase();
    if normalized.starts_with("select id, name, active from people where id = $1") {
        let Some(Cell::Int(target_id)) = values.first() else {
            return fail(operation, "22P02", "expected integer id parameter");
        };
        let matched: Vec<_> = data
            .people
            .iter()
            .filter(|row| matches!(row.get("id"), Some(Cell::Int(id)) if id == target_id))
            .cloned()
            .collect();
        return done(Value::record([
            ("rows", encode_rows(&matched)),
            ("rowCount", Value::Int(matched.len() as i64)),
            ("command", Value::String("SELECT".into())),
        ]));
    }
    if normalized.starts_with("select id, name, active from people order by id") {
        let mut rows = data.people.clone();
        rows.sort_by_key(|row| match row.get("id") {
            Some(Cell::Int(id)) => *id,
            _ => i64::MAX,
        });
        return done(Value::record([
            ("rows", encode_rows(&rows)),
            ("rowCount", Value::Int(rows.len() as i64)),
            ("command", Value::String("SELECT".into())),
        ]));
    }
    if normalized.starts_with("insert into people (name, active) values ($1, $2)") {
        if values.len() != 2 {
            return fail(operation, "08P01", "expected 2 bind values");
        }
        let id = data.next_id;
        data.next_id += 1;
        let row = BTreeMap::from([
            ("id".into(), Cell::Int(id)),
            ("name".into(), values[0].clone()),
            ("active".into(), values[1].clone()),
        ]);
        data.people.push(row.clone());
        return done(Value::record([
            ("rows", encode_rows(&[row])),
            ("rowCount", Value::Int(1)),
            ("command", Value::String("INSERT".into())),
        ]));
    }
    if normalized.starts_with("insert into items (id, score, payload, note)") {
        if values.len() != 4 {
            return fail(operation, "08P01", "expected 4 bind values");
        }
        let row = BTreeMap::from([
            ("id".into(), values[0].clone()),
            ("score".into(), values[1].clone()),
            ("payload".into(), values[2].clone()),
            ("note".into(), values[3].clone()),
        ]);
        data.items.push(row.clone());
        return done(Value::record([
            ("rows", encode_rows(&[row])),
            ("rowCount", Value::Int(1)),
            ("command", Value::String("INSERT".into())),
        ]));
    }
    if normalized.starts_with("select id, score, payload, note from items") {
        return done(Value::record([
            ("rows", encode_rows(&data.items)),
            ("rowCount", Value::Int(data.items.len() as i64)),
            ("command", Value::String("SELECT".into())),
        ]));
    }
    fail(
        operation,
        "42P01",
        &format!("relation does not exist: {sql}"),
    )
}

pub fn postgres_provider() -> Provider {
    Provider::new()
        .resource("openPool", |input, _| {
            let Some(Value::String(conn)) = input.field("connectionString") else {
                return fail("openPool", "08001", "missing connectionString");
            };
            let Some(max) = input.field("maxConnections").and_then(Value::as_int) else {
                return fail("openPool", "22023", "missing maxConnections");
            };
            if conn.is_empty() || max <= 0 {
                return fail("openPool", "22023", "invalid pool configuration");
            }
            done(Value::Handle(HandleToken::new(PoolHandle(Arc::new(
                Mutex::new(PoolData::initial()),
            )))))
        })
        .one_shot("query", |input, _| {
            let Some(Value::Handle(token)) = input.field("pool") else {
                return defect("expected pool handle");
            };
            let Some(pool) = token.get::<PoolHandle>() else {
                return fail("query", "RESOURCE_NOT_OWNED", "unknown pool handle");
            };
            let Some((sql, values)) = parse_query(&input) else {
                return defect("invalid query");
            };
            let mut guard = pool.0.lock().unwrap();
            if guard.closed {
                return fail("query", "RESOURCE_CLOSED", "PostgreSQL pool is closed");
            }
            run_query(&mut guard, "query", &sql, values)
        })
        .resource("begin", |input, _| {
            let Value::Handle(token) = input else {
                return defect("expected pool handle");
            };
            let Some(pool) = token.get::<PoolHandle>() else {
                return fail("begin", "RESOURCE_NOT_OWNED", "unknown pool handle");
            };
            let guard = pool.0.lock().unwrap();
            if guard.closed {
                return fail("begin", "RESOURCE_CLOSED", "PostgreSQL pool is closed");
            }
            let snapshot = guard.clone();
            done(Value::Handle(HandleToken::new(TransactionHandle {
                pool: Arc::clone(&pool.0),
                staged: Mutex::new(Some(snapshot)),
            })))
        })
        .one_shot("transactionQuery", |input, _| {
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
            let Some((sql, values)) = parse_query(&input) else {
                return defect("invalid query");
            };
            let mut guard = tx.staged.lock().unwrap();
            let Some(staged) = guard.as_mut() else {
                return fail(
                    "transactionQuery",
                    "RESOURCE_CLOSED",
                    "PostgreSQL transaction is closed",
                );
            };
            run_query(staged, "transactionQuery", &sql, values)
        })
        .one_shot("commit", |input, _| {
            let Value::Handle(token) = input else {
                return defect("expected transaction handle");
            };
            let Some(tx) = token.get::<TransactionHandle>() else {
                return fail("commit", "RESOURCE_NOT_OWNED", "unknown transaction handle");
            };
            let mut staged = tx.staged.lock().unwrap();
            if let Some(updated) = staged.take() {
                let mut pool = tx.pool.lock().unwrap();
                if !pool.closed {
                    pool.people = updated.people;
                    pool.items = updated.items;
                    pool.next_id = updated.next_id;
                }
            }
            done(Value::Unit)
        })
        .one_shot("rollback", |input, _| {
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
            let mut staged = tx.staged.lock().unwrap();
            if staged.take().is_some() {
                eprintln!("postgres-provider: rollback");
            }
            done(Value::Unit)
        })
        .resource("openCursor", |input, _| {
            let Some(Value::Handle(token)) = input.field("pool") else {
                return defect("expected pool handle");
            };
            let Some(pool) = token.get::<PoolHandle>() else {
                return fail("openCursor", "RESOURCE_NOT_OWNED", "unknown pool handle");
            };
            let Some((sql, _)) = parse_query(&input) else {
                return defect("invalid query");
            };
            let guard = pool.0.lock().unwrap();
            if guard.closed {
                return fail("openCursor", "RESOURCE_CLOSED", "PostgreSQL pool is closed");
            }
            if !sql.to_ascii_lowercase().contains("from people") {
                return fail(
                    "openCursor",
                    "42P01",
                    &format!("relation does not exist: {sql}"),
                );
            }
            let mut rows = guard.people.clone();
            rows.sort_by_key(|row| match row.get("id") {
                Some(Cell::Int(id)) => *id,
                _ => i64::MAX,
            });
            done(Value::Handle(HandleToken::new(CursorHandle {
                rows: Mutex::new(rows),
                offset: Mutex::new(0),
                closed: Mutex::new(false),
            })))
        })
        .one_shot("fetch", |input, _| {
            let Some(Value::Handle(token)) = input.field("cursor") else {
                return defect("expected cursor handle");
            };
            let Some(cursor) = token.get::<CursorHandle>() else {
                return fail("fetch", "RESOURCE_NOT_OWNED", "unknown cursor handle");
            };
            let Some(limit) = input.field("limit").and_then(Value::as_int) else {
                return defect("invalid fetch limit");
            };
            if *cursor.closed.lock().unwrap() {
                return fail("fetch", "RESOURCE_CLOSED", "PostgreSQL cursor is closed");
            }
            let rows = cursor.rows.lock().unwrap();
            let mut offset = cursor.offset.lock().unwrap();
            let start = *offset;
            let end = (start + limit as usize).min(rows.len());
            *offset = end;
            done(encode_rows(&rows[start..end]))
        })
        .one_shot("closeCursor", |input, _| {
            let Value::Handle(token) = input else {
                return defect("expected cursor handle");
            };
            let Some(cursor) = token.get::<CursorHandle>() else {
                return fail("closeCursor", "RESOURCE_NOT_OWNED", "unknown cursor handle");
            };
            let mut closed = cursor.closed.lock().unwrap();
            if !*closed {
                *closed = true;
                eprintln!("postgres-provider: closeCursor");
            }
            done(Value::Unit)
        })
        .one_shot("closePool", |input, _| {
            let Value::Handle(token) = input else {
                return defect("expected pool handle");
            };
            let Some(pool) = token.get::<PoolHandle>() else {
                return fail("closePool", "RESOURCE_NOT_OWNED", "unknown pool handle");
            };
            let mut guard = pool.0.lock().unwrap();
            if !guard.closed {
                guard.closed = true;
                eprintln!("postgres-provider: closePool");
            }
            done(Value::Unit)
        })
}
