//! The contract of an `effect fn` fixes the types inside its actions, and
//! only `Never` widens to the declared failure (spec 5.1 and 5.6). These
//! check the errors; `examples/spec/fixtures/rust-backend/effect-fn-contract`
//! runs the accepted forms on both targets.
use seseragi_driver::{analyze_module, CompileInput};

const SOURCES: &str = r#"import * as effects from "std/effect"

effect fn seven -> Int fails String = effects.succeed 7
effect fn three -> Int fails Int = effects.fail 3
"#;

/// The message key of each error and the source it points at.
fn errors(declaration: &str) -> Vec<(String, String)> {
    let source = format!("{SOURCES}{declaration}\n");
    analyze_module(CompileInput::new(
        "contract.ssrg",
        "fixture/contract",
        &source,
    ))
    .diagnostics
    .diagnostics
    .iter()
    .map(|diagnostic| {
        (
            diagnostic.message_key.clone(),
            source[diagnostic.primary.start..diagnostic.primary.end].to_owned(),
        )
    })
    .collect()
}

fn assert_error(declaration: &str, key: &str, at: &str) {
    assert_eq!(
        errors(declaration),
        [(key.to_owned(), at.to_owned())],
        "{declaration}"
    );
}

/// `body` as the whole body, as the final expression, and in a local function.
fn places(contract: &str, body: &str) -> [String; 3] {
    [
        format!("effect fn next {contract} = {body}"),
        format!("effect fn next {contract} = do {{\n  {body}\n}}"),
        format!(
            "fn outer u: Unit -> Int = {{\n  effect fn next {contract} = do {{\n    {body}\n  }}\n  1\n}}"
        ),
    ]
}

#[test]
fn a_callback_that_cannot_fail_takes_the_declared_failure() {
    for body in [
        r"flatMap (\n -> succeed (n + 1)) (seven ())",
        r"seven () >>= \n -> succeed (n + 1)",
        r"seven () |> flatMap (\n -> pure (n + 1))",
        r"succeed (\a b -> a + b) <*> seven () <*> succeed 3",
        r"mapError (\e -> show e) (flatMap (\n -> succeed (n + 1)) (three ()))",
    ] {
        for declaration in places("-> Int fails String", body) {
            assert_eq!(errors(&declaration), [], "{declaration}");
        }
    }
}

#[test]
fn another_failure_does_not_become_the_declared_one() {
    for declaration in places(
        "-> Int fails Int",
        r"flatMap (\n -> succeed (n + 1)) (seven ())",
    ) {
        // `flatMap` takes the failure of `seven`, so the action has a type of
        // its own, which the contract does not allow.
        assert_error(&declaration, "effect.explicit-failure-mismatch", "Int");
    }
    // An action with a type of its own is compared with the contract.
    for body in ["seven ()", "fail \"x\"", "effects.fail \"x\""] {
        assert_error(
            &format!("effect fn next -> Int fails Int = do {{\n  {body}\n}}"),
            "effect.explicit-failure-mismatch",
            "Int",
        );
        assert_error(
            &format!("effect fn next -> Int fails Int = do {{\n  {body}\n  succeed 1\n}}"),
            "effect.explicit-failure-mismatch",
            "Int",
        );
    }
}

#[test]
fn an_action_that_fits_the_contract_only_by_widening_keeps_its_type() {
    for declaration in places(
        "fiber: effects.Fiber<Never, Int> -> Int fails String",
        "effects.join fiber",
    ) {
        assert_eq!(errors(&declaration), [], "{declaration}");
    }
}

#[test]
fn a_function_without_a_contract_infers_its_own() {
    // The failure comes from `seven`, whichever argument names it.
    let inferred = r"effect fn next = flatMap (\n -> succeed (n + 1)) (seven ())";
    assert_eq!(
        errors(&format!(
            "{inferred}\neffect fn caller -> Int fails String = next ()"
        )),
        []
    );
    assert_error(
        &format!("{inferred}\neffect fn caller -> Int fails Int = next ()"),
        "effect.explicit-failure-mismatch",
        "Int",
    );
    assert_eq!(
        errors(
            "effect fn next = do {\n  r <- seven ()\n  succeed r\n}\n\
             effect fn caller -> Int fails String = next ()"
        ),
        []
    );
}
