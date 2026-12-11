//! A local let keeps a type open only when that type is a value's own, as the
//! `A` of `Nothing` is. `examples/spec/fixtures/rust-backend/let-unfixed-values`
//! runs the accepted cases on both targets; these check the boundary.
use seseragi_driver::{analyze_module, CompileInput};

fn diagnostics(source: &str) -> Vec<String> {
    analyze_module(CompileInput::new("main.ssrg", "fixture/let", source))
        .diagnostics
        .diagnostics
        .iter()
        .map(|diagnostic| format!("{}: {}", diagnostic.code, diagnostic.message_key))
        .collect()
}

#[test]
fn a_let_passes_the_open_type_of_an_argument_through_a_generic_call() {
    let source = r#"
fn wrap<A> m: Maybe<A> -> Maybe<A> = m

fn orZero m: Maybe<Int> -> Int = match m {
  Just n -> n
  Nothing -> 0
}

fn orEmpty m: Maybe<String> -> String = match m {
  Just text -> text
  Nothing -> "empty"
}

fn local -> String = {
  let w = wrap Nothing
  `${show (orZero w)} ${orEmpty w}`
}

pub effect fn main = println (local ())
"#;
    assert_eq!(diagnostics(source), Vec::<String>::new());
}

#[test]
fn a_let_reads_its_open_type_apart_from_a_same_spelled_module_type() {
    let source = r#"
type A =
  | First

fn orZero m: Maybe<Int> -> Int = match m {
  Just n -> n
  Nothing -> 0
}

fn localNone -> Int = {
  let none = Nothing
  orZero none
}

pub effect fn main = println $ show (localNone ())
"#;
    assert_eq!(diagnostics(source), Vec::<String>::new());
}

#[test]
fn a_call_that_leaves_its_own_type_argument_open_stays_ambiguous() {
    let source = r#"
import * as effects from "std/effect"

fn value -> Int = {
  let failed = effects.fail "no"
  1
}

pub effect fn main = println $ show (value ())
"#;
    let found = diagnostics(source);
    assert!(
        found
            .iter()
            .any(|diagnostic| diagnostic.starts_with("SES-T0101")),
        "{found:?}"
    );
}

#[test]
fn a_destructuring_let_in_a_monad_do_keeps_each_open_part() {
    // The native backend does not compile a generic let in a monad do yet,
    // so the fixture leaves this case to the checker.
    let source = r#"
fn orZero m: Maybe<Int> -> Int = match m {
  Just n -> n
  Nothing -> 0
}

fn orEmpty m: Maybe<String> -> String = match m {
  Just text -> text
  Nothing -> "empty"
}

fn inMaybe -> Maybe<String> = do {
  let (p, n) = (Nothing, 4)
  Just `${show (orZero p + n)} ${orEmpty p}`
}

pub effect fn main = println $ show (inMaybe ())
"#;
    assert_eq!(diagnostics(source), Vec::<String>::new());
}

#[test]
fn a_call_returning_a_function_keeps_its_own_open_type_argument_ambiguous() {
    // `keep none` keeps the open type of `none`; `pick 1` leaves the `A` of
    // `pick` itself open, which no use may fix later.
    let source = r#"
fn pick<A> x: Int -> y: A -> A = y

fn value -> Int = {
  let g = pick 1
  g 2
}

pub effect fn main = println $ show (value ())
"#;
    let found = diagnostics(source);
    assert!(
        found
            .iter()
            .any(|diagnostic| diagnostic.starts_with("SES-T0101")),
        "{found:?}"
    );
}
