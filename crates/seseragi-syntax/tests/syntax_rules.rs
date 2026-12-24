//! Reading rules of chapter 1 of the specification.

use seseragi_syntax::parse_diagnostics;

/// The code, the message key and the text of each diagnostic.
fn problems(source: &str) -> Vec<(String, String, String)> {
    parse_diagnostics("main.ssrg", source)
        .diagnostics
        .into_iter()
        .map(|problem| {
            let text = source[problem.primary.start..problem.primary.end].to_owned();
            (problem.code, problem.message_key, text)
        })
        .collect()
}

fn assert_problem(source: &str, code: &str, key: &str, text: &str) {
    let expected = (code.to_owned(), key.to_owned(), text.to_owned());
    assert_eq!(problems(source), [expected], "{source:?}");
}

#[test]
fn a_quote_that_is_not_closed_is_an_error() {
    for (literal, rest) in [
        ("\"abc", "\n"),
        ("\"abc", "\r\n"),
        ("\"abc", ""),
        ("\"", "\n"),
        ("\"ab\\\"", "\n"),
        ("\"ab\\\\\\\"", "\n"),
        ("\"ab\\", "\n"),
        ("'a", "\n"),
        ("'\\'", "\n"),
    ] {
        assert_problem(
            &format!("let a = {literal}{rest}"),
            "SES-P0001",
            "literal.unterminated",
            literal,
        );
    }
    assert_eq!(problems("let a = \"ab\\\\\"\nlet b = \"\\\"\"\n"), []);
}

#[test]
fn two_slashes_after_an_operator_start_a_comment() {
    for source in [
        "let a =// note\n  2\n",
        "fn f x: Int ->// note\n  Int = x\n",
        "let a = 1 +// note\n  2\n",
        "let a = 1 +//+ 2\n  3\n",
    ] {
        assert_eq!(problems(source), [], "{source:?}");
    }
    assert!(!problems("operator infixl 5 +// left: Int -> right: Int -> Int = left\n").is_empty());
}

#[test]
fn a_line_that_starts_with_an_infix_operator_continues_the_expression() {
    for operator in ["..", "..=", "+", "|>", "<+>"] {
        let source = format!("let a = 1\n  {operator} 3\nlet b = 2\n");
        assert_eq!(problems(&source), [], "{source:?}");
    }
    let assignment = "effect fn f x: Int -> Unit = do {\n  x\n    := 1\n}\n";
    assert_eq!(problems(assignment), []);
}

#[test]
fn an_operator_symbol_can_end_with_any_of_its_characters() {
    for operator in ["<:", ">:", ">>:", ">->", ".:", "+:", "?:"] {
        let source = format!(
            "operator infixl 5 {operator} left: Int -> right: Int -> Int = left\n\
             let a = 1 {operator} 2\n\
             let b = ({operator}) 1 2\n"
        );
        assert_eq!(problems(&source), [], "{source:?}");
    }
}

#[test]
fn field_names_start_with_a_lowercase_letter() {
    for source in [
        "struct S { Foo: Int }\n",
        "alias R = { Foo: Int }\n",
        "alias R = Array<{ a: { Foo?: Int } }>\n",
        "newtype N = { Foo: Int }\n",
        "type T = | A { Foo: Int }\n",
        "fn f x: { Foo: Int } -> Int = 1\n",
        "let r: (Int, { Foo: Int }) = g ()\n",
        "effect fn f -> Int\nwith a: { Foo: Int } = g ()\n",
        "trait Q<A> {\n  fn q x: A -> { Foo: Int }\n}\n",
        "impl S {\n  fn q self: S -> x: { Foo: Int } -> Int = 1\n}\n",
        "instance Q<Int> {\n  fn q x: Int -> { Foo: Int } = g x\n}\n",
        "fn f x: Int -> Int = {\n  let g: { Foo: Int } = h x\n  x\n}\n",
        "fn f x: Int -> Int = {\n  fn g y: { Foo: Int } -> Int = 1\n  x\n}\n",
        "effect fn f -> Int = do {\n  let g: { Foo: Int } = h ()\n  succeed 1\n}\n",
        "let f = \\r: { Foo: Int } -> 1\n",
        "let f = keep<{ Foo: Int }> 1\n",
        "foreign \"typescript\" from \"./h.mjs\" {\n  pure fn q x: { Foo: Int } -> Int\n}\n",
        "foreign \"typescript\" from \"./h.mjs\" {\n  task fn q x: Int -> Array<{ Foo: Int }>\n}\n",
        "foreign \"typescript\" from \"./h.mjs\" {\n  pure fn q ...x: Array<{ Foo: Int }> -> Int\n}\n",
        "foreign \"typescript\" from \"./h.mjs\" {\n  pure value v: { Foo: Int }\n}\n",
        "foreign \"typescript\" from \"./h.mjs\" {\n  namespace n {\n    pure value v: { Foo: Int }\n  }\n}\n",
        "foreign \"typescript\" from \"./h.mjs\" {\n  namespace n {\n    pure fn q x: { Foo: Int } -> Int\n  }\n}\n",
    ] {
        assert_problem(
            source,
            "SES-P0001",
            "parser.invalid-declaration-name",
            "Foo",
        );
    }
    assert_eq!(problems("struct S { foo: Int, 名: Int, _x: Int }\n"), []);
}

#[test]
fn type_parameters_start_with_an_uppercase_letter() {
    for source in [
        "fn f<item> x: item -> item = x\n",
        "effect fn f<item> x: item -> item = x\n",
        "type T<item> = | A item\n",
        "alias R<item> = Array<item>\n",
        "newtype N<item> = Array<item>\n",
        "struct S<item> { a: item }\n",
        "trait Q<item<_>> {\n  fn q x: item<Int> -> Int\n}\n",
        "trait Q<A> {\n  fn q<item> x: item -> A\n}\n",
        "operator<item> infixl 5 <+> left: item -> right: item -> item = left\n",
        "impl<item> Box<item> {\n}\n",
        "instance<item> Show<Box<item>> {\n  fn show x: Box<item> -> String = \"\"\n}\n",
    ] {
        assert_problem(
            source,
            "SES-P0001",
            "parser.invalid-declaration-name",
            "item",
        );
    }
    assert_eq!(problems("fn f<A, F<_>> x: F<A> -> F<A> = x\n"), []);
    assert_eq!(
        problems("operator infixl 5 <+> a: Int -> b: Int -> Int = a\n"),
        []
    );
}
