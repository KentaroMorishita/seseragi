//! The statements of a do block decide what a bound value leaves open, in an
//! `effect fn` as in any other do block (spec 4.13).
//! `examples/spec/fixtures/rust-backend/do-bind-open-types` runs the accepted
//! forms on both targets.
use seseragi_driver::{analyze_module, CompileInput};

const SOURCES: &str = r#"import * as queue from "std/queue"
import { Queue, QueueClosed } from "std/queue"
import * as arrays from "std/array"

struct Box<A> { value: A }

fn sizeOf value: Array<Int> -> Int = arrays.length value
fn orZero value: Maybe<Int> -> Int = value ?? 0
"#;

/// The source that each error points at.
fn errors(declaration: &str) -> Vec<String> {
    let source = format!("{SOURCES}\n{declaration}\n");
    analyze_module(CompileInput::new("bind.ssrg", "fixture/bind", &source))
        .diagnostics
        .diagnostics
        .iter()
        .map(|diagnostic| source[diagnostic.primary.start..diagnostic.primary.end].to_owned())
        .collect()
}

/// The same statements in both forms of an Effect function.
fn effect_forms(success: &str, failure: &str, statements: &[&str]) -> [String; 2] {
    let body = statements.join("\n  ");
    [
        format!("fn next u: Unit -> Effect<{{}}, {failure}, {success}> = do {{\n  {body}\n}}"),
        format!("effect fn next -> {success} fails {failure} = do {{\n  {body}\n}}"),
    ]
}

/// `name <- Nothing` and the statements after it, in each monad.
fn open_value_forms(payload: &str, uses: &[&str], result: &str) -> Vec<String> {
    let statements = |constructor: &str| {
        let mut statements = vec![format!("value <- {constructor} Nothing")];
        statements.extend(uses.iter().map(|line| (*line).to_owned()));
        statements.push(format!("{constructor} ({result})"));
        statements.join("\n  ")
    };
    let mut forms = Vec::from(effect_forms(payload, "String", &[&statements("succeed")]));
    forms.push(format!(
        "fn next u: Unit -> Either<String, {payload}> = do {{\n  {}\n}}",
        statements("Right")
    ));
    forms.push(format!(
        "fn next u: Unit -> Maybe<{payload}> = do {{\n  {}\n}}",
        statements("Just")
    ));
    forms
}

#[test]
fn an_open_value_takes_the_type_its_uses_give() {
    for (payload, uses, result) in [
        ("Maybe<Int>", &[][..], "value"),
        ("Maybe<String>", &[], "value"),
        ("Array<Maybe<Int>>", &[], "[value]"),
        ("Box<Maybe<Int>>", &[], "Box { value: value }"),
        ("(Maybe<Int>, Int)", &[], "(value, 1)"),
        ("Int", &[], "orZero value"),
        ("Int", &["let known: Maybe<Int> = value"], "1"),
        ("Bool", &[], "value == Just 1"),
        ("Int", &[], "value ?? 1"),
        ("Int", &[], "match value { Nothing -> 0; Just n -> n }"),
        (
            "Maybe<Int>",
            &["let size = orZero value", "let same = value"],
            "same",
        ),
        // Nothing uses the open part.
        ("Int", &[], "1"),
    ] {
        for declaration in open_value_forms(payload, uses, result) {
            assert_eq!(errors(&declaration), [""; 0], "{declaration}");
        }
    }
}

#[test]
fn an_open_value_does_not_take_another_type() {
    for (payload, uses, result) in [
        ("Array<Int>", &[][..], "value"),
        ("Int", &[], "value"),
        ("Int", &[], "sizeOf value"),
        ("Int", &["let other: Array<Int> = value"], "1"),
        (
            "Int",
            &[
                "let size = orZero value",
                "let other: Maybe<String> = value",
            ],
            "1",
        ),
    ] {
        for declaration in open_value_forms(payload, uses, result) {
            assert_eq!(errors(&declaration).len(), 1, "{declaration}");
        }
    }
}

#[test]
fn a_known_part_of_an_open_value_is_compared() {
    for declaration in effect_forms(
        "Array<Int>",
        "String",
        &["value <- succeed (Left \"a\")", "succeed value"],
    ) {
        assert_eq!(errors(&declaration).len(), 1, "{declaration}");
    }
}

#[test]
fn later_statements_fix_the_type_arguments_of_a_call() {
    for statements in [
        &["q <- queue.unbounded ()", "queue.offer 1 q", "queue.take q"][..],
        &[
            "q <- queue.unbounded ()",
            "for item <- [1, 2] { queue.offer item q }",
            "queue.take q",
        ],
        &[
            "q <- queue.unbounded ()",
            "do {\n    queue.offer 1 q\n    queue.take q\n  }",
        ],
    ] {
        for declaration in effect_forms("Int", "QueueClosed", statements) {
            assert_eq!(errors(&declaration), [""; 0], "{declaration}");
        }
    }
}

#[test]
fn the_expected_type_does_not_fix_the_type_arguments_of_a_call() {
    for declaration in effect_forms(
        "Queue<Int>",
        "Never",
        &["q <- queue.unbounded ()", "succeed q"],
    ) {
        assert_eq!(
            errors(&declaration),
            ["queue.unbounded ()"],
            "{declaration}"
        );
    }
}

#[test]
fn one_queue_holds_one_type() {
    for declaration in effect_forms(
        "Int",
        "QueueClosed",
        &[
            "q <- queue.unbounded ()",
            "queue.offer 1 q",
            "queue.offer \"a\" q",
            "queue.take q",
        ],
    ) {
        assert!(!errors(&declaration).is_empty(), "{declaration}");
    }
}

#[test]
fn a_type_parameter_is_not_the_open_type_of_a_value() {
    for (success, result) in [("Maybe<Int>", "value"), ("Maybe<A>", "value")] {
        let declaration = format!(
            "fn next<A> item: A -> Effect<{{}}, String, {success}> = do {{\n  value <- succeed Nothing\n  succeed {result}\n}}"
        );
        assert_eq!(errors(&declaration), [""; 0], "{declaration}");
    }
    let declaration =
        "fn next<A> item: A -> Effect<{}, String, Maybe<Int>> = do {\n  value <- succeed (Just item)\n  succeed value\n}";
    assert_eq!(errors(declaration).len(), 1, "{declaration}");
}
