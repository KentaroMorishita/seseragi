//! Spec 05: the body of an `effect fn` takes the record types of its contract.

use seseragi_driver::{analyze_module, CompileInput};

const DECLARATIONS: &str = r#"
import * as effects from "std/effect"
alias O = { f?: Int, y: Int }
fn plain -> { y: Int } = { y: 1 }
fn wide -> { y: Int, z: Int } = { y: 1, z: 2 }
effect fn lookup -> Int fails String = effects.fail "lookup"
effect fn narrow -> Int fails { y: Int } = effects.fail (plain ())
"#;

/// The message keys and the source text of the errors.
fn errors(function: &str) -> Vec<(String, String)> {
    let source = format!("{DECLARATIONS}{function}\n");
    analyze_module(CompileInput::new("m.ssrg", "fixture/effects", &source))
        .diagnostics
        .diagnostics
        .into_iter()
        .filter(|diagnostic| !diagnostic.code.starts_with("SES-L"))
        .map(|diagnostic| {
            let range = &diagnostic.primary;
            (
                diagnostic.message_key.clone(),
                source[range.start..range.end].to_owned(),
            )
        })
        .collect()
}

#[test]
fn records_in_a_body_take_the_declared_types() {
    for function in [
        "effect fn go -> O = effects.succeed ({ y: 1 })",
        "effect fn go -> O = effects.succeed (plain ())",
        "effect fn go -> Int fails O = effects.fail ({ y: 1 })",
        "effect fn go -> Int fails O = do {\n  effects.fail (plain ())\n}",
        "effect fn go -> Int fails O = lookup () |> effects.mapError (\\_ -> { y: 1 })",
        "effect fn go -> Int fails O = do {\n  x <- lookup () |> effects.mapError (\\_ -> plain ())\n  effects.succeed x\n}",
        "effect fn go -> Int fails O = do {\n  do {\n    x <- effects.fail ({ y: 1 })\n    effects.succeed x\n  }\n}",
        "effect fn go -> Int fails O = do {\n  n <- do {\n    x <- effects.fail (plain ())\n    effects.succeed x\n  }\n  effects.succeed n\n}",
    ] {
        assert_eq!(errors(function), [], "{function}");
    }
}

#[test]
fn other_types_stay_errors_at_the_declared_type() {
    for (function, key, text) in [
        (
            "effect fn go -> O = effects.succeed ({ f: \"a\", y: 1 })",
            "effect.explicit-success-mismatch",
            "O",
        ),
        (
            "effect fn go -> Int fails O = effects.fail \"a\"",
            "effect.explicit-failure-mismatch",
            "O",
        ),
        (
            "effect fn go -> Int fails O = do {\n  x <- lookup ()\n  effects.succeed x\n}",
            "effect.explicit-failure-mismatch",
            "O",
        ),
        // The failure of a finished action is not converted.
        (
            "effect fn go -> Int fails O = do {\n  x <- narrow ()\n  effects.succeed x\n}",
            "effect.explicit-failure-mismatch",
            "O",
        ),
        (
            "effect fn go -> Int fails O = narrow ()",
            "effect.explicit-failure-mismatch",
            "O",
        ),
    ] {
        assert_eq!(
            errors(function),
            [(key.to_owned(), text.to_owned())],
            "{function}"
        );
    }
}
