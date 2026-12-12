//! A `do` block whose `Monad` nothing fixes is an error wherever it is
//! written, and the errors inside such a block are reported too (spec 4.13).
use seseragi_driver::{compile_module, CompileInput};

const PRELUDE: &str =
    "fn f n: Int -> Int = n\nfn k m: Maybe<Int> -> Int = 1\neffect fn main = println \"x\"\n";

const NOT_MONADIC: &str = "do.result-type-not-monadic";
const OTHER_MONAD: &str = "do.monad-constructor-mismatch";
const REFUTABLE: &str = "do.refutable-bind-pattern";
const ARGUMENT: &str = "call.argument-type-mismatch";

/// The message key of each error and the source it points at.
fn errors(declaration: &str) -> Vec<(String, String)> {
    let source = format!("{PRELUDE}{declaration}\n");
    let Err(error) = compile_module(CompileInput::new(
        "do-without-monad.ssrg",
        "fixture/do-without-monad",
        &source,
    )) else {
        return Vec::new();
    };
    error
        .diagnostics
        .iter()
        .map(|d| {
            (
                d.message_key.clone(),
                source[d.primary.start..d.primary.end].to_owned(),
            )
        })
        .collect()
}

fn assert_errors(declaration: &str, expected: &[(&str, &str)]) {
    let expected = expected
        .iter()
        .map(|(key, at)| ((*key).to_owned(), (*at).to_owned()))
        .collect::<Vec<_>>();
    assert_eq!(errors(declaration), expected, "{declaration}");
}

/// Every place where `inner` is a `do` block without an expected type.
fn places(inner: &str) -> Vec<String> {
    let inner = format!("do {{ {inner} }}");
    let in_do = format!("do {{\n  let r = {inner}\n  v <- r\n  pure v\n}}");
    let unused = format!("do {{\n  let r = {inner}\n  pure 1\n}}");
    let in_block = format!("{{\n  let r = {inner}\n  r\n}}");
    let mut places = vec![
        format!("let b = {inner}"),
        format!("let b = [{inner}]"),
        format!("let b = \\n: Int -> {inner}"),
        format!("effect fn b = println (show ({inner}))"),
    ];
    for (type_ref, body) in [
        ("Maybe<Int>", &in_do),
        ("Maybe<Int>", &unused),
        ("Maybe<Int>", &in_block),
        ("Either<String, Int>", &in_do),
    ] {
        places.push(format!("let b: {type_ref} = {body}"));
        places.push(format!("fn b u: Unit -> {type_ref} = {body}"));
    }
    places
}

#[test]
fn a_do_block_without_a_monad_is_reported_once() {
    for (inner, at) in [
        ("let z = 1; pure z", "pure z"),
        ("pure 1", "pure 1"),
        ("u <- 1; pure u", "1"),
    ] {
        for declaration in places(inner) {
            assert_errors(&declaration, &[(NOT_MONADIC, at)]);
        }
    }
}

#[test]
fn an_error_inside_a_do_block_without_a_monad_is_reported() {
    for inner in [
        "let z = f \"x\"; pure z",
        "let z = f \"x\"; z",
        "u <- f \"x\"; pure u",
        "f \"x\"; pure 1",
        "pure (f \"x\")",
    ] {
        for declaration in places(inner) {
            assert_errors(&declaration, &[(ARGUMENT, "\"x\"")]);
        }
    }
}

#[test]
fn an_error_before_a_statement_that_is_not_monadic_is_reported_with_it() {
    for declaration in places("let z = f \"x\"; u <- 1; pure u") {
        assert_errors(&declaration, &[(ARGUMENT, "\"x\""), (NOT_MONADIC, "1")]);
    }
}

#[test]
fn an_undefined_name_inside_a_do_block_without_a_monad_is_reported_alone() {
    for declaration in places("let z = nope; pure z") {
        let errors = errors(&declaration);
        assert_eq!(errors.len(), 1, "{declaration}\n{errors:#?}");
        assert_eq!(errors[0].1, "nope", "{declaration}");
    }
}

#[test]
fn a_top_level_let_reports_the_errors_of_its_own_do_block() {
    for (body, expected) in [
        ("do { u <- Right 1; pure 1 }", (OTHER_MONAD, "Right 1")),
        (
            "do { println \"a\"; pure 1 }",
            (OTHER_MONAD, "println \"a\""),
        ),
        (
            "do { Just u <- Just (Just 1); pure u }",
            (REFUTABLE, "Just u"),
        ),
        ("do { u <- f \"x\"; pure u }", (ARGUMENT, "\"x\"")),
    ] {
        assert_errors(&format!("let b: Maybe<Int> = {body}"), &[expected]);
        assert_errors(&format!("fn b u: Unit -> Maybe<Int> = {body}"), &[expected]);
    }
}

#[test]
fn an_effect_body_reports_a_do_block_that_mixes_monads() {
    assert_errors(
        "effect fn b = println (show (k (do { u <- Right 1; pure u })))",
        &[(OTHER_MONAD, "Right 1")],
    );
}

#[test]
fn a_do_block_whose_monad_is_fixed_still_compiles() {
    for declaration in [
        // The first bind fixes the monad.
        "let b: Maybe<Int> = do {\n  let r = do { u <- Just 1; pure u }\n  v <- r\n  pure v\n}",
        // The final expression does.
        "let b = do { let z = 1; Just z }",
        // The annotation does.
        "let b: Maybe<Int> = do {\n  let r: Maybe<Int> = do { let z = 1; pure z }\n  v <- r\n  pure v\n}",
        "let b: Effect<{ console: Console }, ConsoleError, Unit> = do { println \"a\"; println \"b\" }",
        // An Effect body runs the inner block as an Effect.
        "effect fn b = do {\n  let r = do { let z = 1; pure z }\n  v <- r\n  println (show v)\n}",
        "effect fn b = println (show (k (do { u <- Just 1; pure u })))",
    ] {
        assert_errors(declaration, &[]);
    }
}

#[test]
fn an_error_inside_a_do_block_whose_monad_is_fixed_is_reported() {
    for declaration in [
        "let b: Maybe<Int> = do {\n  let r = do { u <- Just 1; let z = f \"x\"; pure z }\n  v <- r\n  pure v\n}",
        "let b: Maybe<Int> = do {\n  let r: Maybe<Int> = do { let z = f \"x\"; pure z }\n  v <- r\n  pure v\n}",
        "effect fn b = do {\n  let r = do { let z = f \"x\"; pure z }\n  v <- r\n  println (show v)\n}",
    ] {
        assert_errors(declaration, &[(ARGUMENT, "\"x\"")]);
    }
}
