//! `Js.nullableToMaybe : Js.Nullable<A> -> Maybe<A>` (spec 7.8) turns a
//! nullable foreign result into an ordinary `Maybe`. The TypeScript output
//! calls the runtime helper; a declaration named `Js` still wins.
use seseragi_driver::{compile_module, CompileInput};

#[test]
fn a_nullable_foreign_result_becomes_maybe_through_the_runtime_helper() {
    let result = compile_module(CompileInput::new(
        "main.ssrg",
        "fixture/js-nullable",
        r#"
foreign "typescript" from "./lookup.mjs" {
  pure fn lookup key: String -> Js.Nullable<String>
}
pub fn found key: String -> Maybe<String> = Js.nullableToMaybe (lookup key)
pub fn convert unit: Unit -> Js.Nullable<Int> -> Maybe<Int> = Js.nullableToMaybe
"#,
    ))
    .unwrap();
    assert!(
        result.diagnostics.diagnostics.is_empty(),
        "{:?}",
        result.diagnostics.diagnostics
    );
    let ts = result.generated.typescript;
    assert!(
        ts.lines().any(|line| line.starts_with("import")
            && line.contains("nullableToMaybe")
            && line.contains("@seseragi/runtime/foreign")),
        "{ts}"
    );
}

#[test]
fn a_declaration_named_js_is_used_before_the_prelude_function() {
    let messages = error_messages(
        "fixture/js-shadow",
        r#"
struct Js { value: Int }
pub fn convert value: Maybe<Int> -> Maybe<Int> = Js.nullableToMaybe value
"#,
    );
    assert!(
        messages
            .iter()
            .any(|message| message.contains("has no method `nullableToMaybe`")),
        "{messages:?}"
    );
}

#[test]
fn an_unknown_js_function_is_reported_by_its_full_name() {
    let messages = error_messages(
        "fixture/js-unknown",
        "pub fn value unit: Unit -> Int = Js.nope 1\n",
    );
    assert!(
        messages.iter().any(|message| message.contains("`Js.nope`")),
        "{messages:?}"
    );
}

fn error_messages(package: &str, source: &str) -> Vec<String> {
    let error = compile_module(CompileInput::new("main.ssrg", package, source))
        .expect_err("the module must not compile");
    error
        .diagnostics
        .iter()
        .flat_map(|diagnostic| diagnostic.related.iter())
        .map(|related| related.message.clone())
        .collect()
}

#[test]
fn js_nullable_is_an_alias_and_every_nullish_type_converts_both_ways() {
    let result = compile_module(CompileInput::new(
        "main.ssrg",
        "fixture/js-nullish",
        r#"
foreign "typescript" from "./lookup.mjs" {
  pure fn both key: String -> Js.UndefinedOr<Js.NullOr<Int>>
  pure fn takes value: Js.Nullable<Int> -> value2: Js.UndefinedOr<Int> -> value3: Js.NullOr<Int> -> Int
}
pub fn found key: String -> Maybe<Int> = Js.nullableToMaybe (both key)
pub fn pass key: String -> value: Maybe<Int> -> Int =
  takes (both key) (Js.maybeToUndefinedOr value) (Js.maybeToNullOr value)
pub fn back value: Js.UndefinedOr<Int> -> Maybe<Int> = Js.undefinedOrToMaybe value
pub fn backNull value: Js.NullOr<Int> -> Maybe<Int> = Js.nullOrToMaybe value
"#,
    ))
    .unwrap();
    assert!(
        result.diagnostics.diagnostics.is_empty(),
        "{:?}",
        result.diagnostics.diagnostics
    );
}
