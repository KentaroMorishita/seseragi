//! A lambda applied in place takes the types of its parameters from the values
//! that it is applied to.
use seseragi_driver::{compile_module, CompileInput};

fn source(expression: &str) -> String {
    format!("pub effect fn main = println (show ({expression}))\n")
}

/// The code of each error and the source it points at.
fn errors(expression: &str) -> Vec<(String, String)> {
    let source = source(expression);
    compile_module(CompileInput::new(
        "applied.ssrg",
        "fixture/applied-lambdas",
        &source,
    ))
    .expect_err(expression)
    .diagnostics
    .iter()
    .map(|d| {
        (
            d.code.clone(),
            source[d.primary.start..d.primary.end].to_owned(),
        )
    })
    .collect()
}

#[test]
fn an_error_points_at_its_cause() {
    for (expression, code, at) in [
        // The value gives no type.
        ("(\\x -> x) []", "SES-T0101", "[]"),
        ("(\\f -> f 1) (\\n -> n + 1)", "SES-T0101", "n"),
        ("(\\m -> 1) Nothing", "SES-T0101", "m"),
        ("Nothing |> \\m -> m", "SES-T0101", "m"),
        ("(\\a m -> a) 1 (Just Nothing)", "SES-T0101", "m"),
        // No value is applied to the second parameter.
        ("(\\a b -> a) 1", "SES-T0101", "(\\a b -> a) 1"),
        // The body does not accept the type of the value.
        ("\"a\" |> \\n -> n + 1", "SES-T0201", "+"),
        // An annotation wins over the value.
        ("\"a\" |> \\n: Int -> n", "SES-T0101", "\"a\""),
        ("(\\a -> a) 1 2", "SES-T0101", "\\a -> a"),
    ] {
        assert_eq!(
            errors(expression),
            [(code.to_owned(), at.to_owned())],
            "{expression}"
        );
    }
}

#[test]
fn a_long_chain_checks_each_value_once() {
    // Checking a value twice at each step would never finish here. The depth
    // needs more stack than a test thread of a debug build has.
    std::thread::Builder::new()
        .stack_size(64 * 1024 * 1024)
        .spawn(|| {
            let source = source(&format!("0{}", " |> (\\n -> n + 1)".repeat(40)));
            compile_module(CompileInput::new(
                "applied.ssrg",
                "fixture/applied-lambdas",
                &source,
            ))
            .unwrap_or_else(|error| panic!("{:#?}", error.diagnostics));
        })
        .unwrap()
        .join()
        .unwrap();
}
