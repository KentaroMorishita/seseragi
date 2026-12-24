/// Words a module, which is always strict, cannot use as a binding name.
const RESERVED_TYPESCRIPT_WORDS: &[&str] = &[
    "arguments",
    "await",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "debugger",
    "default",
    "delete",
    "do",
    "else",
    "enum",
    "eval",
    "export",
    "extends",
    "false",
    "finally",
    "for",
    "function",
    "if",
    "implements",
    "import",
    "in",
    "instanceof",
    "interface",
    "new",
    "null",
    "package",
    "private",
    "protected",
    "public",
    "return",
    "static",
    "super",
    "switch",
    "this",
    "throw",
    "true",
    "try",
    "typeof",
    "var",
    "void",
    "while",
    "with",
    "yield",
];

/// The name that a generated module exports a source declaration under.
pub fn typescript_export_name(name: &str) -> String {
    safe_identifier(name)
}

pub(super) fn safe_identifier(name: &str) -> String {
    // `$` cannot occur in a source identifier, so escaped bindings cannot
    // collide with source names. Compiler intrinsics also need `globalThis`.
    if name == "globalThis" || RESERVED_TYPESCRIPT_WORDS.contains(&name) {
        return format!("__ssrg$source${name}");
    }
    let mut output = String::with_capacity(name.len());
    for (index, char) in name.chars().enumerate() {
        let valid = if index == 0 {
            char == '_' || char == '$' || unicode_ident::is_xid_start(char)
        } else {
            char == '_' || char == '$' || unicode_ident::is_xid_continue(char)
        };
        if valid {
            output.push(char);
        } else if char == '\'' {
            // Apostrophes are valid Seseragi identifier continuations but not
            // JavaScript identifier characters. `$` cannot occur in a source
            // identifier, so this spelling stays distinct from every source
            // name instead of colliding with an underscore replacement.
            output.push_str("$prime");
        } else if char == '.' {
            // Namespace paths must not collide with legal underscore names.
            output.push_str("$member$");
        } else {
            output.push('_');
        }
    }

    if output.is_empty()
        || output
            .chars()
            .next()
            .is_some_and(|char| char.is_ascii_digit())
    {
        output.insert(0, '_');
    }

    output
}

/// The name a user wrote for `symbol`, or `None` for a name the compiler made.
pub(super) fn source_name(symbol: &str) -> Option<String> {
    let name = match symbol.find("operator(") {
        Some(start) if start == 0 || symbol[..start].ends_with("::") => symbol[start..]
            .strip_prefix("operator(")?
            .strip_suffix(')')?,
        _ => symbol.rsplit_once("::").map_or(symbol, |(_, name)| name),
    };
    // `$` appears in operators, but never in a source identifier.
    let generated = name.contains('$') && name.contains(|c: char| c.is_alphanumeric());
    (!name.is_empty() && !generated).then(|| name.to_owned())
}

pub(super) fn local_name(symbol: &str) -> String {
    if let Some(name) = canonical_operator_name(symbol) {
        return name;
    }
    let relative = symbol.rsplit_once("::").map_or(symbol, |(_, name)| name);
    operator_name(relative).unwrap_or_else(|| safe_identifier(relative))
}

/// Produces a stable backend binding for a value owned by `module`.
/// Top-level values keep their source spelling, while nested semantic values
/// (such as inherent methods) retain their owner path to avoid collisions.
pub(super) fn module_value_name(module: &str, symbol: &str) -> String {
    let relative = symbol
        .strip_prefix(module)
        .and_then(|relative| relative.strip_prefix("::"));
    match relative {
        Some(relative) => {
            if let Some(name) = operator_name(relative) {
                name
            } else if relative.contains("::") {
                safe_identifier(&format!("__ssrg$method${}", relative.replace("::", "$")))
            } else {
                safe_identifier(relative)
            }
        }
        None => local_name(symbol),
    }
}

fn operator_name(relative: &str) -> Option<String> {
    let spelling = relative.strip_prefix("operator(")?.strip_suffix(')')?;
    let encoded = spelling
        .as_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    Some(format!("__ssrg$operator${encoded}"))
}

fn canonical_operator_name(symbol: &str) -> Option<String> {
    if symbol.starts_with("operator(") {
        return operator_name(symbol);
    }
    let (_, suffix) = symbol.rsplit_once("::operator(")?;
    operator_name(&format!("operator({suffix}"))
}

#[cfg(test)]
mod tests {
    use super::{
        local_name, module_value_name, safe_identifier, source_name, RESERVED_TYPESCRIPT_WORDS,
    };

    #[test]
    fn source_names_keep_the_spelling_of_the_source() {
        for (symbol, name) in [
            ("demo::main::boom'", Some("boom'")),
            ("demo::Score::default", Some("default")),
            ("inner", Some("inner")),
            ("demo::operator(<$>)", Some("<$>")),
            ("operator(::)", Some("::")),
            ("demo::__ssrg$method$Score$show", None),
        ] {
            assert_eq!(source_name(symbol).as_deref(), name, "{symbol}");
        }
    }

    #[test]
    fn preserves_simple_identifiers() {
        assert_eq!(safe_identifier("value"), "value");
    }

    #[test]
    fn escapes_reserved_words() {
        assert_eq!(safe_identifier("default"), "__ssrg$source$default");
        assert_eq!(safe_identifier("arguments"), "__ssrg$source$arguments");
    }

    #[test]
    fn escaped_bindings_do_not_collide_with_valid_source_names() {
        for name in RESERVED_TYPESCRIPT_WORDS
            .iter()
            .copied()
            .chain(["globalThis"])
        {
            let escaped = safe_identifier(name);
            for source_name in [
                format!("_{name}"),
                format!("__ssrg_source_{name}"),
                format!("__ssrg'source'{name}"),
                format!("{name}'"),
            ] {
                assert_ne!(escaped, safe_identifier(&source_name), "{source_name}");
            }
        }
    }

    #[test]
    fn replaces_invalid_identifier_characters() {
        assert_eq!(safe_identifier("operator(<+>)"), "operator_____");
    }

    #[test]
    fn preserves_unicode_and_encodes_identifier_apostrophes() {
        assert_eq!(safe_identifier("次の値'"), "次の値$prime");
        assert_ne!(safe_identifier("value'"), safe_identifier("value_"));
    }

    #[test]
    fn removes_the_module_qualification_at_the_backend_boundary() {
        assert_eq!(local_name("artifact/example::answer"), "answer");
        assert_eq!(
            local_name("artifact/example::operator(<^>)"),
            "__ssrg$operator$3c5e3e"
        );
        assert_eq!(
            local_name("artifact/example::operator(<::>)"),
            "__ssrg$operator$3c3a3a3e"
        );
    }

    #[test]
    fn retains_nested_value_owners_at_the_backend_boundary() {
        assert_eq!(
            module_value_name("artifact/example", "artifact/example::Box::map"),
            "__ssrg$method$Box$map"
        );
        assert_eq!(
            module_value_name("artifact/example", "artifact/example::answer"),
            "answer"
        );
    }

    #[test]
    fn gives_custom_operators_distinct_stable_backend_names() {
        assert_eq!(
            module_value_name("artifact/example", "artifact/example::operator(<+>)"),
            "__ssrg$operator$3c2b3e"
        );
        assert_eq!(
            module_value_name("artifact/example", "artifact/example::operator(<*>)"),
            "__ssrg$operator$3c2a3e"
        );
    }

    #[test]
    fn strict_mode_words_are_not_binding_names() {
        for name in [
            "arguments",
            "eval",
            "implements",
            "interface",
            "package",
            "private",
            "protected",
            "public",
            "static",
        ] {
            assert_eq!(safe_identifier(name), format!("__ssrg$source${name}"));
        }
    }
}
