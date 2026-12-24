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

fn parse_postgres_symbol(symbol: &str) -> Option<(&str, &str)> {
    let (package, tail) = symbol.split_once("::")?;
    let is_postgres_package = if let Some((name, version)) = package.rsplit_once('@') {
        name == "seseragi/postgres" && is_semver_like(version)
    } else {
        package == "seseragi/postgres"
    };
    if !is_postgres_package {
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
        | "emptyValues" | "string" | "int" | "float" | "bool" | "bytes" | "openPool"
        | "closeCursor" | "closePool" => 1,
        "transactionQuery" | "transaction" | "transactionEither" | "openCursor" => 2,
        "query" | "fetch" => 3,
        _ => return None,
    })
}

fn tags_literal(prefix: &str) -> String {
    let tag = |name: &str| quoted(&format!("{prefix}{name}"));
    format!(
        "NativePostgresTags {{ decoder: {}, transaction_program: {}, decoded: {}, decode_failure: {}, missing_column: {}, unexpected_column_type: {}, int_outside_range: {}, driver_failure: {}, row_decode_failure: {} }}",
        tag("Decoder"),
        tag("TransactionProgram"),
        tag("Decoded"),
        tag("DecodeFailure"),
        tag("MissingColumn"),
        tag("UnexpectedColumnType"),
        tag("IntOutsideRange"),
        tag("DriverFailure"),
        tag("RowDecodeFailure"),
    )
}

impl Backend<'_> {
    pub(super) fn record_postgres_usage(&mut self, symbol: &str) {
        let Some((_, operation)) = parse_postgres_symbol(symbol) else {
            return;
        };
        let contract_ops: &[&str] = match operation {
            "openPool" => &["openPool", "closePool"],
            "query" => &["query"],
            "transactionQuery" => &["transactionQuery"],
            "transaction" | "transactionEither" => &["begin", "commit", "rollback"],
            "openCursor" => &["openCursor", "closeCursor"],
            "fetch" => &["fetch"],
            "closeCursor" => &["closeCursor"],
            "closePool" => &["closePool"],
            _ => &[],
        };
        if !contract_ops.is_empty() {
            self.capabilities.insert("postgres".into());
            self.capabilities.insert("effect-sync".into());
            let used = self
                .provider_operations
                .entry(crate::POSTGRES_SERVICE)
                .or_default();
            for op in contract_ops {
                used.insert(op);
            }
        }
    }

    pub(super) fn postgres_function_definition(
        &mut self,
        function: &CoreFunction,
    ) -> Result<Option<String>> {
        let Some((prefix, operation)) = parse_postgres_symbol(&function.symbol) else {
            return Ok(None);
        };
        if self.program_wasm_library {
            return Err(
                "program WASM: native Postgres requires a target-specific ABI proof".into(),
            );
        }
        let expected_arity = arity(operation).unwrap();
        if function.parameters.len() != expected_arity {
            return Err(format!(
                "Rust backend: unexpected Postgres parameter count for {operation}"
            )
            .into());
        }
        let tags = tags_literal(prefix);
        let names: Vec<String> = (0..expected_arity)
            .map(|i| format!("\0postgres_argument_{i}"))
            .collect();
        let arguments = names
            .iter()
            .map(|name| format!("{}.clone()", id(name)))
            .collect::<Vec<_>>()
            .join(",");
        let mut curried = format!(
            "native_postgres_operation({tags}, {}, vec![{arguments}])",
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
            "\nfn {fn_id}(dicts: Vec<V>) -> V {{ {curried} }}\n\nfn {fn_id}_direct(dicts: Vec<V>{direct_params}) -> V {{ native_postgres_operation({tags}, {}, vec![{direct_args}]) }}\n",
            quoted(operation)
        )))
    }
}
