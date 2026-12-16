//! The names of a function's type parameters do not change what a value such as
//! `Nothing` or `Left x` fits, whatever names its own type gives them.

use seseragi_driver::{compile_module, CompileInput};

const DECLARATIONS: &str = "struct Both<A> { first: A, second: A }
struct Sides<A, B> { left: Either<A, B>, right: Either<A, B> }
type Pair<A, B> = | Pair (Either<A, B>, Either<A, B>)
type Twice<A> = | Twice (A, A)
newtype Lift<F<_>, A> = F<A>
fn same<A> first: A -> second: A -> A = first
fn three<X> first: X -> second: X -> third: X -> X = first
fn split<X, Y> first: Either<X, Y> -> second: Either<X, Y> -> Either<X, Y> = first
";

/// The names that the function around the value gives its type parameters.
const NAMES: [[&str; 2]; 4] = [["A", "B"], ["B", "A"], ["C", "D"], ["E", "F"]];

/// The details of each diagnostic for `value` inside a function with the given
/// type parameters.
fn diagnostics([first, second]: [&str; 2], value: &str) -> Vec<String> {
    let source = format!(
        "{DECLARATIONS}fn use<{first}, {second}> x: {first} -> y: {second} -> Int = {{
  let value = {value}
  1
}}
"
    );
    match compile_module(CompileInput::new(
        "names.ssrg",
        "fixture/names",
        source.as_str(),
    )) {
        Ok(_) => Vec::new(),
        Err(error) => error
            .diagnostics
            .iter()
            .map(|diagnostic| format!("{diagnostic:?}"))
            .collect(),
    }
}

#[track_caller]
fn assert_accepted(values: &[&str]) {
    for value in values {
        for names in NAMES {
            let problems = diagnostics(names, value);
            assert!(problems.is_empty(), "{names:?} {value}\n{problems:#?}");
        }
    }
}

#[test]
fn struct_fields_fix_each_other_in_any_order() {
    assert_accepted(&[
        "Both { first: Nothing, second: Just Nothing }",
        "Both { second: Just Nothing, first: Nothing }",
        "Both { first: Nothing, second: Just x }",
        "Both { first: Just y, second: Nothing }",
        "Both { first: Left x, second: Right y }",
        "Both { first: [], second: [Nothing] }",
        "Sides { left: Left x, right: Right y }",
        "Sides { right: Right y, left: Left x }",
    ]);
}

#[test]
fn constructor_payloads_fix_each_other_in_any_order() {
    assert_accepted(&[
        "Pair (Left x, Right y)",
        "Pair (Right y, Left x)",
        "Twice (Nothing, Just Nothing)",
        "Twice (Just Nothing, Nothing)",
        "Twice (Left x, Right y)",
        "Twice (Right y, Left x)",
        "Twice (Lift (Just x), Lift Nothing)",
    ]);
}

#[test]
fn arguments_fix_each_other_in_any_order() {
    assert_accepted(&[
        "same Nothing (Just Nothing)",
        "same (Left x) (Right y)",
        "same (Right y) (Left x)",
        "split (Left x) (Right y)",
        "split (Right y) (Left x)",
        "three (Right y) (Left x) (Right y)",
        "three Nothing (Just Nothing) (Just (Just x))",
        "same (same (Left x) (Left x)) (Right y)",
        "same (Left x, Nothing) (Right y, Just x)",
        "same (Both { first: Nothing, second: Nothing }) (Both { first: Just x, second: Nothing })",
    ]);
}

#[test]
fn elements_fix_each_other_in_any_order() {
    assert_accepted(&[
        "[Nothing, Just Nothing]",
        "[Just Nothing, Nothing]",
        "`[Nothing, Just Nothing]",
        "[Left x, Right y]",
        "[Right y, Left x]",
    ]);
}

#[test]
fn values_of_different_types_are_still_rejected() {
    for value in [
        "Both { first: x, second: y }",
        "Both { first: Just x, second: Just y }",
        "Sides { left: Left y, right: Left x }",
        "Pair (Left x, Left y)",
        "Twice (x, y)",
        "same x y",
        "same (Left x) (Just y)",
        "same (Just x) (Just y)",
        "three Nothing (Just x) (Just y)",
        "three (Left x) (Right y) (Left y)",
        "[Just x, Just y]",
        "[Nothing, Just x, Just y]",
    ] {
        for names in NAMES {
            let problems = diagnostics(names, value);
            assert_eq!(problems.len(), 1, "{names:?} {value}\n{problems:#?}");
            assert!(
                problems[0].contains("SES-T0101"),
                "{names:?} {value}\n{problems:#?}"
            );
        }
    }
}
