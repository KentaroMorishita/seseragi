#[derive(Clone, Copy, Eq, PartialEq)]
pub struct NativePostgresTags {
    pub decoder: &'static str,
    pub transaction_program: &'static str,
    pub decoded: &'static str,
    pub decode_failure: &'static str,
    pub missing_column: &'static str,
    pub unexpected_column_type: &'static str,
    pub int_outside_range: &'static str,
    pub driver_failure: &'static str,
    pub row_decode_failure: &'static str,
}

const NATIVE_POSTGRES_VALUE_TEXT: &str = "seseragi/postgres::$Text";
const NATIVE_POSTGRES_VALUE_INT: &str = "seseragi/postgres::$Int";
const NATIVE_POSTGRES_VALUE_FLOAT: &str = "seseragi/postgres::$Float";
const NATIVE_POSTGRES_VALUE_BOOL: &str = "seseragi/postgres::$Bool";
const NATIVE_POSTGRES_VALUE_BYTES: &str = "seseragi/postgres::$Bytes";
const NATIVE_POSTGRES_VALUE_NULL: &str = "seseragi/postgres::$Null";
const NATIVE_POSTGRES_POOL_TAG: &str = "seseragi/postgres::$Pool";
const NATIVE_POSTGRES_TRANSACTION_TAG: &str = "seseragi/postgres::$Transaction";
const NATIVE_POSTGRES_CURSOR_TAG: &str = "seseragi/postgres::$Cursor";
const NATIVE_POSTGRES_MIN_SAFE_INT: i64 = -9_007_199_254_740_991;
const NATIVE_POSTGRES_MAX_SAFE_INT: i64 = 9_007_199_254_740_991;

static NATIVE_POSTGRES_TAG_SETS: std::sync::Mutex<Vec<NativePostgresTags>> =
    std::sync::Mutex::new(Vec::new());
thread_local! {
    static NATIVE_EXTERNAL_POSTGRES: std::cell::Cell<Option<NativeExternalStart>> = const { std::cell::Cell::new(None) };
}

pub fn native_postgres_register_tags(tags: NativePostgresTags) -> i64 {
    let mut sets = NATIVE_POSTGRES_TAG_SETS.lock().unwrap();
    if let Some(index) = sets.iter().position(|existing| *existing == tags) {
        return index as i64;
    }
    let index = sets.len();
    sets.push(tags);
    index as i64
}

pub fn native_postgres_tags_by_id(tag_id: i64) -> NativePostgresTags {
    let sets = NATIVE_POSTGRES_TAG_SETS.lock().unwrap();
    *sets
        .get(tag_id as usize)
        .expect("Rust ABI: Postgres package tags are not registered")
}

/// Routes `seseragi/postgres` operations to an external Rust provider (spec 15.58).
pub fn native_use_external_postgres(start: NativeExternalStart) {
    NATIVE_EXTERNAL_POSTGRES.set(Some(start));
}

pub fn native_postgres_value_text(value: String) -> V {
    V::adt(NATIVE_POSTGRES_VALUE_TEXT, V::text(&value))
}

pub fn native_postgres_value_int(value: i64) -> V {
    V::adt(NATIVE_POSTGRES_VALUE_INT, V::Int(value))
}

pub fn native_postgres_value_float(value: f64) -> V {
    V::adt(NATIVE_POSTGRES_VALUE_FLOAT, V::Float(value))
}

pub fn native_postgres_value_bool(value: bool) -> V {
    V::adt(NATIVE_POSTGRES_VALUE_BOOL, V::Bool(value))
}

pub fn native_postgres_value_bytes(value: Vec<u8>) -> V {
    V::adt(NATIVE_POSTGRES_VALUE_BYTES, V::Bytes(Shared::new(value)))
}

pub fn native_postgres_value_null() -> V {
    V::adt(NATIVE_POSTGRES_VALUE_NULL, V::Unit)
}

pub enum NativePostgresValueKind<'a> {
    Text(&'a str),
    Int(i64),
    Float(f64),
    Bool(bool),
    Bytes(Vec<u8>),
    Null,
}

pub fn native_postgres_value_kind(value: &V) -> Option<NativePostgresValueKind<'_>> {
    if value.tagged(NATIVE_POSTGRES_VALUE_TEXT) {
        if let V::Adt(adt) = value {
            if let V::Text(text) = &adt.get().1 {
                return Some(NativePostgresValueKind::Text(text.get().as_str()));
            }
        }
        None
    } else if value.tagged(NATIVE_POSTGRES_VALUE_INT) {
        match value.payload() {
            V::Int(number) => Some(NativePostgresValueKind::Int(number)),
            _ => None,
        }
    } else if value.tagged(NATIVE_POSTGRES_VALUE_FLOAT) {
        match value.payload() {
            V::Float(number) => Some(NativePostgresValueKind::Float(number)),
            _ => None,
        }
    } else if value.tagged(NATIVE_POSTGRES_VALUE_BOOL) {
        match value.payload() {
            V::Bool(flag) => Some(NativePostgresValueKind::Bool(flag)),
            _ => None,
        }
    } else if value.tagged(NATIVE_POSTGRES_VALUE_BYTES) {
        match value.payload() {
            V::Bytes(bytes) => Some(NativePostgresValueKind::Bytes(bytes.get().clone())),
            _ => None,
        }
    } else if value.tagged(NATIVE_POSTGRES_VALUE_NULL) {
        Some(NativePostgresValueKind::Null)
    } else {
        None
    }
}

pub fn native_postgres_pool_handle(id: u64) -> V {
    V::adt(NATIVE_POSTGRES_POOL_TAG, V::Int(id as i64))
}

pub fn native_postgres_pool_id(value: &V) -> Option<u64> {
    if value.tagged(NATIVE_POSTGRES_POOL_TAG) {
        if let V::Int(id) = value.payload() {
            if id >= 0 {
                return Some(id as u64);
            }
        }
    }
    None
}

pub fn native_postgres_transaction_handle(id: u64) -> V {
    V::adt(NATIVE_POSTGRES_TRANSACTION_TAG, V::Int(id as i64))
}

pub fn native_postgres_transaction_id(value: &V) -> Option<u64> {
    if value.tagged(NATIVE_POSTGRES_TRANSACTION_TAG) {
        if let V::Int(id) = value.payload() {
            if id >= 0 {
                return Some(id as u64);
            }
        }
    }
    None
}

pub fn native_postgres_cursor_handle(id: u64) -> V {
    V::adt(NATIVE_POSTGRES_CURSOR_TAG, V::Int(id as i64))
}

pub fn native_postgres_cursor_id(value: &V) -> Option<u64> {
    if value.tagged(NATIVE_POSTGRES_CURSOR_TAG) {
        if let V::Int(id) = value.payload() {
            if id >= 0 {
                return Some(id as u64);
            }
        }
    }
    None
}

pub fn native_postgres_driver_error(tag_id: i64, operation: &str, code: &str, message: &str) -> V {
    let tags = native_postgres_tags_by_id(tag_id);
    let record = V::Record(Shared::new(Fields::from([
        ("operation".into(), V::text(operation)),
        ("code".into(), V::text(code)),
        ("message".into(), V::text(message)),
    ])));
    V::adt(tags.driver_failure, record)
}

fn native_postgres_external_call(tag_id: i64, operation: &'static str, mut arguments: Vec<V>) -> V {
    if let Some(start) = NATIVE_EXTERNAL_POSTGRES.get() {
        let mut captures = Vec::with_capacity(arguments.len() + 2);
        captures.push(V::text(operation));
        captures.push(V::Int(tag_id));
        captures.append(&mut arguments);
        native_external_effect(start, captures)
    } else {
        V::leaf(vec![V::text(operation)], |captures, _| {
            Err(NativeExit::defects(vec![format!(
                "seseragi/postgres::Postgres#{} has no native provider registered",
                native_text(&captures[0])
            )
            .into()]))
        })
    }
}

fn native_postgres_succeed(value: V) -> V {
    V::leaf(vec![value], |captures, _| Ok(captures[0].clone()))
}

fn native_postgres_fail(error: V) -> V {
    V::leaf(vec![error], |captures, _| {
        Err(NativeExit::failure(captures[0].clone()))
    })
}

fn native_postgres_decode_column(
    tags: NativePostgresTags,
    tag_id: i64,
    column: V,
    kind: &'static str,
) -> V {
    V::adt(
        tags.decoder,
        V::fun(
            vec![V::Int(tag_id), column, V::text(kind)],
            |captures, row| {
                let V::Int(tag_id) = captures[0] else {
                    panic!("Rust ABI: expected Postgres tag id");
                };
                let tags = native_postgres_tags_by_id(tag_id);
                let column = native_text(&captures[1]);
                let kind = native_text(&captures[2]);
                let V::Record(fields) = row else {
                    panic!("Rust ABI: expected Postgres Row record");
                };
                let Some(value) = fields.get().get(column).cloned() else {
                    return V::adt(
                        tags.decode_failure,
                        V::adt(tags.missing_column, V::text(column)),
                    );
                };
                match kind {
                    "string" => {
                        if value.tagged(NATIVE_POSTGRES_VALUE_TEXT) {
                            V::adt(tags.decoded, value.payload())
                        } else {
                            V::adt(
                                tags.decode_failure,
                                V::adt(tags.unexpected_column_type, V::text(column)),
                            )
                        }
                    }
                    "int" => {
                        if value.tagged(NATIVE_POSTGRES_VALUE_INT) {
                            if let V::Int(number) = value.payload() {
                                if (NATIVE_POSTGRES_MIN_SAFE_INT..=NATIVE_POSTGRES_MAX_SAFE_INT)
                                    .contains(&number)
                                {
                                    V::adt(tags.decoded, V::Int(number))
                                } else {
                                    V::adt(
                                        tags.decode_failure,
                                        V::adt(tags.int_outside_range, V::text(column)),
                                    )
                                }
                            } else {
                                V::adt(
                                    tags.decode_failure,
                                    V::adt(tags.unexpected_column_type, V::text(column)),
                                )
                            }
                        } else if value.tagged(NATIVE_POSTGRES_VALUE_FLOAT) {
                            if let V::Float(number) = value.payload() {
                                if number.is_finite()
                                    && number.fract() == 0.0
                                    && (NATIVE_POSTGRES_MIN_SAFE_INT as f64
                                        ..=NATIVE_POSTGRES_MAX_SAFE_INT as f64)
                                        .contains(&number)
                                {
                                    V::adt(tags.decoded, V::Int(number as i64))
                                } else {
                                    V::adt(
                                        tags.decode_failure,
                                        V::adt(tags.int_outside_range, V::text(column)),
                                    )
                                }
                            } else {
                                V::adt(
                                    tags.decode_failure,
                                    V::adt(tags.unexpected_column_type, V::text(column)),
                                )
                            }
                        } else {
                            V::adt(
                                tags.decode_failure,
                                V::adt(tags.unexpected_column_type, V::text(column)),
                            )
                        }
                    }
                    "float" => {
                        if value.tagged(NATIVE_POSTGRES_VALUE_FLOAT) {
                            if let V::Float(number) = value.payload() {
                                V::adt(tags.decoded, V::Float(number))
                            } else {
                                V::adt(
                                    tags.decode_failure,
                                    V::adt(tags.unexpected_column_type, V::text(column)),
                                )
                            }
                        } else if value.tagged(NATIVE_POSTGRES_VALUE_INT) {
                            if let V::Int(number) = value.payload() {
                                V::adt(tags.decoded, V::Float(number as f64))
                            } else {
                                V::adt(
                                    tags.decode_failure,
                                    V::adt(tags.unexpected_column_type, V::text(column)),
                                )
                            }
                        } else {
                            V::adt(
                                tags.decode_failure,
                                V::adt(tags.unexpected_column_type, V::text(column)),
                            )
                        }
                    }
                    "bool" => {
                        if value.tagged(NATIVE_POSTGRES_VALUE_BOOL) {
                            if let V::Bool(flag) = value.payload() {
                                V::adt(tags.decoded, V::Bool(flag))
                            } else {
                                V::adt(
                                    tags.decode_failure,
                                    V::adt(tags.unexpected_column_type, V::text(column)),
                                )
                            }
                        } else {
                            V::adt(
                                tags.decode_failure,
                                V::adt(tags.unexpected_column_type, V::text(column)),
                            )
                        }
                    }
                    "bytes" => {
                        if value.tagged(NATIVE_POSTGRES_VALUE_BYTES) {
                            if let V::Bytes(bytes) = value.payload() {
                                V::adt(tags.decoded, V::Bytes(Shared::new(bytes.get().clone())))
                            } else {
                                V::adt(
                                    tags.decode_failure,
                                    V::adt(tags.unexpected_column_type, V::text(column)),
                                )
                            }
                        } else {
                            V::adt(
                                tags.decode_failure,
                                V::adt(tags.unexpected_column_type, V::text(column)),
                            )
                        }
                    }
                    _ => unreachable!("unknown Postgres decoder kind"),
                }
            },
        ),
    )
}

fn native_postgres_decode_rows(
    tags: NativePostgresTags,
    decoder: &V,
    rows: &[V],
) -> Result<Vec<V>, NativeExit> {
    let run = if decoder.tagged(tags.decoder) {
        decoder.payload()
    } else {
        decoder.clone()
    };
    let mut decoded = Vec::with_capacity(rows.len());
    for row in rows {
        let result = run.apply(row.clone());
        if result.tagged(tags.decode_failure) {
            return Err(NativeExit::failure(V::adt(
                tags.row_decode_failure,
                result.payload(),
            )));
        }
        if result.tagged(tags.decoded) {
            decoded.push(result.payload());
        } else {
            panic!("Rust ABI: expected Postgres DecodeResult");
        }
    }
    Ok(decoded)
}

fn native_postgres_decode_query_effect(tag_id: i64, raw_effect: V, decoder: V) -> V {
    V::bind(
        raw_effect,
        V::fun(vec![V::Int(tag_id), decoder], |captures, raw_result| {
            let tag_id = captures[0].clone();
            let decoder = captures[1].clone();
            V::leaf(vec![tag_id, decoder, raw_result], |captures, _| {
                let V::Int(tag_id) = captures[0] else {
                    panic!("Rust ABI: expected Postgres tag id");
                };
                let tags = native_postgres_tags_by_id(tag_id);
                let decoder = &captures[1];
                let V::Record(fields) = &captures[2] else {
                    panic!("Rust ABI: expected Postgres raw query result record");
                };
                let fields = fields.get();
                let Some(V::Array(rows)) = fields.get("rows") else {
                    panic!("Rust ABI: expected Postgres raw rows array");
                };
                let row_count = fields
                    .get("rowCount")
                    .cloned()
                    .expect("Rust ABI: missing rowCount");
                let command = fields
                    .get("command")
                    .cloned()
                    .expect("Rust ABI: missing command");
                let decoded = native_postgres_decode_rows(tags, decoder, rows.get())?;
                Ok(V::Record(Shared::new(Fields::from([
                    ("rows".into(), V::Array(Shared::new(decoded))),
                    ("rowCount".into(), row_count),
                    ("command".into(), command),
                ]))))
            })
        }),
    )
}

fn native_postgres_decode_rows_effect(tag_id: i64, raw_effect: V, decoder: V) -> V {
    V::bind(
        raw_effect,
        V::fun(vec![V::Int(tag_id), decoder], |captures, raw_rows| {
            let tag_id = captures[0].clone();
            let decoder = captures[1].clone();
            V::leaf(vec![tag_id, decoder, raw_rows], |captures, _| {
                let V::Int(tag_id) = captures[0] else {
                    panic!("Rust ABI: expected Postgres tag id");
                };
                let tags = native_postgres_tags_by_id(tag_id);
                let decoder = &captures[1];
                let V::Array(rows) = &captures[2] else {
                    panic!("Rust ABI: expected Postgres raw rows array");
                };
                let decoded = native_postgres_decode_rows(tags, decoder, rows.get())?;
                Ok(V::Array(Shared::new(decoded)))
            })
        }),
    )
}

fn native_postgres_rollback_then_fail(tag_id: i64, transaction: V, original_error: V) -> V {
    V::bind(
        V::effect(
            Instruction::Attempt,
            vec![native_postgres_external_call(
                tag_id,
                "rollback",
                vec![transaction],
            )],
        ),
        V::fun(vec![original_error], |captures, rollback_result| {
            if rollback_result.tagged("std/prelude::Left") {
                native_postgres_fail(rollback_result.payload())
            } else {
                native_postgres_fail(captures[0].clone())
            }
        }),
    )
}

pub fn native_postgres_operation(tags: NativePostgresTags, name: &str, arguments: Vec<V>) -> V {
    let tag_id = native_postgres_register_tags(tags);
    match (name, arguments.as_slice()) {
        ("textValue", [value]) => V::adt(NATIVE_POSTGRES_VALUE_TEXT, value.clone()),
        ("intValue", [V::Int(value)]) => {
            V::adt(NATIVE_POSTGRES_VALUE_INT, V::Int(checked_int_value(*value)))
        }
        ("floatValue", [V::Float(value)]) => V::adt(NATIVE_POSTGRES_VALUE_FLOAT, V::Float(*value)),
        ("boolValue", [V::Bool(value)]) => V::adt(NATIVE_POSTGRES_VALUE_BOOL, V::Bool(*value)),
        ("bytesValue", [V::Bytes(bytes)]) => V::adt(
            NATIVE_POSTGRES_VALUE_BYTES,
            V::Bytes(Shared::new(bytes.get().clone())),
        ),
        ("nullValue", [V::Unit]) => V::adt(NATIVE_POSTGRES_VALUE_NULL, V::Unit),
        ("emptyValues", [V::Unit]) => V::Array(Shared::new(Vec::new())),
        ("string", [column]) => {
            native_postgres_decode_column(tags, tag_id, column.clone(), "string")
        }
        ("int", [column]) => native_postgres_decode_column(tags, tag_id, column.clone(), "int"),
        ("float", [column]) => native_postgres_decode_column(tags, tag_id, column.clone(), "float"),
        ("bool", [column]) => native_postgres_decode_column(tags, tag_id, column.clone(), "bool"),
        ("bytes", [column]) => native_postgres_decode_column(tags, tag_id, column.clone(), "bytes"),
        ("openPool", [config]) => {
            let acquire = native_postgres_external_call(tag_id, "openPool", vec![config.clone()]);
            let release = V::fun(vec![V::Int(tag_id)], |captures, pool| {
                let V::Int(tag_id) = captures[0] else {
                    panic!("Rust ABI: expected Postgres tag id");
                };
                native_postgres_external_call(tag_id, "closePoolFinalizer", vec![pool])
            });
            V::effect(Instruction::AcquireRelease, vec![acquire, release])
        }
        ("query", [pool, query, decoder]) => {
            let raw =
                native_postgres_external_call(tag_id, "query", vec![pool.clone(), query.clone()]);
            native_postgres_decode_query_effect(tag_id, raw, decoder.clone())
        }
        ("transactionQuery", [query, decoder]) => V::adt(
            tags.transaction_program,
            V::fun(
                vec![V::Int(tag_id), query.clone(), decoder.clone()],
                |captures, transaction| {
                    let V::Int(tag_id) = captures[0] else {
                        panic!("Rust ABI: expected Postgres tag id");
                    };
                    let raw = native_postgres_external_call(
                        tag_id,
                        "transactionQuery",
                        vec![transaction, captures[1].clone()],
                    );
                    native_postgres_decode_query_effect(tag_id, raw, captures[2].clone())
                },
            ),
        ),
        ("transaction" | "transactionEither", [pool, program]) => {
            let acquire = native_postgres_external_call(tag_id, "begin", vec![pool.clone()]);
            let use_fn = V::fun(
                vec![
                    V::Int(tag_id),
                    program.payload(),
                    V::Bool(name == "transactionEither"),
                ],
                |captures, transaction| {
                    let tag_id_val = captures[0].clone();
                    let run_program = captures[1].apply(transaction.clone());
                    V::bind(
                        V::effect(Instruction::Attempt, vec![run_program]),
                        V::fun(
                            vec![tag_id_val, transaction, captures[2].clone()],
                            |captures, outcome| {
                                let V::Int(tag_id) = captures[0] else {
                                    panic!("Rust ABI: expected Postgres tag id");
                                };
                                let tx = captures[1].clone();
                                if outcome.tagged("std/prelude::Left") {
                                    native_postgres_rollback_then_fail(
                                        tag_id,
                                        tx,
                                        outcome.payload(),
                                    )
                                } else if matches!(captures[2], V::Bool(true))
                                    && outcome.payload().tagged("std/prelude::Left")
                                {
                                    // The program refused. A rollback that fails
                                    // is the failure, as nothing shows then that
                                    // the changes are gone.
                                    let rollback =
                                        native_postgres_external_call(tag_id, "rollback", vec![tx]);
                                    V::bind(
                                        rollback,
                                        V::fun(vec![outcome.payload()], |captures, _| {
                                            native_postgres_succeed(captures[0].clone())
                                        }),
                                    )
                                } else {
                                    let value = outcome.payload();
                                    V::bind(
                                        V::effect(
                                            Instruction::Attempt,
                                            vec![native_postgres_external_call(
                                                tag_id,
                                                "commit",
                                                vec![tx.clone()],
                                            )],
                                        ),
                                        V::fun(
                                            vec![V::Int(tag_id), tx, value],
                                            |captures, commit_result| {
                                                let V::Int(tag_id) = captures[0] else {
                                                    panic!("Rust ABI: expected Postgres tag id");
                                                };
                                                if commit_result.tagged("std/prelude::Left") {
                                                    native_postgres_rollback_then_fail(
                                                        tag_id,
                                                        captures[1].clone(),
                                                        commit_result.payload(),
                                                    )
                                                } else {
                                                    native_postgres_succeed(captures[2].clone())
                                                }
                                            },
                                        ),
                                    )
                                }
                            },
                        ),
                    )
                },
            );
            let release_fn = V::fun(vec![V::Int(tag_id)], |captures, transaction| {
                let V::Int(tag_id) = captures[0] else {
                    panic!("Rust ABI: expected Postgres tag id");
                };
                native_postgres_external_call(tag_id, "rollbackIfActive", vec![transaction])
            });
            V::effect(Instruction::Bracket, vec![acquire, use_fn, release_fn])
        }
        ("openCursor", [query, pool]) => {
            let acquire = native_postgres_external_call(
                tag_id,
                "openCursor",
                vec![pool.clone(), query.clone()],
            );
            let release = V::fun(vec![V::Int(tag_id)], |captures, cursor| {
                let V::Int(tag_id) = captures[0] else {
                    panic!("Rust ABI: expected Postgres tag id");
                };
                native_postgres_external_call(tag_id, "closeCursorFinalizer", vec![cursor])
            });
            V::effect(Instruction::AcquireRelease, vec![acquire, release])
        }
        ("fetch", [limit, decoder, cursor]) => {
            let raw =
                native_postgres_external_call(tag_id, "fetch", vec![cursor.clone(), limit.clone()]);
            native_postgres_decode_rows_effect(tag_id, raw, decoder.clone())
        }
        ("closeCursor", [cursor]) => {
            native_postgres_external_call(tag_id, "closeCursor", vec![cursor.clone()])
        }
        ("closePool", [pool]) => {
            native_postgres_external_call(tag_id, "closePool", vec![pool.clone()])
        }
        _ => panic!("Rust ABI: unadmitted Postgres operation {name}"),
    }
}
