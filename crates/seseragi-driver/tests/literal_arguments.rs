//! Spec 02: a literal argument takes the declared type of its parameter.

use seseragi_driver::{analyze_module, CompileInput};

const DECLARATIONS: &str = r#"
alias O = { f?: Int, y: Int }
struct Rows { rows: Array<O> }
type Shape = | Many Array<O> | One O
fn take xs: Array<O> -> Int = 1
fn lists xs: List<O> -> Int = 1
fn inner r: { o: O } -> Int = 1
fn deep r: { xs: Array<{ o: O }> } -> Int = 1
fn maybes xs: Array<Maybe<O>> -> Int = 1
fn pairs xs: Array<(O, Int)> -> Int = 1
fn second n: Int -> xs: Array<O> -> Int = n
fn tagged<A> tag: A -> xs: Array<O> -> A = tag
fn twice f: (Int -> Int) -> xs: Array<O> -> Int = f 1
fn paired r: { p: (O, Int) } -> Int = 1
fn coupled r: { p: ({ y: Int }, Int) } -> Int = 1
fn narrow r: { o: { y: Int } } -> Int = r.o.y
fn plain -> { y: Int } = { y: 1 }
fn wide -> { y: Int, z: Int } = { y: 1, z: 2 }
fn nested xs: Array<O> -> O = { y: take xs }
fn field<A> r: { o: O, a: A } -> A = r.a
fn items<A> r: { xs: Array<O>, a: A } -> A = r.a
fn within<A> r: { p: { o: O, a: A }, n: Int } -> A = r.p.a
fn perhaps<A> m: Maybe<{ o: O, a: A }> -> Int = 1
fn rows<A> xs: Array<{ p: (O, Int), a: A }> -> Int = 1
fn each<A> xs: Array<{ o: O, a: A }> -> Int = 1
fn sure m: Maybe<{ o: O }> -> Int = 1
fn some<A> xs: Array<{ o: O, a?: A }> -> Int = 1
fn spare<A> xs: Array<{ o: O, a: A, b?: O }> -> Int = 1
fn inside<A> xs: Array<{ o: O, i: { a?: A, n: Int } }> -> Int = 1
fn both<A> xs: Array<{ o: O, a?: A, b: A }> -> Int = 1
fn all<A> xs: Array<{ a?: A, y: Int }> -> Array<Maybe<A>> = map (\r -> r.a) xs
fn held<A> r: { xs: Array<{ a?: A }> } -> Int = 1
fn opt_array<A> xs: Array<{ a?: A, y: Int }> -> Int = 1
"#;

fn errors(expression: &str) -> Vec<String> {
    let source = format!("{DECLARATIONS}\nlet go = {expression}\n");
    analyze_module(CompileInput::new("m.ssrg", "fixture/literals", &source))
        .diagnostics
        .diagnostics
        .into_iter()
        .filter(|diagnostic| !diagnostic.code.starts_with("SES-L"))
        .map(|diagnostic| {
            let range = &diagnostic.primary;
            format!("{} {}", diagnostic.code, &source[range.start..range.end])
        })
        .collect()
}

#[test]
fn a_literal_argument_may_leave_out_an_optional_field() {
    for expression in [
        "take [{ y: 1 }]",
        "take [{ f: 2, y: 1 }]",
        "take [{ y: 1 }, { f: 2, y: 1 }]",
        "take [{ f: 2, y: 1 }, { y: 1 }]",
        "take ([{ y: 1 }])",
        "[{ y: 1 }] |> take",
        "lists `[{ y: 1 }, { f: 2, y: 1 }]",
        "inner { o: { y: 1 } }",
        "paired { p: ({ y: 1 }, 1) }",
        "paired { p: (plain (), 1) }",
        "deep { xs: [{ o: { y: 1 } }] }",
        "inner { o: { f: 2, y: 1 } }",
        "inner { o: plain () }",
        "{\n  let r: { o: O } = { o: { y: 1 } }\n  inner r\n}",
        "maybes [Nothing, Just ({ y: 1 })]",
        "pairs [({ y: 1 }, 1), ({ f: 2, y: 1 }, 2)]",
        "second 1 [{ y: 1 }]",
        "tagged \"t\" [{ y: 1 }]",
        "twice (\\x -> x + 1) [{ y: 1 }]",
        "Rows { rows: [{ y: 1 }, { f: 2, y: 1 }] }",
        "Many [{ y: 1 }, { f: 2, y: 1 }]",
        "take []",
    ] {
        assert_eq!(errors(expression), Vec::<String>::new(), "{expression}");
    }
}

#[test]
fn a_literal_argument_of_another_type_is_reported_where_it_stands() {
    for (expression, at) in [
        ("take [{ f: 1 }]", "{ f: 1 }"),
        ("take [{ y: 1 }, { y: \"s\" }]", "{ y: \"s\" }"),
        ("take 1", "1"),
        ("inner { o: { f: 1 } }", "{ o: { f: 1 } }"),
        ("narrow { o: wide () }", "{ o: wide () }"),
        ("coupled { p: (wide (), 1) }", "{ p: (wide (), 1) }"),
        ("narrow { o: { y: 1, z: 2 } }", "{ o: { y: 1, z: 2 } }"),
        ("inner { o: { y: 1, z: 2 } }", "{ o: { y: 1, z: 2 } }"),
    ] {
        assert_eq!(
            errors(expression),
            [format!("SES-T0101 {at}")],
            "{expression}"
        );
    }
}

#[test]
fn nested_calls_do_not_double_the_work() {
    let mut value = "{ y: 1 }".to_owned();
    for _ in 0..16 {
        value = format!("nested [{value}, {{ y: 1 }}]");
    }
    assert_eq!(errors(&value), Vec::<String>::new());
}

#[test]
fn fields_of_a_generic_parameter_take_their_declared_type() {
    for expression in [
        "field { o: { y: 1 }, a: 1 }",
        "field { o: { f: 2, y: 1 }, a: 1 }",
        "field { o: plain (), a: 1 }",
        "field { o: wide (), a: 1 }",
        "field { o: { y: 1 }, a: Nothing }",
        "items { xs: [{ y: 1 }, { f: 2, y: 1 }], a: 1 }",
        "within { p: { o: { y: 1 }, a: 1 }, n: 1 }",
        "perhaps (Just ({ o: { y: 1 }, a: 1 }))",
        "sure (Just ({ o: { y: 1 } }))",
        "rows [{ p: ({ f: 1, y: 3 }, 7), a: 1 }, { p: (plain (), 6), a: 2 }]",
    ] {
        assert_eq!(errors(expression), [] as [&str; 0], "{expression}");
    }
}

#[test]
fn fields_of_a_generic_parameter_keep_other_mismatches() {
    for expression in [
        "field { o: { y: 1, z: 2 }, a: 1 }",
        "field { o: { f: \"s\", y: 1 }, a: 1 }",
        "field { o: { f: 1 }, a: 1 }",
        "sure (Just ({ o: { y: 1, z: 2 } }))",
    ] {
        assert!(!errors(expression).is_empty(), "{expression}");
    }
}

#[test]
fn elements_with_different_fields_decide_a_type_parameter() {
    for expression in [
        "each [{ o: { f: 1, y: 1 }, a: Nothing }, { o: { y: 1 }, a: Just 1 }]",
        "each [{ o: { f: 1, y: 1 }, a: [] }, { o: { y: 1 }, a: [1] }]",
        "each [{ o: { f: 1, y: 1 }, a: Left \"x\" }, { o: { y: 1 }, a: Right 1 }]",
        "each [{ o: { y: 1 }, a: Nothing }, { o: { f: 1, y: 1 }, a: Just 1 }]",
    ] {
        assert_eq!(errors(expression), [] as [&str; 0], "{expression}");
    }
    for expression in [
        "each [{ o: { f: 1, y: 1 }, a: 1 }, { o: { y: 1 }, a: \"s\" }]",
        "each [{ o: { f: 1, y: 1 }, a: Nothing }, { o: { z: 1 }, a: Just 1 }]",
    ] {
        assert!(!errors(expression).is_empty(), "{expression}");
    }
}

#[test]
fn elements_leave_an_optional_field_of_a_type_parameter_optional() {
    for expression in [
        "some [{ o: { y: 1 }, a: 1 }]",
        "some [{ o: { y: 1 }, a: 1 }, { o: { y: 2 }, a: 2 }]",
        "some [{ o: { y: 1 }, a: 1 }, { o: { y: 2 } }]",
        "some [{ o: { y: 1 }, a: 1 }, { o: { f: 1, y: 2 } }]",
        "some [{ o: { y: 1 } }, { o: { y: 2 }, a: 1 }]",
        "some [{ o: { y: 1 }, a: Nothing }, { o: { y: 1 }, a: Just 1 }]",
        "inside [{ o: { y: 1 }, i: { a: 1, n: 1 } }]",
        "spare [{ o: { f: 1, y: 1 }, a: 1, b: { y: 1 } }]",
        "both [{ o: { y: 1 }, a: 1, b: 2 }]",
        "both [{ o: { y: 1 }, b: 2 }, { o: { f: 1, y: 1 }, a: 1, b: 2 }]",
        "opt_array [{ a: 1, y: 1 }]",
        "opt_array [{ a: 1, y: 1 }, { y: 1 }]",
        "opt_array [{ y: 1 }, { a: 1, y: 1 }]",
        "opt_array<Int> [{ a: 1, y: 1 }, { y: 1 }]",
    ] {
        assert_eq!(errors(expression), [] as [&str; 0], "{expression}");
    }
    for expression in [
        "opt_array [{ a: 1, y: 1 }, { a: \"s\", y: 1 }]",
        "opt_array [{ a: 1 }]",
    ] {
        assert!(!errors(expression).is_empty(), "{expression}");
    }
}

#[test]
fn every_element_decides_a_type_parameter_of_an_optional_field() {
    for expression in [
        "all [{ y: 1 }, { a: 5, y: 1 }]",
        "all [{ a: 5, y: 1 }, { y: 1 }]",
        "all [{ y: 1 }, { y: 2 }, { a: Just 1, y: 1 }]",
        "inside [{ o: { y: 1 }, i: { a: 1, n: 1 } }, { o: { y: 1 }, i: { n: 1 } }]",
        "inside [{ o: { y: 1 }, i: { n: 1 } }, { o: { f: 1, y: 1 }, i: { a: 1, n: 1 } }]",
        "held { xs: [{ a: 1 }, {}] }",
        "held { xs: [{}, { a: 1 }] }",
    ] {
        assert_eq!(errors(expression), [] as [&str; 0], "{expression}");
    }
    for expression in [
        "all [{ y: 1 }, { a: 1, y: 1 }, { a: \"s\", y: 1 }]",
        "held { xs: [{}, { a: 1 }, { a: \"s\" }] }",
    ] {
        assert!(!errors(expression).is_empty(), "{expression}");
    }
}
