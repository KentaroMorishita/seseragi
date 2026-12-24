use super::*;
use seseragi_lowering::CoreFunction;

fn is_semver_like(version: &str) -> bool {
    let core = version.split(['-', '+']).next().unwrap_or_default();
    let mut parts = core.split('.');
    matches!(
        (parts.next(), parts.next(), parts.next(), parts.next()),
        (Some(major), Some(minor), Some(patch), None)
            if !major.is_empty()
                && !minor.is_empty()
                && !patch.is_empty()
                && major.bytes().all(|b| b.is_ascii_digit())
                && minor.bytes().all(|b| b.is_ascii_digit())
                && patch.bytes().all(|b| b.is_ascii_digit())
    )
}

fn parse_sqlite_symbol(symbol: &str) -> Option<(&str, &str)> {
    let (package, tail) = symbol.split_once("::")?;
    let is_sqlite_package = if let Some((name, version)) = package.rsplit_once('@') {
        name == "seseragi/sqlite" && is_semver_like(version)
    } else {
        package == "seseragi/sqlite"
    };
    if !is_sqlite_package {
        return None;
    }
    let (prefix_end, operation) = match tail.rsplit_once("::") {
        Some(("lib", op)) => (symbol.len() - op.len(), op),
        None => (symbol.len() - tail.len(), tail),
        _ => return None,
    };
    arity(operation)?;
    Some((&symbol[..prefix_end], operation))
}

fn arity(operation: &str) -> Option<usize> {
    Some(match operation {
        "textValue" | "intValue" | "floatValue" | "boolValue" | "bytesValue" | "nullValue"
        | "emptyValues" | "string" | "int" | "float" | "bool" | "bytes" | "openMemory"
        | "openFile" | "transactionExecute" | "close" => 1,
        "execute" | "transactionQuery" | "transactionThen" | "transaction"
        | "transactionEither" => 2,
        "query" => 3,
        _ => return None,
    })
}

fn tags_literal(prefix: &str) -> String {
    let tag = |name: &str| quoted(&format!("{prefix}{name}"));
    format!(
        "NativeSqliteTags {{ decoder: {}, transaction_program: {}, decoded: {}, decode_failure: {}, missing_column: {}, unexpected_column_type: {}, int_outside_range: {}, busy_failure: {}, driver_failure: {}, row_decode_failure: {} }}",
        tag("Decoder"),
        tag("TransactionProgram"),
        tag("Decoded"),
        tag("DecodeFailure"),
        tag("MissingColumn"),
        tag("UnexpectedColumnType"),
        tag("IntOutsideRange"),
        tag("BusyFailure"),
        tag("DriverFailure"),
        tag("RowDecodeFailure"),
    )
}

impl Backend<'_> {
    pub(super) fn record_sqlite_usage(&mut self, symbol: &str) {
        let Some((_, operation)) = parse_sqlite_symbol(symbol) else {
            return;
        };
        let contract_ops: &[&str] = match operation {
            "openMemory" => &["openMemory", "close"],
            "openFile" => &["openFile", "close"],
            "query" => &["query"],
            "execute" => &["execute"],
            "transactionQuery" => &["transactionQuery"],
            "transactionExecute" => &["transactionExecute"],
            "transaction" | "transactionEither" => &["begin", "commit", "rollback"],
            "close" => &["close"],
            _ => &[],
        };
        if !contract_ops.is_empty() {
            self.capabilities.insert("sqlite".into());
            self.capabilities.insert("effect-sync".into());
            let used = self
                .provider_operations
                .entry(crate::SQLITE_SERVICE)
                .or_default();
            for op in contract_ops {
                used.insert(op);
            }
        }
    }

    pub(super) fn sqlite_function_definition(
        &mut self,
        function: &CoreFunction,
    ) -> Result<Option<String>> {
        let Some((prefix, operation)) = parse_sqlite_symbol(&function.symbol) else {
            return Ok(None);
        };
        if self.program_wasm_library {
            return Err("program WASM: native SQLite requires a target-specific ABI proof".into());
        }
        let expected_arity = arity(operation).unwrap();
        if function.parameters.len() != expected_arity {
            return Err(
                format!("Rust backend: unexpected SQLite parameter count for {operation}").into(),
            );
        }
        let tags = tags_literal(prefix);
        let names: Vec<String> = (0..expected_arity)
            .map(|i| format!("\0sqlite_argument_{i}"))
            .collect();
        let arguments = names
            .iter()
            .map(|name| format!("{}.clone()", id(name)))
            .collect::<Vec<_>>()
            .join(",");
        let mut curried = format!(
            "native_sqlite_operation({tags}, {}, vec![{arguments}])",
            quoted(operation)
        );
        for i in (0..expected_arity).rev() {
            curried = Self::closure(&names[i], &curried, &names[..i].iter().cloned().collect());
        }
        let direct_params = names
            .iter()
            .map(|name| format!(", {}: V", id(name)))
            .collect::<String>();
        let direct_args = names
            .iter()
            .map(|name| id(name))
            .collect::<Vec<_>>()
            .join(", ");
        let fn_id = id(&function.symbol);
        Ok(Some(format!(
            "\nfn {fn_id}(dicts: Vec<V>) -> V {{ {curried} }}\n\nfn {fn_id}_direct(dicts: Vec<V>{direct_params}) -> V {{ native_sqlite_operation({tags}, {}, vec![{direct_args}]) }}\n",
            quoted(operation)
        )))
    }
}
