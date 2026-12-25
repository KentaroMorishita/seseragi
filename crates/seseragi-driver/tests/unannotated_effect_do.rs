//! A `do` block without an annotation takes its Effect or Stream from all its
//! actions (spec 4.13 and 5). These check the errors and the checking time;
//! `examples/spec/fixtures/rust-backend/unannotated-effect-do` runs the
//! accepted forms on both targets.
use seseragi_driver::{analyze_module, CompileInput};
use std::time::{Duration, Instant};

/// The message key of each error and the source it points at.
fn errors(source: &str) -> Vec<(String, String)> {
    analyze_module(CompileInput::new(
        "effect-do.ssrg",
        "fixture/effect-do",
        source,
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

/// Every place where `block` is a `do` block without an expected type.
fn places(block: &str) -> Vec<String> {
    vec![
        format!("let b = {block}"),
        format!("let b = ({block}, 1)"),
        format!("let b = \\n: Int -> {block}"),
        format!("fn b u: Unit -> Int = {{\n  let r = {block}\n  1\n}}"),
        format!("let b: Maybe<Int> = do {{\n  let r = {block}\n  pure 1\n}}"),
        format!("effect fn b = do {{\n  let rs = [{block}]\n  println \"c\"\n}}"),
    ]
}

#[test]
fn an_error_in_an_effect_block_is_reported_once() {
    for (block, key, at) in [
        (
            "do { println \"a\"; fail \"x\" }",
            "call.argument-type-mismatch",
            "\"x\"",
        ),
        (
            "do { println \"a\"; println (show (f \"x\")) }",
            "call.argument-type-mismatch",
            "\"x\"",
        ),
        (
            "do { println \"a\"; let z = f \"x\"; println (show z) }",
            "call.argument-type-mismatch",
            "\"x\"",
        ),
        (
            "do { println \"a\"; Just 1 }",
            "do.monad-constructor-mismatch",
            "Just 1",
        ),
        (
            "do { u <- Just 1; println (show u) }",
            "do.monad-constructor-mismatch",
            "println (show u)",
        ),
        (
            "do { line <- readLine (); println \"a\" }",
            "do.monad-constructor-mismatch",
            "println \"a\"",
        ),
        (
            "do { println \"a\"; Just n <- succeed (Just 1); println (show n) }",
            "do.refutable-bind-pattern",
            "Just n",
        ),
        // Nothing fixes the success type of `fail "x"`.
        (
            "do { succeed 1; fail \"x\" }",
            "call.type-arguments-unresolved",
            "fail \"x\"",
        ),
        ("do { pure 1 }", "do.result-type-not-monadic", "pure 1"),
    ] {
        for declaration in places(block) {
            let source = format!("fn f n: Int -> Int = n\n{declaration}\n");
            assert_eq!(
                errors(&source),
                [(key.to_owned(), at.to_owned())],
                "{source}"
            );
        }
    }
}

#[test]
fn an_effect_block_needs_no_annotation() {
    for block in [
        "do { println \"a\"; println \"b\" }",
        "do { let n = 1; println (show n) }",
        "do { n <- succeed 1; pure (n + 1) }",
        "do { if 1 > 2 then println \"a\" else pure (); println \"b\" }",
        "do { n <- succeed 1; if n > 1 then fail \"x\" else pure n }",
    ] {
        for declaration in places(block) {
            let source = format!("{declaration}\n");
            assert_eq!(errors(&source), [], "{source}");
        }
    }
}

/// A generic parameter `Effect<R, E, A>` leaves the monad to the block.
#[test]
fn an_effect_block_fixes_the_type_of_a_generic_parameter() {
    for declaration in [
        "let b = same (do { println \"a\"; println \"b\" })",
        "let b = same (do { n <- succeed 1; pure (n + 1) })",
        "fn b u: Unit -> Int = {\n  let r = same (do { println \"a\"; println \"b\" })\n  1\n}",
    ] {
        let source =
            format!("fn same<R, E, A> e: Effect<R, E, A> -> Effect<R, E, A> = e\n{declaration}\n");
        assert_eq!(errors(&source), [], "{source}");
    }
}

/// Only the final expression succeeds with the value of the block.
#[test]
fn a_dropped_action_keeps_its_own_success_type() {
    for block in [
        "do { same (acquire ()) release; succeed () }",
        "do { _ <- same (acquire ()) release; succeed () }",
    ] {
        for statement in [
            format!("let e: Effect<{{}}, Never, Unit> = {block}"),
            format!("let e = {block}"),
            format!("_ <- fork ({block})"),
        ] {
            let source = format!(
                "import {{ fork }} from \"std/effect\"\n\
                 fn acquire u: Unit -> Effect<{{}}, Never, Int> = succeed 1\n\
                 fn release n: Int -> Unit = ()\n\
                 fn same<R, E, A> e: Effect<R, E, A> -> f: (A -> Unit) -> Effect<R, E, A> = e\n\
                 effect fn b = do {{\n  {statement}\n  println \"c\"\n}}\n"
            );
            assert_eq!(errors(&source), [], "{source}");
        }
    }
}

/// An Effect body runs the blocks inside it as Effects too, so each of their
/// actions has to be one.
#[test]
fn a_block_inside_an_effect_body_reports_an_action_of_another_type() {
    const MISMATCH: &str = "do.monad-constructor-mismatch";
    for (block, key, at) in [
        ("do { Just 1; println \"b\" }", MISMATCH, "Just 1"),
        ("do { 1; println \"b\" }", MISMATCH, "1"),
        ("do { n <- Just 1; println \"b\" }", MISMATCH, "Just 1"),
        ("do { println \"b\"; () }", MISMATCH, "()"),
        (
            "do { do { Just 1; println \"c\" }; println \"b\" }",
            MISMATCH,
            "Just 1",
        ),
        ("do { println \"b\"; nope }", "name.unresolved", "nope"),
        (
            "do { println \"b\"; let n = 1 }",
            "do.missing-final-expression",
            "do { println \"b\"; let n = 1 }",
        ),
    ] {
        for statement in [
            format!("let e = {block}"),
            format!("_ <- fork ({block})"),
            format!("forEach (\\_ -> {block}) [1]"),
            format!("if True then {block} else println \"d\""),
        ] {
            let source = format!(
                "import {{ fork }} from \"std/effect\"\n\
                 effect fn b = do {{\n  {statement}\n  println \"c\"\n}}\n"
            );
            assert_eq!(
                errors(&source),
                [(key.to_owned(), at.to_owned())],
                "{source}"
            );
        }
    }
}

/// The first action after the `let`s, or else the final expression, fixes the
/// monad of a block inside an Effect body, as it does elsewhere.
#[test]
fn a_block_inside_an_effect_body_may_start_with_a_let() {
    for statement in [
        "let m = do { Just 1 }",
        "let m = do { let n = 1; Just n }",
        "let m = do { let n = 1; let (p, q) = (n, n); x <- Just p; Just (x + q) }",
        "let m = do { let g = \\x -> x; Right (g 1) }",
        "let m = [1, 2] |> map (\\a -> do { let b = a + 1; Just b })",
        "let m = do { let k = 2; x <- stream.fromArray [1, k]; pure (x + 1) }",
        "let m = do { let k = 2; println (show k) }",
        "let m = do { let k = 2; succeed k }",
    ] {
        let source = format!(
            "import * as stream from \"std/stream\"\n\
             effect fn b = do {{\n  {statement}\n  println \"c\"\n}}\n"
        );
        assert_eq!(errors(&source), [], "{source}");
    }
}

/// The actions of the block agree, so only the expression with the error is
/// at fault. The name that a failed `<-` binds does not repeat the error.
#[test]
fn a_block_inside_an_effect_body_does_not_repeat_an_error_of_its_statements() {
    const MISMATCH: &str = "do.monad-constructor-mismatch";
    const ARGUMENT: &str = "call.argument-type-mismatch";
    for (statement, key, at) in [
        (
            "let m = do { x <- Just 1; pure (f \"x\") }",
            ARGUMENT,
            "\"x\"",
        ),
        (
            "let m = do { x <- Just 1; Just (f \"x\") }",
            ARGUMENT,
            "\"x\"",
        ),
        ("let r = do { c <- load; println c }", MISMATCH, "load"),
        (
            "forEach (\\_ -> do { c <- load; let d = c; println d }) [1]",
            MISMATCH,
            "load",
        ),
    ] {
        let source = format!(
            "fn f n: Int -> Int = n\n\
             effect fn load n: Int -> String = succeed (show n)\n\
             effect fn b = do {{\n  {statement}\n  println \"c\"\n}}\n"
        );
        assert_eq!(
            errors(&source),
            [(key.to_owned(), at.to_owned())],
            "{source}"
        );
    }
}

/// The block has the type that its annotation would spell.
#[test]
fn an_effect_block_joins_its_services_and_its_failure() {
    const BLOCK: &str =
        "do {\n  n <- effects.service (\\env: { seed: Int } -> env.seed)\n  println (show n)\n  pure n\n}";
    let source = |annotation: &str| {
        format!(
            "import * as effects from \"std/effect\"\nlet b = {BLOCK}\nlet c: {annotation} = b\n"
        )
    };
    assert_eq!(
        errors(&source(
            "Effect<{ console: Console, seed: Int }, ConsoleError, Int>"
        )),
        []
    );
    for annotation in [
        "Effect<{ console: Console }, ConsoleError, Int>",
        "Effect<{ console: Console, seed: Int }, Never, Int>",
        "Effect<{ console: Console, seed: Int }, ConsoleError, String>",
    ] {
        assert_eq!(errors(&source(annotation)).len(), 1, "{annotation}");
    }
}

/// Reads the service `seed` of the given type.
fn seed(field_type: &str) -> String {
    format!("effects.service (\\env: {{ seed: {field_type} }} -> env.seed)")
}

const SERVICE_IMPORTS: &str = "import * as effects from \"std/effect\"\nimport * as streams from \"std/stream\"\nimport * as con from \"std/console\"\nalias Seed = Int\n";

/// One environment cannot hold a service as two types (spec 5.4).
#[test]
fn a_service_that_two_actions_need_with_different_types_is_an_error() {
    let actions = |first: &str, second: &str| {
        format!("do {{\n  a <- {first}\n  println \"x\"\n  b <- {second}\n  succeed b\n}}")
    };
    let block = actions(&seed("Int"), &seed("String"));
    // Needs nothing but `seed`, which the nested forms provide.
    let seeds = format!(
        "do {{\n  a <- {}\n  b <- {}\n  succeed b\n}}",
        seed("Int"),
        seed("String")
    );
    let nested = [
        ("effect fn b u: Unit = ", ""),
        (
            "effect fn b -> Unit = do {\n  let r = ",
            "\n  succeed ()\n}",
        ),
        ("effect fn b -> String = effects.provide { seed: 1 } (", ")"),
        (
            "effect fn b -> String = do {\n  r <- effects.provide { seed: 1 } (",
            ")\n  succeed r\n}",
        ),
        (
            "effect fn b -> Unit = effects.scoped $ do {\n  let r = ",
            "\n  succeed ()\n}",
        ),
    ];
    let mut cases = places(&block)
        .into_iter()
        .chain(nested.map(|(before, after)| format!("{before}{seeds}{after}")))
        .map(|place| (place, seed("String")))
        .collect::<Vec<_>>();
    let streams = |field_type: &str| format!("streams.fromEffect ({})", seed(field_type));
    cases.push((
        format!(
            "let b = do {{\n  a <- {}\n  {}\n}}",
            streams("Int"),
            streams("String")
        ),
        streams("String"),
    ));
    let missed = cases
        .into_iter()
        .filter_map(|(source, at)| {
            let found = errors(&format!("{SERVICE_IMPORTS}{source}\n"));
            let expected = [("effect.service-type-conflict".to_owned(), at)];
            (found != expected).then(|| format!("{source}\n{found:?}"))
        })
        .collect::<Vec<_>>();
    assert!(missed.is_empty(), "{}", missed.join("\n\n"));
}

/// A block may need one type twice, spelled in two ways. The services of the
/// block still take part in the conflict of the block around it.
#[test]
fn a_service_with_two_spellings_of_one_type_conflicts_with_another_type() {
    let first = seed("{ a: Int, b: String }");
    let second = seed("{ b: String, a: Int }");
    let inner = format!("do {{\n  x <- {first}\n  {second}\n}}");
    for outer in ["effect fn b u: Unit", "let b"] {
        let source = |last: &str| {
            format!("{SERVICE_IMPORTS}let inner = {inner}\n{outer} = do {{\n  n <- inner\n  t <- {last}\n  succeed n\n}}\n")
        };
        assert_eq!(
            errors(&source(&seed("String"))),
            [("effect.service-type-conflict".to_owned(), seed("String"))],
            "{outer}"
        );
        assert_eq!(errors(&source(&first)), [], "{outer}");
        assert_eq!(errors(&source(&second)), [], "{outer}");
    }
}

/// The effect function around a block with a conflict does not repeat the
/// error.
#[test]
fn a_service_conflict_inside_a_block_is_reported_once() {
    let inner = format!("do {{\n  x <- {}\n  {}\n}}", seed("Int"), seed("String"));
    for last in ["Int", "String", "Bool"] {
        let source = format!(
            "{SERVICE_IMPORTS}let inner = {inner}\neffect fn b u: Unit = do {{\n  n <- inner\n  t <- {}\n  succeed t\n}}\n",
            seed(last)
        );
        assert_eq!(
            errors(&source),
            [("effect.service-type-conflict".to_owned(), seed("String"))],
            "{last}"
        );
    }
}

#[test]
fn a_service_that_two_actions_need_with_one_type_is_joined() {
    for (first, second) in [
        ("Int", "Int"),
        ("Seed", "Int"),
        ("Console", "con.Console"),
        ("Maybe<Seed>", "Maybe<Int>"),
    ] {
        let block = format!(
            "do {{\n  a <- {}\n  b <- {}\n  succeed ()\n}}",
            seed(first),
            seed(second)
        );
        for place in places(&block)
            .into_iter()
            .chain([format!("effect fn b u: Unit = {block}")])
        {
            assert_eq!(
                errors(&format!("{SERVICE_IMPORTS}{place}\n")),
                [],
                "{place}"
            );
        }
    }
}

/// Finding the joined type must not type the statements again at every level.
#[test]
fn nested_effect_blocks_do_not_multiply_the_checking_time() {
    // Unoptimized frames need more than the 2 MiB of a test thread at this
    // depth. The CLI has 8 MiB.
    std::thread::Builder::new()
        .stack_size(8 * 1024 * 1024)
        .spawn(check_nested_effect_blocks)
        .unwrap()
        .join()
        .unwrap();
}

fn check_nested_effect_blocks() {
    for wrap in [
        |block: &str| format!("do {{\n  println \"a\"\n  let r = {block}\n  r\n}}"),
        |block: &str| format!("do {{\n  let r = {block}\n  println \"a\"\n  r\n}}"),
        |block: &str| format!("do {{\n  println \"a\"\n  let r = [{block}]\n  println \"b\"\n}}"),
        |block: &str| format!("do {{\n  println \"a\"\n  forEach (\\n -> {block}) [1]\n}}"),
    ] {
        let block = (0..8).fold("println \"x\"".to_owned(), |block, _| wrap(&block));
        for declaration in ["let b", "effect fn b"] {
            let source = format!("{declaration} = {block}\n");
            let start = Instant::now();
            assert_eq!(errors(&source), []);
            let elapsed = start.elapsed();
            assert!(elapsed < Duration::from_secs(20), "{elapsed:?}");
        }
    }
}
