//! Spec 2.10: a value type applies every type argument its constructor
//! declares. Only a position that takes a type constructor may leave some out.
use seseragi_driver::{compile_module, BuildProfile, CompileInput};

const DATA: &str = "type Tree<A> =\n  | Leaf\n  | Node A\n\
                    struct Pair<A, B> { first: A, second: B }\n\
                    newtype Tagged<A> = A\n";
const MAIN: &str = "pub effect fn main -> Unit with Console fails ConsoleError = println \"ok\"\n";

fn arity_errors(source: &str) -> Vec<String> {
    let error = compile_module(CompileInput::new(
        "arity.ssrg",
        "fixture/type-arity",
        source,
    ))
    .expect_err("a wrong number of type arguments must stop the build");
    error
        .diagnostics
        .iter()
        .filter(|d| d.code == "SES-T0601" && d.message_key == "type.arity-mismatch")
        .inspect(|d| {
            assert_ne!(d.message(), d.message_key);
            assert!(!d.helps().is_empty());
        })
        .map(|d| source[d.primary.start..d.primary.end].to_owned())
        .collect()
}

#[test]
fn value_positions_reject_a_wrong_number_of_type_arguments() {
    for (declaration, written) in [
        ("fn bare xs: Array -> Int = 0", "Array"),
        ("fn bare m: Maybe -> Int = 0", "Maybe"),
        ("fn bare i: Iterator -> Int = 0", "Iterator"),
        ("fn bare t: Tree -> Int = 0", "Tree"),
        ("fn bare t: Tagged -> Int = 0", "Tagged"),
        ("fn tooFew e: Either<Int> -> Int = 0", "Either<Int>"),
        ("fn tooFew p: Pair<Int> -> Int = 0", "Pair<Int>"),
        ("fn hole e: Either<Int, _> -> Int = 0", "Either<Int, _>"),
        (
            "fn tooMany xs: Array<Int, Int> -> Int = 0",
            "Array<Int, Int>",
        ),
        ("fn tooMany t: Tree<Int, Int> -> Int = 0", "Tree<Int, Int>"),
        ("fn result -> Maybe = Nothing", "Maybe"),
        ("fn nested xs: Array<Maybe> -> Int = 0", "Maybe"),
        ("fn inRecord r: { items: Array } -> Int = 0", "Array"),
        ("fn inTuple t: (Int, Array) -> Int = 0", "Array"),
        ("fn inFunction f: (Array -> Int) -> Int = 0", "Array"),
        ("fn generic<M<_>> m: M -> Int = 0", "M"),
        ("struct Box { items: Array }", "Array"),
        ("type Shape = | Shape Maybe", "Maybe"),
        ("alias Bare = Maybe", "Maybe"),
        ("newtype Wrap = Either", "Either"),
        (
            "fn local -> Int = {\n  let xs: Array = [1]\n  0\n}",
            "Array",
        ),
        ("let pick = \\xs: Array -> 0", "Array"),
        ("impl Pair {\n}", "Pair"),
        ("impl Tree<Int, Int> {\n}", "Tree<Int, Int>"),
    ] {
        let source = format!("{DATA}{declaration}\n{MAIN}");
        assert_eq!(arity_errors(&source), vec![written], "{source}");
    }
}

#[test]
fn constructor_positions_and_full_applications_remain_valid() {
    let source = format!(
        "{DATA}\
         alias Apply<F<_>, A> = F<A>\n\
         alias Partial<A> = Apply<Either<String, _>, A>\n\
         fn full t: Tree<Int> -> p: Pair<Int, String> -> g: Tagged<Int> -> Int = 0\n\
         fn applied value: Apply<Maybe, Int> -> Int = 0\n\
         fn partial value: Partial<Int> -> Int = 0\n\
         fn generic<M<_>> m: M<Int> -> Int = 0\n\
         fn mapped<F<_>> value: F<Int> -> F<String> where Functor<F> =\n  \
           map (\\n -> show n) value\n\
         fn computation -> Effect<{{}}, Never, Int> = pure 1\n\
         impl<A, B> Pair<A, B> {{\n  \
           fn left self: Pair<A, B> -> A = self.first\n\
         }}\n\
         instance Functor<Tree> {{\n  \
           fn map<A, B> f: (A -> B) -> value: Tree<A> -> Tree<B> = match value {{\n    \
             Leaf -> Leaf\n    \
             Node item -> Node (f item)\n  \
           }}\n\
         }}\n\
         {MAIN}"
    );
    for profile in [BuildProfile::Development, BuildProfile::Release] {
        compile_module(
            CompileInput::new("valid.ssrg", "fixture/type-arity", &source).with_profile(profile),
        )
        .unwrap_or_else(|error| panic!("{source}\n{error:#?}"));
    }
}

#[test]
fn an_alias_keeps_its_own_arity_diagnostic() {
    let source = format!("alias Two<A> = (A, A)\nfn f value: Two -> Int = 0\n{MAIN}");
    let error = compile_module(CompileInput::new(
        "alias.ssrg",
        "fixture/type-arity",
        &source,
    ))
    .unwrap_err();
    let arity = error
        .diagnostics
        .iter()
        .filter(|d| d.code == "SES-T0601")
        .map(|d| d.message_key.as_str())
        .collect::<Vec<_>>();
    assert_eq!(arity, vec!["alias.arity-mismatch"]);
}

/// The error at the type with the wrong number of arguments is the only one:
/// what is checked against that type is not reported again.
#[test]
fn a_type_with_the_wrong_number_of_arguments_is_reported_once() {
    for (declarations, code, written) in [
        (
            "impl Pair {\n  fn left self: Pair<Int, Int> -> Int = self.first\n}",
            "SES-T0601",
            "Pair",
        ),
        (
            "struct Box<A> { value: A }\n\
             impl Pair<Box, Int> {\n  fn get self: Pair<Box<Int>, Int> -> Int = 1\n}",
            "SES-T0604",
            "Box",
        ),
        (
            "struct Box { items: Array }\n\
             fn build -> Int = {\n  let box = Box { items: [1] }\n  0\n}",
            "SES-T0601",
            "Array",
        ),
        (
            "struct Box { items: Array<Maybe> }\n\
             fn build -> Int = {\n  let box = Box { items: [Just 1] }\n  0\n}",
            "SES-T0601",
            "Maybe",
        ),
        (
            "struct Box<A> { items: (A, Array) }\n\
             fn build -> Int = {\n  let box = Box { items: (1, [1]) }\n  0\n}",
            "SES-T0601",
            "Array",
        ),
        (
            "struct Box<A> { value: A }\n\
             struct Holder { value: Pair<Box, Int> }\n\
             fn build -> Int = {\n  \
               let holder = Holder {\n    \
                 value: Pair { first: Box { value: 1 }, second: 2 },\n  \
               }\n  0\n}",
            "SES-T0604",
            "Box",
        ),
        (
            "struct Box<A> { value: A }\n\
             struct Holder { value: Pair<Box, Array<Int>> }\n\
             fn build -> Holder =\n  \
               Holder { value: Pair { first: Box { value: 1 }, second: [] } }",
            "SES-T0604",
            "Box",
        ),
        (
            "fn count xs: Array -> Int = 0\n\
             fn one -> Int = count [1]\n\
             fn two -> Int = count [2]",
            "SES-T0601",
            "Array",
        ),
        (
            "fn first xs: Array<Maybe> -> Int = 0\n\
             fn use -> Int = first [Just 1]",
            "SES-T0601",
            "Maybe",
        ),
        ("fn make -> Array = [1]", "SES-T0601", "Array"),
        (
            "fn local -> Int = {\n  let xs: Array = [1]\n  0\n}",
            "SES-T0601",
            "Array",
        ),
        ("let xs: Array = [1]", "SES-T0601", "Array"),
        (
            "fn count xs: { items: Array } -> Int = 0\n\
             fn use -> Int = count { items: [1] }",
            "SES-T0601",
            "Array",
        ),
        (
            "type Shape = | Box Array\n\
             fn make -> Shape = Box [1]",
            "SES-T0601",
            "Array",
        ),
        (
            "newtype Wrap = Array\n\
             fn make -> Wrap = Wrap [1]",
            "SES-T0601",
            "Array",
        ),
        (
            "struct Box<A> { value: A }\n\
             fn get pair: Pair<Box, Int> -> Int = 0\n\
             fn use -> Int = get (Pair { first: Box { value: 1 }, second: 2 })",
            "SES-T0604",
            "Box",
        ),
        (
            "struct Box<A> { value: A }\n\
             fn local -> Int = {\n  \
               let pair: Pair<Box, Int> = Pair { first: Box { value: 1 }, second: 2 }\n  \
               0\n}",
            "SES-T0604",
            "Box",
        ),
    ] {
        let source = format!("{DATA}{declarations}\n{MAIN}");
        let error = compile_module(CompileInput::new(
            "once.ssrg",
            "fixture/type-arity",
            &source,
        ))
        .expect_err("a wrong number of type arguments must stop the build");
        let reported = error
            .diagnostics
            .iter()
            .map(|d| (d.code.as_str(), &source[d.primary.start..d.primary.end]))
            .collect::<Vec<_>>();
        assert_eq!(reported, vec![(code, written)], "{source}");
    }
}

/// Only the part with the wrong number of arguments is left unchecked.
#[test]
fn the_rest_of_the_type_is_still_checked() {
    for (declarations, code) in [
        (
            "struct Box { items: (Int, Array) }\n\
             fn build -> Int = {\n  let box = Box { items: (\"x\", [1]) }\n  0\n}",
            "SES-T0601",
        ),
        (
            "struct Box<A> { value: A }\n\
             struct Holder { value: Pair<Box, Array<Int>> }\n\
             fn build -> Holder =\n  \
               Holder { value: Pair { first: Box { value: 1 }, second: [\"x\"] } }",
            "SES-T0604",
        ),
        (
            "fn pick t: (Int, Array) -> Int = 0\n\
             fn use -> Int = pick (\"x\", [1])",
            "SES-T0601",
        ),
        (
            "fn pick r: { count: Int, items: Array } -> Int = 0\n\
             fn use -> Int = pick { count: \"x\", items: [1] }",
            "SES-T0601",
        ),
        (
            "type Shape = | Box (Int, Array)\n\
             fn make -> Shape = Box (\"x\", [1])",
            "SES-T0601",
        ),
    ] {
        let source = format!("{DATA}{declarations}\n{MAIN}");
        let error = compile_module(CompileInput::new(
            "rest.ssrg",
            "fixture/type-arity",
            &source,
        ))
        .expect_err("a field value of another type must stop the build");
        let codes = error
            .diagnostics
            .iter()
            .map(|d| d.code.as_str())
            .collect::<Vec<_>>();
        assert_eq!(codes, vec![code, "SES-T0101"], "{source}");
    }
}

#[test]
fn a_struct_field_with_every_type_argument_still_checks_its_value() {
    let source = format!(
        "{DATA}struct Box {{ items: Array<String> }}\n\
         fn build -> Int = {{\n  let box = Box {{ items: [1] }}\n  0\n}}\n{MAIN}"
    );
    let error = compile_module(CompileInput::new(
        "field.ssrg",
        "fixture/type-arity",
        &source,
    ))
    .expect_err("a field value of another type must stop the build");
    let codes = error
        .diagnostics
        .iter()
        .map(|d| d.code.as_str())
        .collect::<Vec<_>>();
    assert_eq!(codes, vec!["SES-T0101"], "{source}");
}

/// Spec 2.10: `_` cannot stand for a value type. The error is at the `_`,
/// and a value checked against it is not reported again.
#[test]
fn a_hole_in_a_value_type_is_reported_once_at_the_hole() {
    for declarations in [
        "fn local -> Int = {\n  let n: _ = 1\n  n\n}",
        "let n: _ = 1",
        "fn f x: _ -> Int = 0\nfn use -> Int = f 1",
        "fn make -> _ = 1",
        "struct Box { value: _ }\nfn make -> Box = Box { value: 1 }",
        "fn local -> Int = {\n  let r: { a: Int, b: _ } = { a: 1, b: \"x\" }\n  r.a\n}",
        "fn local -> Int = {\n  let t: (Int, _) = (1, \"x\")\n  0\n}",
        "fn first t: (Int, _) -> Int = 0\nfn use -> Int = first (1, \"x\")",
        "fn apply f: (_ -> Int) -> Int = 0",
        "alias Two = (Int, _)",
        "type Shape = | Shape _",
        "newtype Wrap = _",
        "let pick = \\x: _ -> 0",
    ] {
        let source = format!("{declarations}\n{MAIN}");
        let error = compile_module(CompileInput::new("hole.ssrg", "fixture/type-hole", &source))
            .expect_err("a `_` in a value type must stop the build");
        let errors = error
            .diagnostics
            .iter()
            .inspect(|d| {
                if d.code == "SES-T0606" {
                    assert_ne!(d.message(), d.message_key);
                    assert!(!d.helps().is_empty());
                }
            })
            .map(|d| {
                (
                    d.code.as_str(),
                    d.message_key.as_str(),
                    &source[d.primary.start..d.primary.end],
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(
            errors,
            vec![("SES-T0606", "type.hole-in-value-type", "_")],
            "{source}"
        );
    }
}

/// The value no longer runs with a field of the wrong type (#1706).
#[test]
fn a_let_annotation_with_a_hole_does_not_compile() {
    let source = "pub effect fn main -> Unit with Console fails ConsoleError = {\n  \
                  let r: { a: Int, b: _ } = { a: \"x\", b: 1 }\n  \
                  println $ show r.a\n}\n";
    let error = compile_module(CompileInput::new("hole.ssrg", "fixture/type-hole", source))
        .expect_err("the annotation hole must stop the build");
    assert!(
        error
            .diagnostics
            .iter()
            .any(|d| d.code == "SES-T0606" && &source[d.primary.start..d.primary.end] == "_"),
        "{error:#?}"
    );
}

/// The rest of a type around the hole is still checked.
#[test]
fn the_type_around_a_hole_is_still_checked() {
    let source =
        format!("fn first t: (Int, _) -> Int = 0\nfn use -> Int = first (\"x\", 1)\n{MAIN}");
    let error =
        compile_module(CompileInput::new("hole.ssrg", "fixture/type-hole", &source)).unwrap_err();
    let codes = error
        .diagnostics
        .iter()
        .map(|d| d.code.as_str())
        .collect::<Vec<_>>();
    assert_eq!(codes, vec!["SES-T0606", "SES-T0101"], "{error:#?}");
}

/// A type parameter declaration, a partly applied type constructor and a
/// local effect function without a return type keep compiling.
#[test]
fn holes_outside_value_types_remain_valid() {
    let source = format!(
        "{DATA}\
         alias Apply<F<_>, A> = F<A>\n\
         alias Partial<A> = Apply<Either<String, _>, A>\n\
         fn partial value: Partial<Int> -> Int = 0\n\
         fn generic<M<_>> m: M<Int> -> Int = 0\n\
         trait Measure<F<_>> {{\n  fn measure<A> value: F<A> -> Int\n}}\n\
         instance Measure<Either<String, _>> {{\n  \
           fn measure<A> value: Either<String, A> -> Int = 0\n\
         }}\n\
         fn local -> Int = {{\n  \
           effect fn greet -> Unit with Console fails ConsoleError = println \"hi\"\n  \
           0\n\
         }}\n\
         {MAIN}"
    );
    compile_module(CompileInput::new(
        "valid.ssrg",
        "fixture/type-hole",
        &source,
    ))
    .unwrap_or_else(|error| panic!("{source}\n{error:#?}"));

    // `Box<_> { ... }` still fails only because nothing fixes `_`.
    let source = format!("struct Box<A> {{ value: A }}\nlet box = Box<_> {{ value: 1 }}\n{MAIN}");
    let error = compile_module(CompileInput::new(
        "struct.ssrg",
        "fixture/type-hole",
        &source,
    ))
    .unwrap_err();
    assert!(
        error.diagnostics.iter().all(|d| d.code != "SES-T0606"),
        "{error:#?}"
    );
}
