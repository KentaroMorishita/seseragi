//! Spec 04: both operands of a comparison have one type. A literal takes it
//! from the other operand.

use seseragi_driver::{analyze_module, CompileInput};

const DECLARATIONS: &str = r#"
alias R = { m: Maybe<Int> }
alias O = { f?: Int, y: Int }
alias P = { y: Int }
fn o u: Int -> O = { f: 7, y: u }
fn p u: Int -> P = { y: u }
fn q u: Int -> { x: Int, y: Int } = { x: 7, y: u }
"#;

fn errors(expression: &str) -> Vec<String> {
    let source = format!("{DECLARATIONS}\n{expression}\n");
    analyze_module(CompileInput::new("m.ssrg", "fixture/comparison", &source))
        .diagnostics
        .diagnostics
        .into_iter()
        .filter(|diagnostic| diagnostic.code.starts_with("SES-T"))
        .map(|diagnostic| {
            let range = &diagnostic.primary;
            format!("{} {}", diagnostic.code, &source[range.start..range.end])
        })
        .collect()
}

#[test]
fn a_literal_takes_the_type_of_the_other_operand() {
    for expression in [
        "fn go a: R -> Bool = a == { m: Nothing }",
        "fn go a: R -> Bool = { m: Nothing } == a",
        "fn go a: R -> Bool = a != ({ m: Nothing })",
        "fn go a: { r: R } -> Bool = a == { r: { m: Nothing } }",
        "fn go a: Array<R> -> Bool = a == [{ m: Nothing }]",
        "fn go a: (R, Int) -> Bool = a == ({ m: Nothing }, 1)",
        "fn go a: { e: Either<String, Int> } -> Bool = a == { e: Right 1 }",
        "fn go a: Array<Int> -> Bool = a == []",
        "fn go a: Array<Int> -> Bool = [] == a",
        "fn go a: List<Int> -> Bool = a == `[]",
        "fn go a: (Array<Int>, Int) -> Bool = a == ([], 1)",
        "fn go a: { xs: Array<Int> } -> Bool = a == { xs: [] }",
        "fn go a: O -> Bool = a == { y: 1 }",
        "fn go a: O -> Bool = { y: 1 } == a",
        "fn go a: Array<O> -> Bool = a == [{ y: 1 }, { f: 2, y: 1 }]",
        "let go = { m: Nothing } == { m: Just 1 }",
        "let go = [o 1] == [{ y: 1 }]",
        "let go = [{ y: 1 }] == [o 1]",
        "let go = [o 1, { y: 2 }] == [{ y: 1 }]",
        "let go = (o 1, [2]) == ({ y: 1 }, [])",
        "let go = [Just (p 1), Nothing] == [Nothing]",
        "let go = { m: Nothing, n: Just 1 } == { m: Just 1, n: Nothing }",
    ] {
        assert_eq!(errors(expression), Vec::<String>::new(), "{expression}");
    }
}

#[test]
fn a_literal_of_another_type_is_reported_where_it_stands() {
    for (expression, at) in [
        (
            "fn go a: R -> Bool = a == { m: Just \"x\" }",
            "{ m: Just \"x\" }",
        ),
        (
            "fn go a: { y: Int } -> Bool = a == { x: 1, y: 1 }",
            "{ x: 1, y: 1 }",
        ),
        ("fn go a: O -> Bool = a == { f: 1 }", "{ f: 1 }"),
        (
            "fn go a: { xs: Array<Int>, y: Int } -> Bool = a == { xs: [], y: \"s\" }",
            "[]",
        ),
        ("let go = [] == []", "[]"),
        ("let go = [o 1] == [p 1]", "[p 1]"),
        ("let go = [p 1] == [o 1]", "[o 1]"),
        ("let go = [p 1] == [q 1]", "[q 1]"),
        ("let go = [q 1] == [p 1]", "[p 1]"),
        ("let go = (p 1, 1) == (q 1, 1)", "(q 1, 1)"),
        (
            "let go = [Just (p 1)] == [Just (q 1), Nothing]",
            "[Just (q 1), Nothing]",
        ),
        ("let go = (p 1, []) == (q 1, [1])", "[]"),
    ] {
        let errors = errors(expression);
        assert!(
            errors
                .iter()
                .any(|error| error == &format!("SES-T0101 {at}")),
            "{expression}: {errors:?}"
        );
    }
}

/// Typing each literal twice at every level would take minutes here.
#[test]
fn nested_comparisons_do_not_double_the_work() {
    let mut value = "a == { b: True, xs: [] }".to_owned();
    for _ in 0..40 {
        value = format!("a == {{ b: {value}, xs: [] }}");
    }
    let expression = format!("fn go a: {{ b: Bool, xs: Array<Int> }} -> Bool = {value}");
    assert_eq!(errors(&expression), Vec::<String>::new());
}
