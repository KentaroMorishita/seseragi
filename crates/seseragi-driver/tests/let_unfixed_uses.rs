//! A let value whose type stays open takes its type where it is used, as the
//! initializer written there would. `examples/spec/fixtures/rust-backend/
//! let-unfixed-uses` runs the accepted uses on both targets; these check the
//! uses that stay ambiguous or wrong, and how their messages read.
use seseragi_driver::{analyze_module, CompileInput};

fn diagnostics(source: &str) -> Vec<String> {
    analyze_module(CompileInput::new("main.ssrg", "fixture/let", source))
        .diagnostics
        .diagnostics
        .iter()
        .map(|diagnostic| format!("{}: {}", diagnostic.code, diagnostic.message_key))
        .collect()
}

fn serialized(source: &str) -> String {
    serde_json::to_string(
        &analyze_module(CompileInput::new("main.ssrg", "fixture/let", source))
            .diagnostics
            .diagnostics,
    )
    .expect("diagnostics serialize")
}

#[test]
fn an_open_value_on_both_sides_of_equality_is_ambiguous_as_written_inline() {
    let local = r#"
fn value -> Int = {
  let w = Nothing
  if w == Nothing then 0 else 1
}
pub effect fn main = println $ show (value ())
"#;
    let inline = r#"
fn value -> Int = if Nothing == Nothing then 0 else 1
pub effect fn main = println $ show (value ())
"#;
    assert_eq!(diagnostics(local), diagnostics(inline));
    assert_eq!(diagnostics(local).len(), 1);
    assert_eq!(
        diagnostics(local)[0],
        "SES-T0101: call.type-arguments-unresolved"
    );
}

#[test]
fn an_arm_that_leaves_the_part_open_stays_ambiguous() {
    // `v + 1` with an Int result does not choose the type of `v`: the
    // checker never picks an operand type because one instance is visible.
    let source = r#"
fn value -> Int = {
  let w = Nothing
  match w {
    Just v -> v + 1
    Nothing -> 0
  }
}
pub effect fn main = println $ show (value ())
"#;
    let found = diagnostics(source);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].starts_with("SES-T0201"), "{found:?}");
}

#[test]
fn arms_that_disagree_are_a_branch_mismatch() {
    let source = r#"
fn value -> Int = {
  let w = Nothing
  match w {
    Just v -> v
    Nothing -> "zero"
  }
}
pub effect fn main = println $ show (value ())
"#;
    let found = diagnostics(source);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].starts_with("SES-T0101"), "{found:?}");
}

#[test]
fn a_destructured_open_value_never_shows_an_internal_parameter_name() {
    let source = r#"
fn value -> Bool = {
  let (w, _) = (Nothing, 1)
  w == 1
}
pub effect fn main = println $ show (value ())
"#;
    let found = diagnostics(source);
    assert_eq!(found.len(), 1, "{found:?}");
    let serialized = serialized(source);
    assert!(serialized.contains("Maybe<A>"), "{serialized}");
    assert!(!serialized.contains("Let"), "{serialized}");
}

#[test]
fn a_lambda_relates_two_applications_of_one_type_constructor() {
    // `x: F<A>` and `map f x: F<B>` meet in the two branches of the `if`.
    let pure = r#"
let choose = \f -> \c -> \x -> if c then map f x else x

pub effect fn main = do { println "ok" }
"#;
    assert_eq!(diagnostics(pure), Vec::<String>::new());
    let bound = r#"
let choose = \f -> \c -> \x -> if c then flatMap f x else x

pub effect fn main = do { println "ok" }
"#;
    assert_eq!(diagnostics(bound), Vec::<String>::new());
}

#[test]
fn a_call_decides_the_type_constructor_from_its_argument() {
    // The scheme of `choose` is `(A -> B) -> Bool -> F<A> -> F<B>`: a call
    // decides `F` from the argument's constructor, `Maybe` of `Maybe<Int>`.
    let pure = r#"
let choose = \f -> \c -> \x -> if c then map f x else x

pub effect fn main = println $ show (choose (\n -> n + 1) True (Just 1))
"#;
    assert_eq!(diagnostics(pure), Vec::<String>::new());
    let bound = r#"
let choose = \f -> \c -> \x -> if c then flatMap f x else x

pub effect fn main = println $ show (choose (\n -> Just (n + 1)) True (Just 1))
"#;
    assert_eq!(diagnostics(bound), Vec::<String>::new());
}

/// A call that leaves its result open takes the type of the other operand, as
/// it does when a function with the signature of `==` takes both.
#[test]
fn a_generic_call_takes_its_type_from_the_other_operand() {
    for (operand, known) in [
        ("maps.empty ()", "maps.Map<String, Int>"),
        ("arrays.empty ()", "Array<Int>"),
        ("validations.valid 3", "validations.Validation<String, Int>"),
        (
            "validations.fromEither (Right 3)",
            "validations.Validation<String, Int>",
        ),
    ] {
        for comparison in [
            format!("{operand} == known"),
            format!("known == {operand}"),
            format!("known != ({operand})"),
        ] {
            let source = format!(
                "import * as arrays from \"std/array\"\nimport * as maps from \"std/map\"\nimport * as validations from \"std/validation\"\n\npub fn check known: {known} -> Bool = {comparison}\n"
            );
            assert_eq!(diagnostics(&source), Vec::<String>::new(), "{comparison}");
        }
    }
    let source = r#"
import * as lists from "std/non-empty-list"

pub fn before known: lists.NonEmptyList<Int> -> Bool = lists.singleton 1 < known
"#;
    assert_eq!(diagnostics(source), Vec::<String>::new());
}

#[test]
fn generic_calls_that_nothing_fixes_stay_ambiguous() {
    for comparison in ["maps.empty () == maps.empty ()", "maps.empty () == known"] {
        let source = format!(
            "import * as maps from \"std/map\"\n\npub fn check known: Array<Int> -> Bool = {comparison}\n"
        );
        assert_eq!(
            diagnostics(&source),
            ["SES-T0101: call.type-arguments-unresolved"],
            "{comparison}"
        );
    }
}
