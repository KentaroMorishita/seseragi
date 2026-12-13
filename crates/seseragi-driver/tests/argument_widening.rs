//! The services and the failure of a generic call come from all its arguments.

use seseragi_driver::{compile_module, CompileInput};

const HELPERS: &str = "\
import * as effects from \"std/effect\"
import * as streams from \"std/stream\"
fn same<R, E, A> x: Effect<R, E, A> -> y: Effect<R, E, A> -> Effect<R, E, A> = y
fn pick<A> x: A -> y: A -> A = y
fn fromArray<R, E, A> x: Array<Effect<R, E, A>> -> y: Effect<R, E, A> -> Effect<R, E, A> = y
fn plainThenArray<R, E, A> x: Effect<R, E, A> -> y: Array<Effect<R, E, A>> -> Effect<R, E, A> = x
fn plainThenField<R, E, A> x: Effect<R, E, A> -> y: { run: Effect<R, E, A> } -> Effect<R, E, A> = x
fn handle<R, E, A> x: Effect<R, E, A> -> f: (E -> A) -> Effect<R, E, A> = x
fn sameStream<R, E, A> x: streams.Stream<R, E, A> -> y: streams.Stream<R, E, A> -> streams.Stream<R, E, A> = y
fn plain u: Unit -> Effect<{}, Never, Int> = succeed 1
fn text u: Unit -> Effect<{}, String, Int> = effects.fail \"x\"
fn number u: Unit -> Effect<{}, Int, Int> = effects.fail 1
fn word u: Unit -> Effect<{}, Never, String> = succeed \"x\"
fn a u: Unit -> Effect<{ a: Int }, Never, Int> = effects.service (\\env -> env.a)
fn b u: Unit -> Effect<{ b: Int }, Never, Int> = effects.service (\\env -> env.b)
fn otherA u: Unit -> Effect<{ a: String }, Never, Int> = effects.service (\\env -> 1)
";

fn diagnostics(declaration: &str) -> Vec<String> {
    let source = format!("{HELPERS}{declaration}\n");
    let input = CompileInput::new("main.ssrg", "fixture/argument-widening", &source);
    match compile_module(input) {
        Ok(_) => Vec::new(),
        Err(errors) => errors
            .diagnostics
            .into_iter()
            .map(|diagnostic| format!("{} {}", diagnostic.code, diagnostic.message_key))
            .collect(),
    }
}

fn accepts(declarations: &[&str]) {
    for declaration in declarations {
        let found = diagnostics(declaration);
        assert!(found.is_empty(), "{declaration}\n{found:#?}");
    }
}

fn rejects(declarations: &[&str]) {
    for declaration in declarations {
        let found = diagnostics(declaration);
        assert!(
            found.iter().any(|found| found.starts_with("SES-T0101")),
            "{declaration}\n{found:#?}"
        );
    }
}

#[test]
fn argument_order_does_not_decide_services_or_failures() {
    accepts(&[
        "let r: Effect<{}, String, Int> = same (plain ()) (text ())",
        "let r: Effect<{}, String, Int> = same (text ()) (plain ())",
        "let r: Effect<{ a: Int }, Never, Int> = same (plain ()) (a ())",
        "let r: Effect<{ a: Int }, String, Int> = { let joined = same (a ()) (text ()); joined }",
        "let r: Effect<{ a: Int, b: Int }, Never, Int> = { let joined = same (a ()) (b ()); joined }",
        "let r: Effect<{ a: Int, b: Int }, String, Int> = { let joined = same (text ()) (same (a ()) (b ())); joined }",
        "let r: Effect<{ a: Int }, String, Int> = { let joined = pick (text ()) (a ()); joined }",
        "let r: Effect<{}, String, Int> = { let joined = same (plain ()) (effects.fail \"x\"); joined }",
    ]);
}

#[test]
fn a_callers_requirement_parameter_joins_other_services() {
    accepts(&[
        "fn keep<R> x: Effect<R, String, Int> -> Effect<R, String, Int> = { let joined = same (plain ()) x; joined }",
        "fn add<R> x: Effect<R, Never, Int> -> Effect<R & { a: Int }, Never, Int> = { let joined = same x (a ()); joined }",
    ]);
}

#[test]
fn streams_widen_as_effects_do() {
    accepts(&[
        "let r: streams.Stream<{ a: Int }, String, Int> = { let joined = sameStream (streams.fromEffect (text ())) (streams.fromEffect (a ())); joined }",
        "let r: streams.Stream<{ a: Int, b: Int }, Never, Int> = { let joined = streams.concat (streams.fromEffect (a ())) (streams.fromEffect (b ())); joined }",
    ]);
    rejects(&[
        "let r = sameStream (streams.fromEffect (text ())) (streams.fromEffect (number ()))",
    ]);
}

#[test]
fn a_position_that_does_not_widen_decides_the_parameter() {
    accepts(&[
        "let r: Effect<{ a: Int }, Never, Int> = { let first = plainThenArray (plain ()) [a ()]; first }",
        "let r: Effect<{}, String, Int> = { let first = plainThenArray (plain ()) [text (), effects.fail \"y\"]; first }",
        "let r: Effect<{ a: Int }, Never, Int> = { let first = plainThenArray (a ()) [effects.service (\\env -> env.a)]; first }",
        "let r: Effect<{}, Never, Int> = { let first = plainThenArray (plain ()) []; first }",
        // Each element of an array literal widens to the known element type.
        "let r: Effect<{ a: Int }, Never, Int> = { let first = plainThenArray (a ()) [plain ()]; first }",
        "let r: Effect<{}, Never, Int> = { let first = plainThenArray (plain ()) [succeed 1]; first }",
        "let r: Effect<{ a: Int }, Never, Int> = { let first = plainThenField (plain ()) { run: a () }; first }",
        "let r: Effect<{}, Never, Int> = { let first = plainThenField (plain ()) { run: succeed 1 }; first }",
        "let r: Effect<{}, String, Int> = { let first = handle (plain ()) (\\message: String -> 0); first }",
        "let r: Effect<{}, Never, Int> = { let first = handle (plain ()) (\\message -> 0); first }",
    ]);
    rejects(&[
        "let r = { let arrays = [plain ()]; fromArray arrays (a ()) }",
        "let r = { let arrays = [plain ()]; fromArray arrays (text ()) }",
        "let r = handle (text ()) (\\message: Int -> 0)",
        "let r = { let arrays = [plain ()]; plainThenArray (a ()) arrays }",
        "let r = plainThenField (a ()) { run: b () }",
    ]);
}

#[test]
fn other_differences_stay_errors() {
    rejects(&[
        // Two failures, neither of which is `Never`.
        "let r = same (text ()) (number ())",
        "let r = same (plain ()) (same (text ()) (number ()))",
        // The success type does not widen.
        "let r = same (plain ()) (word ())",
        "let r = pick (plain ()) (word ())",
        // One service name with two types.
        "let r = same (a ()) (otherA ())",
        "let r = pick (a ()) (otherA ())",
        // A declared type still limits what the arguments may need.
        "let r: Effect<{}, Never, Int> = same (plain ()) (a ())",
        "let r: Effect<{}, Never, Int> = same (plain ()) (text ())",
        // An Effect inside another constructor does not widen.
        "let r = { let some = Just (plain ()); pick some (Just (a ())) }",
    ]);
}

#[test]
fn a_callback_reads_the_services_that_the_other_argument_needs() {
    accepts(&[
        "let r: Effect<{ a: Int }, Never, Int> = { let read = flatMap (\\x -> effects.service (\\env -> env.a + x)) (a ()); read }",
        "let r: Effect<{ a: Int }, Never, Int> = { let read = same (a ()) (effects.service (\\env -> env.a)); read }",
        "let r: Effect<{ a: Int, b: Int }, Never, Int> = { let both = flatMap (\\x -> b () |> map (\\y -> x + y)) (a ()); both }",
    ]);
}
