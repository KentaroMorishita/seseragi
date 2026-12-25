//! An annotation or a name that is already reported leaves the values that
//! depend on it without a known type. Using such a value must not add an error
//! about a type the source never wrote, such as `no Show<A> instance`. Every
//! other error in the module stays.
use seseragi_driver::{compile_module, BuildProfile, CompileInput};

const SHOW_A: &str = "pub effect fn main = do { println $ show a }\n";
const MAIN: &str = "pub effect fn main = do { println \"x\" }\n";

/// The code of each error and the source it points at.
fn errors(declarations: &str, main: &str) -> Vec<(String, String)> {
    let source = format!("{declarations}\n\n{main}");
    let error = compile_module(CompileInput::new(
        "derived.ssrg",
        "fixture/derived-errors",
        &source,
    ))
    .expect_err("the module has an error");
    error
        .diagnostics
        .iter()
        .map(|d| {
            (
                d.code.clone(),
                source[d.primary.start..d.primary.end].to_owned(),
            )
        })
        .collect()
}

fn assert_errors(declarations: &str, main: &str, expected: &[(&str, &str)]) {
    let expected = expected
        .iter()
        .map(|(code, at)| ((*code).to_owned(), (*at).to_owned()))
        .collect::<Vec<_>>();
    assert_eq!(
        errors(declarations, main),
        expected,
        "{declarations}\n{main}"
    );
}

#[test]
fn a_use_of_a_top_level_value_does_not_repeat_its_error() {
    for (declarations, cause) in [
        (
            "fn f x: Int -> Maybe = Just x\nlet a = f 1",
            ("SES-T0601", "Maybe"),
        ),
        ("let a = nope", ("SES-N0001", "nope")),
        ("let b: Nope = 1\nlet a = b", ("SES-N0001", "Nope")),
        (
            "import * as arrays from \"std/array\"\nlet b: arrays.Nope = 1\nlet a = b",
            ("SES-N0104", "arrays.Nope"),
        ),
        (
            "fn f x: Int -> Nope = x\nlet a = f 1",
            ("SES-N0001", "Nope"),
        ),
        ("let a = map (\\x: Nope -> x) [1]", ("SES-N0001", "Nope")),
        ("let b: Maybe = Just 1\nlet a = b", ("SES-T0601", "Maybe")),
        (
            "let a = map (\\x: Maybe -> x) [Just 1]",
            ("SES-T0601", "Maybe"),
        ),
        ("let b: _ = 1\nlet a = b + 1", ("SES-T0606", "_")),
        (
            "let b: _ = 1\nlet a = if b == 1 then 1 else 2",
            ("SES-T0606", "_"),
        ),
        ("let b: _ = 1\nlet a = [b, b]", ("SES-T0606", "_")),
        ("fn f x: Int -> _ = x\nlet a = f 1 == 1", ("SES-T0606", "_")),
        (
            "struct P { v: _ }\nlet a = (P { v: 1 }).v",
            ("SES-T0606", "_"),
        ),
        (
            "let b: (Int, _) = (1, 2)\nlet (a, _) = b",
            ("SES-T0606", "_"),
        ),
        ("let f = \\x: _ -> x + 1\nlet a = f 1", ("SES-T0606", "_")),
        ("let f = \\x -> nope\nlet a = f 1", ("SES-N0001", "nope")),
        (
            "let r = { v: nope, w: 1 }\nlet a = r.v",
            ("SES-N0001", "nope"),
        ),
        (
            "struct P { v: Int }\nimpl P {\n  fn m self: P -> _ = self.v\n}\n\
             let p = P { v: 1 }\nlet a = p.m",
            ("SES-T0606", "_"),
        ),
        ("let a = 1 + \"x\"", ("SES-T0201", "+")),
    ] {
        assert_errors(declarations, SHOW_A, &[cause]);
    }
}

#[test]
fn a_standard_function_around_the_error_does_not_repeat_it() {
    assert_errors(
        "import * as effects from \"std/effect\"\n\
         type Score = | Score Int\n\
         let e: Effect<{}, String, Score> = \
         map (\\_: _ -> Score 0) (effects.fail \"expected\")",
        MAIN,
        &[("SES-T0606", "_")],
    );
    assert_errors(
        "import * as arrays from \"std/array\"\n\
         let a = [1, 2, 3] |> map (\\x: _ -> x + 1) |> arrays.filter (\\x -> x > 2)",
        SHOW_A,
        &[("SES-T0606", "_")],
    );
}

#[test]
fn a_use_of_a_local_value_does_not_repeat_its_error() {
    assert_errors(
        "let b: _ = 1",
        "pub effect fn main = do {\n  let c = b + 1\n  let d = c + 2\n  println $ show d\n}\n",
        &[("SES-T0606", "_")],
    );
    assert_errors(
        "fn f x: Int -> String = {\n  fn g y: Int -> _ = y\n  show (g x)\n}",
        MAIN,
        &[("SES-T0606", "_")],
    );
    // The parameter `A` of `f` is not the `A` that `show` leaves open.
    assert_errors(
        "fn f<A> x: A -> String = {\n  let b = nope\n  show b\n}",
        MAIN,
        &[("SES-N0001", "nope")],
    );
}

#[test]
fn an_effect_function_does_not_repeat_the_error_of_a_value() {
    const UNDEFINED: (&str, &str) = ("SES-N0001", "nope");
    const HOLE: (&str, &str) = ("SES-T0606", "_");
    for (declarations, main, cause) in [
        (
            "effect fn load n: Int = nope n",
            "pub effect fn main = do {\n  x <- load 1\n  println \"done\"\n}\n",
            UNDEFINED,
        ),
        // The undefined name is itself where the Effect is expected.
        (
            "",
            "pub effect fn main = do {\n  x <- nope\n  println $ show 1\n}\n",
            UNDEFINED,
        ),
        (
            "",
            "pub effect fn main = do {\n  nope\n  println \"x\"\n}\n",
            UNDEFINED,
        ),
        (
            "",
            "pub effect fn main = do {\n  println \"x\"\n  nope\n}\n",
            UNDEFINED,
        ),
        ("", "pub effect fn main = nope\n", UNDEFINED),
        (
            "",
            "pub effect fn main = do {\n  let t = nope\n  x <- t\n  println \"x\"\n}\n",
            UNDEFINED,
        ),
        ("effect fn f n: Int -> Int = nope", MAIN, UNDEFINED),
        (
            "effect fn load n: Int -> Int = do {\n  pure (nope + n)\n}",
            "pub effect fn main = do {\n  x <- load 1\n  println $ show x\n}\n",
            UNDEFINED,
        ),
        (
            "effect fn f n: Int -> Int = do {\n  let y = nope\n  pure y\n}",
            MAIN,
            UNDEFINED,
        ),
        (
            "effect fn f n: Int -> Int\nfails String = fail nope",
            MAIN,
            UNDEFINED,
        ),
        ("effect fn f n: Int -> _ = pure n", MAIN, HOLE),
        (
            "effect fn f n: Int -> Int\nfails _ = fail \"x\"",
            MAIN,
            HOLE,
        ),
        (
            "effect fn f n: Int -> Unit\nwith console: _\nfails ConsoleError = println \"x\"",
            MAIN,
            HOLE,
        ),
    ] {
        assert_errors(declarations, main, &[cause]);
    }
}

#[test]
fn an_instance_does_not_repeat_the_error_of_a_signature() {
    for (contract, implementation, cause) in [
        ("_", "String = \"box\"", ("SES-T0606", "_")),
        ("String", "_ = \"box\"", ("SES-T0606", "_")),
        ("Maybe", "Maybe<Int> = Just 1", ("SES-T0601", "Maybe")),
    ] {
        assert_errors(
            &format!(
                "struct Box {{ value: Int }}\n\
                 trait Describe<A> {{\n  fn describe self: A -> {contract}\n}}\n\
                 instance Describe<Box> {{\n  fn describe self: Box -> {implementation}\n}}"
            ),
            MAIN,
            &[cause],
        );
    }
}

#[test]
fn an_impl_operator_reports_its_signature_once() {
    for (operator, cause) in [
        (
            "operator + self -> other: Box -> _ = self",
            ("SES-T0606", "_"),
        ),
        (
            "operator + self -> other: _ -> Box = self",
            ("SES-T0606", "_"),
        ),
        (
            "operator + self -> other: Box -> Maybe = Just 1",
            ("SES-T0601", "Maybe"),
        ),
        (
            "operator == self -> other: Box -> _ = True",
            ("SES-T0606", "_"),
        ),
        (
            "operator == self -> other: _ -> Bool = True",
            ("SES-T0606", "_"),
        ),
    ] {
        assert_errors(
            &format!("struct Box {{ value: Int }}\nimpl Box {{\n  {operator}\n}}"),
            MAIN,
            &[cause],
        );
    }
    // Neither does a use of the result.
    assert_errors(
        "struct Box { value: Int }\n\
         impl Box {\n  operator + self -> other: Box -> _ = Box { value: self.value + other.value }\n}\n\
         let c = Box { value: 1 } + Box { value: 2 }",
        "pub effect fn main = do { println $ show c.value }\n",
        &[("SES-T0606", "_")],
    );
}

/// An `operator` or an `instance` whose signature fails never takes effect,
/// so the operator it declares is not reported again where it is used.
#[test]
fn a_use_of_a_failed_operator_does_not_repeat_its_error() {
    const ADD: &str = "let a = Box { v: 1 } + Box { v: 2 }";
    for (declaration, use_site, cause) in [
        (
            "impl Box {\n  operator + self -> other: Box -> Nope = self\n}",
            ADD,
            ("SES-N0001", "Nope"),
        ),
        (
            "impl Box {\n  operator + self -> other: Nope -> Box = self\n}",
            ADD,
            ("SES-N0001", "Nope"),
        ),
        (
            "instance Add<Box, Box, Nope> {\n  fn add self: Box -> other: Box -> Box = self\n}",
            ADD,
            ("SES-N0001", "Nope"),
        ),
        (
            "impl Box {\n  operator == self -> other: Nope -> Bool = True\n}",
            "let a = Box { v: 1 } == Box { v: 2 }",
            ("SES-T0505", "Nope"),
        ),
    ] {
        assert_errors(
            &format!("struct Box {{ v: Int }}\n{declaration}\n{use_site}"),
            MAIN,
            &[cause],
        );
    }
    // Nor is a later use of the result, which has no type.
    for declaration in [
        "instance Add<Box, Box, Nope> {\n  fn add self: Box -> other: Box -> Box = self\n}",
        "impl Box {\n  operator + self -> other: Box -> Nope = self\n}",
    ] {
        for main in [
            SHOW_A,
            "pub effect fn main = do { println $ show [a] }\n",
            "pub effect fn main = do { println $ show (a == a) }\n",
        ] {
            assert_errors(
                &format!(
                    "struct Box {{ v: Int }}\n{declaration}\n\
                     let a = Box {{ v: 1 }} + Box {{ v: 2 }}"
                ),
                main,
                &[("SES-N0001", "Nope")],
            );
        }
    }
}

/// A `_` in an instance head is a value type left out, as anywhere else a
/// value type belongs. It is the only error: the head and the methods that
/// repeat its types are not reported again.
#[test]
fn a_hole_in_an_instance_head_is_reported_once() {
    for declarations in [
        "struct Box { v: Int }\n\
         instance Add<Box, Box, _> {\n  fn add self: Box -> other: Box -> Box = self\n}",
        "struct Box { v: Int }\n\
         instance Add<Box, _, Box> {\n  fn add self: Box -> other: Box -> Box = self\n}",
        "instance Show<_> {\n  fn show self: Int -> String = \"x\"\n}",
    ] {
        assert_errors(declarations, MAIN, &[("SES-T0606", "_")]);
    }
}

/// The `_` leaves the result of the operator and of the method open, so a use
/// of that result follows from it.
#[test]
fn a_use_of_an_instance_with_a_hole_is_not_reported() {
    const ADD: &str = "struct Box { v: Int }\n\
         instance Add<Box, Box, _> {\n  fn add self: Box -> other: Box -> Box = self\n}";
    const CONVERT: &str = "trait Convert<A, B> {\n  fn convert a: A -> B\n}\n\
         instance Convert<Int, _> {\n  fn convert a: Int -> String = \"x\"\n}";
    for declarations in [
        format!("{ADD}\nlet a = Box {{ v: 1 }} + Box {{ v: 2 }}"),
        format!("{ADD}\nlet a = add (Box {{ v: 1 }}) (Box {{ v: 2 }})"),
        format!("{ADD}\nlet b = Box {{ v: 1 }} + Box {{ v: 2 }}\nlet a = [b]"),
        format!("{CONVERT}\nlet a = convert 1"),
    ] {
        assert_errors(&declarations, SHOW_A, &[("SES-T0606", "_")]);
    }
}

/// Each module also has an error that the second one does not come from.
#[test]
fn an_error_with_its_own_cause_stays() {
    for (declarations, main, cause, other) in [
        // The type is known and has no instance.
        (
            "struct Q { v: Int }\nlet a: Q = nope",
            SHOW_A,
            ("SES-N0001", "nope"),
            ("SES-T0201", "show"),
        ),
        (
            "struct Q { v: Int }\nlet b = nope\nlet a = Q { v: 1 }",
            SHOW_A,
            ("SES-N0001", "nope"),
            ("SES-T0201", "show"),
        ),
        (
            "struct P { v: Int }\nstruct Q { w: Int }\nimpl P {\n  \
             fn bad self: P -> _ = self.v\n  fn good self: P -> Q = Q { w: 1 }\n}\n\
             let p = P { v: 1 }\nlet a = p.good",
            SHOW_A,
            ("SES-T0606", "_"),
            ("SES-T0201", "show"),
        ),
        (
            "let b = nope\nfn f<A> x: A -> String = show x",
            MAIN,
            ("SES-N0001", "nope"),
            ("SES-T0201", "show"),
        ),
        // The operands are known beside a value that is not.
        (
            "let b: _ = 1\nlet a = (b, 1 + \"x\")",
            MAIN,
            ("SES-T0606", "_"),
            ("SES-T0201", "+"),
        ),
        (
            "fn add<A, B, C> x: A -> y: B -> C where Add<A, B, C> = x + y\n\
             let b: _ = 1\nlet a = add b (add 1 \"x\")",
            MAIN,
            ("SES-T0606", "_"),
            ("SES-T0201", "add"),
        ),
        (
            "let b: _ = 1\nfn f x: Int -> Int = x\nlet a = (b, f \"x\")",
            MAIN,
            ("SES-T0606", "_"),
            ("SES-T0101", "\"x\""),
        ),
        // The value is known and is not an Effect.
        (
            "let b = nope",
            "pub effect fn main = do {\n  x <- 1\n  println \"x\"\n}\n",
            ("SES-N0001", "nope"),
            ("SES-T0101", "1"),
        ),
        (
            "let b = nope\neffect fn f n: Int -> Int = pure \"x\"",
            MAIN,
            ("SES-N0001", "nope"),
            ("SES-E0001", "Int"),
        ),
        // The operand differs beside the result that is not known.
        (
            "struct Box { value: Int }\n\
             trait Join<A> {\n  fn join self: A -> x: Int -> _\n}\n\
             instance Join<Box> {\n  fn join self: Box -> x: String -> String = x\n}",
            MAIN,
            ("SES-T0606", "_"),
            ("SES-T0101", "fn join self: Box -> x: String -> String = x"),
        ),
        (
            "struct Box { value: Int }\nstruct Q { v: Int }\n\
             impl Box {\n  operator + self -> other: Box -> _ = self\n}\nlet a = Q { v: 1 }",
            SHOW_A,
            ("SES-T0606", "_"),
            ("SES-T0201", "show"),
        ),
        // The operands have no instance, and the failed operator is for
        // another type.
        (
            "struct Box { v: Int }\nstruct Q { v: Int }\n\
             impl Box {\n  operator + self -> other: Box -> Nope = self\n}\n\
             let a = Q { v: 1 } + Q { v: 2 }",
            MAIN,
            ("SES-N0001", "Nope"),
            ("SES-T0201", "+"),
        ),
        (
            "struct Box { v: Int }\n\
             impl Box {\n  operator + self -> other: Box -> Nope = self\n}\n\
             let a = Box { v: 1 } + 1",
            MAIN,
            ("SES-N0001", "Nope"),
            ("SES-T0201", "+"),
        ),
        // Only the body of the operator fails, so the operator still exists
        // and the other operand type has none.
        (
            "struct Box { v: Int }\n\
             impl Box {\n  operator + self -> other: Box -> Box = nope\n}\n\
             let a = Box { v: 1 } + 1",
            MAIN,
            ("SES-N0001", "nope"),
            ("SES-T0201", "+"),
        ),
        // The type is open, but not because of the other error.
        (
            "import * as effects from \"std/effect\"\nlet b = nope\n\
             let e = effects.fail \"x\"",
            MAIN,
            ("SES-N0001", "nope"),
            ("SES-T0101", "effects.fail \"x\""),
        ),
        (
            "fn f x: Int -> String = {\n  let b = nope\n  show []\n}",
            MAIN,
            ("SES-N0001", "nope"),
            ("SES-T0101", "[]"),
        ),
    ] {
        assert_errors(declarations, main, &[cause, other]);
    }
}

const PAIR: &str = "fn pair<A, B> a: A -> b: B -> (A, B) = (a, b)\n\
                    fn none<A> u: Unit -> Maybe<A> = Nothing\n\
                    fn f n: Int -> Int = n\n\
                    type Badge = | Active";

fn body(statements: &[&str]) -> String {
    format!(
        "pub effect fn main = do {{\n  {}\n}}\n",
        statements.join("\n  ")
    )
}

/// The generic call leaves the type of the value open (spec 2.12), so the
/// uses of the value fail only because of it.
#[test]
fn a_use_of_an_ambiguous_call_does_not_repeat_its_error() {
    const CAUSE: (&str, &str) = ("SES-T0101", "pair 1");
    const MAP: &str = "map (\\n: Int -> n + 1)";
    for (statements, cause) in [
        (vec!["let p = pair 1", "println (show (p \"a\"))"], CAUSE),
        (
            vec!["let p = pair 1", "let q = p", "println (show (q \"a\"))"],
            CAUSE,
        ),
        (
            vec![
                "let p = pair 1",
                "let (a, b) = p \"x\"",
                "println (show a)",
                "println `${b}`",
            ],
            CAUSE,
        ),
        (
            vec!["let p = pair 1", "let q = map p", "println (show (q [1]))"],
            CAUSE,
        ),
        (
            vec![
                "let p = pair 1",
                "let t = map (\\r -> r.v) [p \"a\"]",
                "println \"x\"",
            ],
            CAUSE,
        ),
        (
            vec!["let m = none ()", "println (show m)"],
            ("SES-T0101", "none ()"),
        ),
        (
            vec!["let m = none ()", "b <- m", "println \"x\""],
            ("SES-T0101", "none ()"),
        ),
        (
            vec![
                "let k = map (\\n: Int -> n + 1)",
                "b <- k (succeed 5)",
                "println (show b)",
            ],
            ("SES-T0101", MAP),
        ),
    ] {
        assert_errors(PAIR, &body(&statements), &[cause]);
    }
    // The value may also stand at the top level or in another do block.
    assert_errors(
        &format!("{PAIR}\nlet p = pair 1"),
        &body(&["println (show (p \"a\"))", "println (show (p \"b\"))"]),
        &[CAUSE],
    );
    assert_errors(
        &format!(
            "{PAIR}\nfn g -> Maybe<Int> = do {{\n  let k = {MAP}\n  b <- k (Just 5)\n  pure b\n}}"
        ),
        MAIN,
        &[("SES-T0101", MAP)],
    );
}

/// `run` gives back the base type that its argument leaves open. The patterns of
/// a `match` on it have no type to disagree with.
#[test]
fn a_match_on_an_unresolved_transformer_reports_only_the_call() {
    const EITHER: &str = "import * as eitherT from \"std/transformer/either\"\n";
    const WRITER: &str = "import * as writerT from \"std/transformer/writer\"\n";
    for (import, function, cause) in [
        (
            EITHER,
            "fn f u: Unit -> Int = match eitherT.run (eitherT.lift [1, 2]) {\n  [Right a, Right b] -> a + b\n  _ -> 0\n}",
            "eitherT.lift [1, 2]",
        ),
        (
            WRITER,
            "fn f u: Unit -> Int = match writerT.run (writerT.lift (Just 1)) {\n  Just (n, w) -> n\n  Nothing -> 0\n}",
            "writerT.lift (Just 1)",
        ),
        (
            EITHER,
            "fn f u: Unit -> Int = {\n  let m = eitherT.lift [1, 2]\n  match eitherT.run m {\n    [Right a, Right b] -> a + b\n    _ -> 0\n  }\n}",
            "eitherT.lift [1, 2]",
        ),
        (
            EITHER,
            "let m = eitherT.lift [1, 2]\n\nfn f u: Unit -> Int = match eitherT.run m {\n  [Right a, Right b] -> a + b\n  _ -> 0\n}",
            "eitherT.lift [1, 2]",
        ),
    ] {
        assert_errors(
            &format!("{import}\n{function}"),
            MAIN,
            &[("SES-T0101", cause)],
        );
    }
}

/// The type that an annotation fixes still checks the patterns.
#[test]
fn a_match_on_a_resolved_transformer_checks_its_patterns() {
    assert_errors(
        "import * as eitherT from \"std/transformer/either\"\n\nfn f u: Unit -> Int = {\n  let r: Maybe<Either<String, Int>> = eitherT.run (eitherT.lift (Just 1))\n  match r {\n    [a] -> 1\n    _ -> 0\n  }\n}",
        MAIN,
        &[("SES-T0101", "[a]")],
    );
}

/// An `effect fn` without a contract takes its type from its body, so a
/// failed body leaves the Effect that its callers get open.
#[test]
fn a_use_of_a_failed_effect_function_does_not_repeat_its_error() {
    const CAUSE: (&str, &str) = ("SES-T0101", "queue.unbounded ()");
    // `Queue<A>` and `Fiber<E, A>` have type parameters, but they are not the
    // `E` and `A` that the failed body leaves open.
    let declarations = "import * as effects from \"std/effect\"\n\
                        import * as queue from \"std/queue\"\n\
                        effect fn take = do {\n  q <- queue.unbounded ()\n  queue.take q\n}\n\
                        effect fn make = do {\n  q <- queue.unbounded ()\n  succeed q\n}";
    for (declaration, statements) in [
        (
            "",
            vec!["r <- effects.attempt (take ())", "println (show r)"],
        ),
        ("", vec!["r <- effects.attempt (take ())", "println `${r}`"]),
        (
            "effect fn next = do {\n  n <- take ()\n  succeed (n + 1)\n}",
            vec!["r <- effects.attempt (next ())", "println (show r)"],
        ),
        (
            "effect fn next = make () |> mapError show",
            vec!["println \"x\""],
        ),
        (
            "effect fn next = mapError show (make ())",
            vec!["println \"x\""],
        ),
    ] {
        assert_errors(
            &format!("{declarations}\n{declaration}"),
            &body(&statements),
            &[CAUSE, CAUSE],
        );
    }
    // The `E` of the function is a type of its own, which has no `Show`.
    assert_errors(
        &format!(
            "{declarations}\neffect fn tell<E> action: Effect<{{}}, E, Int> -> Unit\n\
             with Console\nfails ConsoleError = do {{\n  \
             r <- effects.attempt action\n  println (show r)\n}}"
        ),
        MAIN,
        &[CAUSE, CAUSE, ("SES-T0201", "show")],
    );
}

/// `map` has no place in the source, so it does not count as declared by a
/// function at the very start of the file.
#[test]
fn a_standard_method_does_not_belong_to_the_first_function() {
    let source = "pub effect fn main = do {\n  let k = map (\\n: Int -> n + 1)\n  \
                  b <- k (succeed 5)\n  println (show b)\n}\n";
    let error = compile_module(CompileInput::new(
        "derived.ssrg",
        "fixture/derived-errors",
        source,
    ))
    .expect_err("the module has an error");
    let errors = error
        .diagnostics
        .iter()
        .map(|d| &source[d.primary.start..d.primary.end])
        .collect::<Vec<_>>();
    assert_eq!(errors, ["map (\\n: Int -> n + 1)"]);
}

#[test]
fn an_error_beside_an_ambiguous_call_stays() {
    const CAUSE: (&str, &str) = ("SES-T0101", "pair 1");
    let use_it = "println (show (p \"a\"))";
    for (statement, other) in [
        ("let z = f \"x\"", ("SES-T0101", "\"x\"")),
        ("println (show Active)", ("SES-T0201", "show")),
        ("b <- 5", ("SES-T0101", "5")),
        ("let q = pair 2", ("SES-T0101", "pair 2")),
        ("let s = \"a\" + 1", ("SES-T0201", "+")),
        // In the same statement as the value whose type is open.
        ("let t = (p \"a\", none ())", ("SES-T0101", "none ()")),
        ("let t = (p \"a\", \\r -> r.v)", ("SES-T0101", "r")),
        ("let t = (p \"a\", show)", ("SES-T0101", "show")),
    ] {
        assert_errors(
            PAIR,
            &body(&["let p = pair 1", statement, use_it]),
            &[CAUSE, other],
        );
    }
    // Two functions whose calls use each other both keep their error.
    assert_errors(
        &format!(
            "{PAIR}\neffect fn one = do {{\n  let p = pair two\n  println \"x\"\n}}\n\
             effect fn two = do {{\n  let q = pair one\n  println \"x\"\n}}"
        ),
        MAIN,
        &[("SES-T0101", "pair two"), ("SES-T0101", "pair one")],
    );
}

/// The name that `<-` binds has the type of the value that is not an Effect.
#[test]
fn a_use_of_a_failed_bind_does_not_repeat_its_error() {
    let declarations = format!(
        "{PAIR}\neffect fn load n: Int -> String = succeed `${{n}}`\n\
         fn parse s: String -> Either<String, Int> = Right 1"
    );
    for (statements, value) in [
        (vec!["b <- load", "println b"], "load"),
        (vec!["b <- Just 5", "println (show (f b))"], "Just 5"),
        (vec!["b <- Just 5", "println (show (b + 1))"], "Just 5"),
        (
            vec!["b <- parse \"5\"", "let c = b", "println (show (f c))"],
            "parse \"5\"",
        ),
        (
            vec!["(a, b) <- (Just 1, 2)", "println (show (f a))"],
            "(Just 1, 2)",
        ),
        (
            vec!["b <- load", "let r = do {\n    println b\n  }", "r"],
            "load",
        ),
    ] {
        assert_errors(&declarations, &body(&statements), &[("SES-T0101", value)]);
    }
    // The other lines keep their own errors, on either side of the `<-`.
    assert_errors(
        &declarations,
        &body(&[
            "let y = f \"y\"",
            "b <- load",
            "println b",
            "let z = f \"z\"",
        ]),
        &[
            ("SES-T0101", "\"y\""),
            ("SES-T0101", "load"),
            ("SES-T0101", "\"z\""),
        ],
    );
    assert_errors(
        &declarations,
        &body(&["b <- load", "println (nope b)"]),
        &[("SES-T0101", "load"), ("SES-N0001", "nope")],
    );
}

#[test]
fn a_generic_value_that_its_uses_fix_still_compiles() {
    for statements in [
        vec![
            "let ap = map",
            "println (show (ap (\\n: Int -> n + 1) (Just 1)))",
        ],
        vec![
            "let k = \\x -> map (\\n: Int -> n + 1) x",
            "println (show (k (Just 1)))",
        ],
        vec![
            "let p: String -> (Int, String) = pair 1",
            "println (show (p \"a\"))",
        ],
    ] {
        let source = format!("{PAIR}\n\n{}", body(&statements));
        compile_module(CompileInput::new(
            "derived.ssrg",
            "fixture/derived-errors",
            &source,
        ))
        .unwrap_or_else(|error| panic!("{source}\n{:#?}", error.diagnostics));
    }
}

#[test]
fn an_open_type_without_another_error_is_still_reported() {
    assert_errors(
        "import * as effects from \"std/effect\"\nlet e = effects.fail \"x\"",
        MAIN,
        &[("SES-T0101", "effects.fail \"x\"")],
    );
}

#[test]
fn an_effect_function_error_without_another_error_is_still_reported() {
    assert_errors(
        "",
        "pub effect fn main = do {\n  x <- 1\n  println \"x\"\n}\n",
        &[("SES-T0101", "1")],
    );
    assert_errors(
        "effect fn f n: Int -> Int = pure \"x\"",
        MAIN,
        &[("SES-E0001", "Int")],
    );
}

#[test]
fn the_module_compiles_once_the_cause_is_fixed() {
    let source = format!("fn f x: Int -> Maybe<Int> = Just x\nlet a = f 1\n\n{SHOW_A}");
    for profile in [BuildProfile::Development, BuildProfile::Release] {
        let input = CompileInput::new("derived.ssrg", "fixture/derived-errors", &source)
            .with_profile(profile);
        assert!(compile_module(input).is_ok());
    }
}

#[test]
fn a_type_written_as_an_annotation_is_not_also_an_unresolved_name() {
    for (declarations, cause) in [
        ("let a = (Nothing: Maybe<Int>)", "Maybe<Int>"),
        ("let a = (1: Int)", "Int"),
        ("struct Box { v: Int }\nlet a = (1: Box)", "Box"),
        ("fn f x: Int -> Int = (x: Int)\nlet a = 1", "Int"),
    ] {
        assert_errors(declarations, MAIN, &[("SES-T0101", cause)]);
    }
    // A name that is no type stays unresolved.
    assert_errors("let a = (1: nope)", MAIN, &[("SES-N0001", "nope")]);
    assert_errors("let a = (1: Nope)", MAIN, &[("SES-N0001", "Nope")]);
}

/// A failure type that nothing declares may be any other failure, so a `do`
/// that also fails with another error type does not conflict with it.
#[test]
fn an_undefined_failure_type_does_not_conflict_in_a_do() {
    const DO: &str = "pub effect fn main = do {\n  x <- f 1\n  println (show x)\n}\n";
    for declarations in [
        "effect fn f n: Int -> Int fails Nope = pure n",
        "fn f n: Int -> Effect<{}, Nope, Int> = pure n",
    ] {
        assert_errors(declarations, DO, &[("SES-N0001", "Nope")]);
    }
    assert_errors(
        "let e: Effect<{}, Nope, Int> = pure 1",
        "pub effect fn main = do {\n  x <- e\n  println (show x)\n}\n",
        &[("SES-N0001", "Nope")],
    );
    assert_errors(
        "alias E = Nope\neffect fn f n: Int -> Int fails E = pure n",
        DO,
        &[("SES-N0001", "Nope")],
    );
    // Two failure types that are declared still conflict.
    assert_errors(
        "type E1 = | E1\ntype E2 = | E2\n\
         effect fn f n: Int -> Int fails E1 = pure n\n\
         effect fn g n: Int -> Int fails E2 = pure n\n\
         effect fn h n: Int -> Int fails Nope = pure n",
        "pub effect fn main = do {\n  x <- f 1\n  y <- g x\n  z <- h y\n  println (show z)\n}\n",
        &[("SES-N0001", "Nope"), ("SES-E0001", "g x")],
    );
}

/// A `where` constraint on a trait that nothing declares is reported where
/// it is written, not again at each call.
#[test]
fn a_call_does_not_repeat_an_undefined_constraint_trait() {
    for (declarations, main, cause) in [
        (
            "fn f<A> x: A -> String where Nope<A> = \"x\"\nlet a = f 1",
            "pub effect fn main = println a\n",
            ("SES-N0001", "Nope"),
        ),
        (
            "struct Box { v: Int }\n\
             impl Box {\n  fn get<A> self: Box -> x: A -> String where Nope<A> = \"x\"\n}\n\
             let a = (Box { v: 1 }).get 2",
            "pub effect fn main = println a\n",
            ("SES-N0001", "Nope"),
        ),
        (
            "effect fn f<A> x: A -> String where Nope<A> = pure \"x\"",
            "pub effect fn main = do {\n  a <- f 1\n  println a\n}\n",
            ("SES-N0001", "Nope"),
        ),
        (
            "import * as arrays from \"std/array\"\n\
             fn f<A> x: A -> String where arrays.Nope<A> = \"x\"\nlet a = f 1",
            "pub effect fn main = println a\n",
            ("SES-N0104", "arrays.Nope"),
        ),
    ] {
        assert_errors(declarations, main, &[cause]);
    }
    assert_errors(
        "struct Box { v: Int }\n\
         trait Make<T> {\n  fn m<A> x: A -> T where Nope<A>\n}\n\
         instance Make<Box> {\n  fn m<A> x: A -> Box where Nope<A> = Box { v: 1 }\n}\n\
         let a: Box = m 1",
        "pub effect fn main = println (show a.v)\n",
        &[("SES-N0001", "Nope"), ("SES-N0001", "Nope")],
    );
}

/// A constraint on a declared trait that the argument does not meet is still
/// reported, even next to one whose trait nothing declares.
#[test]
fn a_missing_instance_of_a_declared_trait_stays() {
    for constraints in ["Show<A>", "Nope<A>, Show<A>", "Show<A>, Nope<A>"] {
        let expected: &[(&str, &str)] = if constraints == "Show<A>" {
            &[("SES-T0201", "f")]
        } else {
            &[("SES-N0001", "Nope"), ("SES-T0201", "f")]
        };
        assert_errors(
            &format!(
                "struct P {{ v: Int }}\n\
                 fn f<A> x: A -> String where {constraints} = \"x\"\n\
                 let a = f (P {{ v: 1 }})"
            ),
            "pub effect fn main = println a\n",
            expected,
        );
    }
}

/// A `let` annotation that names a standard type the module did not import is
/// an unresolved name. The value then has no type to disagree with, so the
/// mismatch is not reported. A name that resolves still reports its mismatch.
#[test]
fn a_let_annotation_naming_an_unimported_type_reports_only_the_name() {
    const MAPS: &str = "import * as maps from \"std/map\"\n";
    assert_errors(
        &format!(
            "{MAPS}fn size x: Int -> Int = {{\n  let b: Map<Int, Int> = maps.singleton 1 x\n  maps.size b\n}}"
        ),
        MAIN,
        &[("SES-N0001", "Map<Int, Int>")],
    );
    assert_errors(
        &format!("{MAPS}let b: Map<Int, Int> = maps.singleton 1 2"),
        MAIN,
        &[("SES-N0001", "Map<Int, Int>")],
    );
    assert_errors(
        "fn f x: Int -> Int = {\n  let b: Int = \"x\"\n  x\n}",
        MAIN,
        &[("SES-T0101", "b")],
    );
}

/// An undefined trait named through a namespace is reported at the whole
/// name, without its type arguments, wherever `where` can be written.
#[test]
fn an_undefined_qualified_constraint_is_reported_at_its_whole_name() {
    for (declarations, name) in [
        (
            "fn f<A> x: A -> String where arrays.Nope<A> = \"x\"",
            "arrays.Nope",
        ),
        (
            "fn f<A> x: A -> String where arrays . Nope<A> = \"x\"",
            "arrays . Nope",
        ),
        (
            "fn f<A> x: A -> String where Show<A>, arrays.Nope<A> = \"x\"",
            "arrays.Nope",
        ),
        (
            "effect fn f<A> x: A -> String where arrays.Nope<A> = pure \"x\"",
            "arrays.Nope",
        ),
        (
            "trait T<A> where arrays.Nope<A> {\n  fn m x: A -> String\n}",
            "arrays.Nope",
        ),
        (
            "trait T<A> {\n  fn m<B> x: A -> y: B -> String where arrays.Nope<B>\n}",
            "arrays.Nope",
        ),
        (
            "struct Box<A> { v: A }\n\
             instance<A> Show<Box<A>> where arrays.Nope<A> {\n  fn show x: Box<A> -> String = \"x\"\n}",
            "arrays.Nope",
        ),
        (
            "struct Box<A> { v: A }\n\
             impl<A> Box<A> where arrays.Nope<A> {\n  fn get self: Box<A> -> A = self.v\n}",
            "arrays.Nope",
        ),
    ] {
        assert_errors(
            &format!("import * as arrays from \"std/array\"\n{declarations}"),
            MAIN,
            &[("SES-N0104", name)],
        );
    }
}
