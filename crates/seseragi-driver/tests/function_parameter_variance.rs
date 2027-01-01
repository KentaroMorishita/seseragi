//! Spec 2.7: a function takes the value that the expected function type passes.

use seseragi_driver::{analyze_module, CompileInput};

const FUNCTIONS: &str = r#"
struct Handler { run: { y: Int } -> String }
fn name r: { x: String, y: Int } -> String = r.x
fn nameAt i: Int -> r: { x: String, y: Int } -> String = r.x
fn count r: { y: Int } -> String = show r.y
fn take f: ({ y: Int } -> String) -> String = f { y: 1 }
fn takeOptional f: ({ x?: String, y: Int } -> String) -> String = f { y: 1 }
fn takeAt f: (Int -> { y: Int } -> String) -> String = f 1 { y: 1 }
fn takePair pair: ({ y: Int } -> String, Int) -> Int = 1
fn takeMaybe f: Maybe<{ y: Int } -> String> -> Int = 1
fn takeArray f: Array<{ y: Int } -> String> -> Int = 1
fn twice k: ((({ y: Int } -> String) -> String) -> String) -> String = k (\f -> f { y: 1 })
fn useName h: (({ x: String, y: Int } -> String) -> String) -> String = h name
fn apply<A> a: A -> f: (A -> String) -> String = f a
fn both<A> f: (A -> String) -> g: (A -> String) -> a: A -> String = f a + g a
fn pair<A> p: (A -> String, A -> String) -> a: A -> String = match p { (f, g) -> f a + g a }
fn all<A> fs: Array<A -> String> -> a: A -> String = show [f a | f <- fs]
fn optional r: { z?: Int } -> String = show r.z
fn full -> { x: String, y: Int } = { x: "a", y: 1 }
fn part -> { y: Int } = { y: 1 }
"#;

fn errors(expression: &str) -> Vec<(String, String)> {
    let source = format!("{FUNCTIONS}\n{expression}\n");
    analyze_module(CompileInput::new("m.ssrg", "fixture/variance", &source))
        .diagnostics
        .diagnostics
        .into_iter()
        .map(|diagnostic| (diagnostic.code.to_string(), format!("{diagnostic:?}")))
        .collect()
}

#[test]
fn a_function_that_needs_a_field_the_caller_does_not_pass_is_rejected() {
    for expression in [
        "let bad = take name",
        "let bad = takeOptional name",
        "let bad = takeAt nameAt",
        "let bad = takePair (name, 1)",
        "let bad = takeMaybe (Just name)",
        "let bad = takeArray [name]",
        "let bad = twice useName",
        "let bad = apply (part ()) name",
        "let bad = both count name (part ())",
        "let bad = pair (count, name) (part ())",
        "let bad = all [count, name] (part ())",
        // The branches have different types, and no single one is expected yet.
        "let bad = both optional count (if True then full () else part ())",
        "let bad = Handler { run: name }",
        "let bad: { y: Int } -> String = name",
        "fn bad -> ({ y: Int } -> String) = name",
    ] {
        let errors = errors(expression);
        assert_eq!(errors.len(), 1, "{expression}: {errors:#?}");
        assert!(
            errors[0].0.starts_with("SES-T"),
            "{expression}: {errors:#?}"
        );
    }
}

#[test]
fn a_function_that_ignores_a_passed_field_is_accepted() {
    for expression in [
        "let good: { x: String, y: Int } -> String = count",
        "let good = take count",
        "let good = apply { x: \"a\", y: 1 } count",
        "let good = both count name { x: \"a\", y: 1 }",
        "let good = both name count { x: \"a\", y: 1 }",
        "let good = { x: \"a\", y: 1 } |> both count name",
        "let good: { x: String, y: Int } -> String = both count name",
        "let good = pair (count, name) { x: \"a\", y: 1 }",
        "let good = all [count, name] { x: \"a\", y: 1 }",
        "let good = all [name, count] { x: \"a\", y: 1 }",
        "let good = [count, name, count]",
        "let good = both optional name (full ())",
        "let good = both name optional (full ())",
        "fn good r: { x: String, y: Int } -> String = both optional name r",
        "let good = both optional name (if True then full () else full ())",
        "let good = both optional name (match True { True -> full ()\n False -> full () })",
        "let good = both optional name { let r = full ()\n r }",
        "let good = useName (\\f -> f { x: \"a\", y: 1 })",
    ] {
        let errors = errors(expression);
        assert!(errors.is_empty(), "{expression}: {errors:#?}");
    }
}

#[test]
fn the_difference_names_the_field_the_function_needs() {
    for (expression, expected) in [
        (
            "let bad = take name",
            "parameter 1.x is required by the function, but the expected type does not pass it",
        ),
        (
            "let bad = takeOptional name",
            "parameter 1.x is required by the function, but the expected type passes it as optional",
        ),
    ] {
        let errors = errors(expression);
        assert!(errors[0].1.contains(expected), "{expression}: {errors:#?}");
    }
}
