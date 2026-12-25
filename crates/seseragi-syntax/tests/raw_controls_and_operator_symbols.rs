use seseragi_syntax::parse_diagnostics;

fn keys(source: &str) -> Vec<String> {
    parse_diagnostics("main.ssrg", source)
        .diagnostics
        .into_iter()
        .map(|diagnostic| diagnostic.message_key)
        .collect()
}

#[test]
fn names_a_raw_control_character_apart_from_a_wrong_escape() {
    for source in ["let x = \"a\tb\"", "let x = '\t'", "let x = `a\u{7}b`"] {
        assert_eq!(keys(source), ["literal.raw-control-character"], "{source}");
    }
    for source in ["let x = \"\\q\"", "let x = '\\q'", "let x = `\\q`"] {
        assert_eq!(keys(source), ["literal.invalid-escape"], "{source}");
    }
}

#[test]
fn explains_why_a_custom_operator_does_not_parse() {
    for (symbol, key) in [
        ("+//", "operator.invalid-spelling"),
        ("//", "operator.invalid-spelling"),
        ("->", "operator.reserved-spelling"),
    ] {
        let source = format!("operator infixl 5 {symbol} a: Int -> b: Int -> Int = a + b");
        assert_eq!(keys(&source), [key], "{source}");
    }
    for source in [
        "operator infixl 5 <+> a -> b: Int -> Int = b",
        "operator + a: Int -> b: Int -> Int = b",
    ] {
        assert_eq!(
            keys(source),
            ["parser.custom-operator-signature-required"],
            "{source}"
        );
    }
}
