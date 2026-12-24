//! The environment of an `Effect` or a `Stream` is a record without optional
//! fields (spec 5.5).
use seseragi_driver::{compile_module, CompileInput};

const PRELUDE: &str = "import { Stream } from \"std/stream\"\nalias App<R> = Effect<R, Never, Int>\nalias Flags = { seed?: Int }\npub effect fn main = println \"x\"\n";

fn compile(source: &str) -> Vec<(String, String, String)> {
    let source = format!("{PRELUDE}{source}\n");
    let Err(error) = compile_module(CompileInput::new("main.ssrg", "main.ssrg", &source)) else {
        return Vec::new();
    };
    error
        .diagnostics
        .into_iter()
        .map(|diagnostic| {
            let at = &source[diagnostic.primary.start..diagnostic.primary.end];
            (diagnostic.code, diagnostic.message_key, at.to_owned())
        })
        .collect()
}

fn refused(source: &str, message_key: &str, at: &str) {
    assert_eq!(
        compile(source),
        [(
            "SES-E0001".to_owned(),
            message_key.to_owned(),
            at.to_owned()
        )],
        "{source}"
    );
}

#[test]
fn an_optional_field_is_refused_where_it_is_written() {
    for (source, at) in [
        (
            "pub fn a u: Unit -> Effect<{ seed?: Int }, Never, Int> = succeed 1",
            "seed",
        ),
        (
            "pub fn a u: Unit -> Effect<Flags, Never, Int> = succeed 1",
            "Flags",
        ),
        (
            "pub fn a u: Unit -> App<{ seed?: Int }> = succeed 1",
            "seed",
        ),
        (
            "pub fn a s: Stream<{ seed?: Int }, Never, Int> -> Int = 1",
            "seed",
        ),
        (
            "alias Bad<A> = Effect<{ seed?: Int }, Never, A>\npub fn a e: Bad<Int> -> Int = 1",
            "seed",
        ),
    ] {
        refused(source, "effect.environment-optional-field", at);
    }
}

#[test]
fn an_environment_that_is_not_a_record_is_refused() {
    for (environment, at) in [
        ("Int", "Int"),
        ("(Int, Int)", "(Int, Int)"),
        ("Int -> Int", "Int -> Int"),
    ] {
        refused(
            &format!("pub fn a e: Effect<{environment}, Never, Int> -> Int = 1"),
            "effect.environment-not-record",
            at,
        );
    }
    refused(
        "pub fn a e: App<Int> -> Int = 1",
        "effect.environment-not-record",
        "Int",
    );
}

#[test]
fn records_and_type_parameters_are_environments() {
    for source in [
        "pub fn a u: Unit -> Effect<{}, Never, Int> = succeed 1",
        "pub fn a u: Unit -> Effect<{ seed: Int }, Never, Int> = succeed 1",
        "pub fn a u: Unit -> Effect<{ config: { seed?: Int } }, Never, Int> = succeed 1",
        "pub fn a<R> e: Effect<R, Never, Int> -> Int = 1",
        "pub fn a<R> e: Effect<R & { seed: Int }, Never, Int> -> Int = 1",
        "alias Env<A> = { seed: A }\npub fn a u: Unit -> Effect<Env<Int>, Never, Int> = succeed 1",
        "alias Handler<R> = Int -> Effect<R, Never, Int>\npub fn a<R> h: Handler<R> -> Int = 1",
        "alias Maybes<F<_>> = F<Int>\npub fn a h: Maybes<Maybe> -> Int = 1",
        "alias Both<R, A> = Effect<R, Never, A>\npub fn a e: Both<{}, { seed?: Int }> -> Int = 1",
    ] {
        assert_eq!(compile(source), [], "{source}");
    }
}

#[test]
fn an_alias_reports_the_argument_that_it_uses_as_an_environment() {
    let optional = "effect.environment-optional-field";
    let not_record = "effect.environment-not-record";
    for (alias, used, message_key, at) in [
        (
            "Handler<R> = Int -> Effect<R, Never, Int>",
            "Handler<{ seed?: Int }>",
            optional,
            "seed",
        ),
        (
            "Rec<R> = { run: Effect<R, Never, Int> }",
            "Rec<Flags>",
            optional,
            "Flags",
        ),
        (
            "M<R> = Maybe<Effect<R, Never, Int>>",
            "M<Int>",
            not_record,
            "Int",
        ),
        (
            "Logged<R> = Effect<R & { console: Console }, Never, Int>",
            "Logged<{ seed?: Int }>",
            optional,
            "seed",
        ),
        (
            "Logged<R> = Effect<R & { console: Console }, Never, Int>",
            "Logged<Int>",
            not_record,
            "Int",
        ),
        (
            "Twice<R> = Maybe<App<R>>",
            "Twice<{ seed?: Int }>",
            optional,
            "seed",
        ),
    ] {
        refused(
            &format!("alias {alias}\npub fn a h: {used} -> Int = 1"),
            message_key,
            at,
        );
    }
}

#[test]
fn the_success_type_with_the_same_type_is_not_reported() {
    let source = format!(
        "{PRELUDE}alias Both<A, R> = Effect<R, Never, A>\npub fn a h: Both<Int, Int> -> Int = 1\n"
    );
    let error = compile_module(CompileInput::new("main.ssrg", "main.ssrg", &source)).unwrap_err();
    let [diagnostic] = error.diagnostics.as_slice() else {
        panic!("{:#?}", error.diagnostics);
    };
    let second = source.find("Int, Int>").unwrap() + "Int, ".len();
    assert_eq!(diagnostic.primary.start, second);
}
