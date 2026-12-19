//! A declaration that does not parse is an error where it is written. It used
//! to disappear, and the program ran without it.

use seseragi_syntax::parse_diagnostics;

const MAIN: &str = "\n\npub effect fn main = println \"ok\"\n";

/// The message key and the source text of each error.
fn errors(declaration: &str) -> Vec<(String, String)> {
    let source = format!("{declaration}{MAIN}");
    parse_diagnostics("main.ssrg", &source)
        .diagnostics
        .into_iter()
        .map(|diagnostic| {
            assert_eq!(diagnostic.code, "SES-P0001", "{source}");
            let text = &source[diagnostic.primary.start..diagnostic.primary.end];
            (diagnostic.message_key, text.to_owned())
        })
        .collect()
}

fn assert_error(declaration: &str, message_key: &str, text: &str) {
    assert_eq!(
        errors(declaration),
        [(message_key.to_owned(), text.to_owned())],
        "{declaration}"
    );
}

#[test]
fn an_incomplete_declaration_is_an_error_at_the_declaration() {
    for (message_key, declarations) in [
        (
            "parser.invalid-foreign-declaration",
            &[
                "foreign",
                "foreign hello",
                "pub foreign hello",
                "foreign \"typescript\" from \"node:url\"",
                "foreign \"typescript\" \"node:url\" {\n  opaque type Item\n}",
                "foreign typescript from \"node:url\" {\n  opaque type Item\n}",
                "foreign \"typescript\" {\n  opaque type Item\n}",
                "foreign \"typescript\" from node {\n  opaque type Item\n}",
                "foreign \"typescript\" from \"node:url\" extra {\n  opaque type Item\n}",
            ][..],
        ),
        (
            "parser.invalid-import-declaration",
            &[
                "import",
                "import \"./shop\"",
                "import banana \"./shop\"",
                "import { a }",
                "import { a } \"./shop\"",
                "import { a } from shop",
                "import \"./shop\" { a }",
                "pub import banana",
            ],
        ),
        (
            "parser.declaration-body-required",
            &["trait X<A>", "instance Show<Int>"],
        ),
        (
            "parser.incomplete-declaration",
            &[
                "let",
                "let x",
                "let x: Int",
                "pub let x",
                "pub let x: Int",
                "let (a, b)",
                "effect",
                "effect hello",
            ],
        ),
        (
            "parser.function-body-required",
            &[
                "fn f x: Int -> Int",
                "effect fn f",
                "effect fn f x: Int -> Int",
                "effect fn f -> Unit with Console fails ConsoleError",
            ],
        ),
        (
            "parser.type-variants-required",
            &["type X", "type X Int", "opaque type X"],
        ),
        (
            "parser.type-target-required",
            &[
                "alias X",
                "alias X Int",
                "alias X =",
                "newtype X",
                "newtype X =",
            ],
        ),
        (
            "parser.struct-fields-required",
            &["struct X", "struct X Int"],
        ),
        ("parser.invalid-declaration-header", &["impl X", "instance"]),
    ] {
        for declaration in declarations {
            assert_error(declaration, message_key, declaration);
        }
    }
}

/// A block body is written after `=`. Without it, the error points at the
/// block and tells how to write it.
#[test]
fn a_block_body_without_equals_is_an_error_at_the_block() {
    for (declaration, body) in [
        ("fn twice x: Int -> Int { x + x }", "{ x + x }"),
        ("pub fn twice x: Int -> Int { x + x }", "{ x + x }"),
        ("fn twice<A> x: A -> A where Show<A> { x }", "{ x }"),
        ("fn point x: Int -> { x: Int } { { x: x } }", "{ { x: x } }"),
        (
            "fn wrap x: Int -> Option<{ x: Int }> {\n  Some { x: x }\n}",
            "{\n  Some { x: x }\n}",
        ),
        (
            "effect fn say text: String { println text }",
            "{ println text }",
        ),
        ("effect fn main { println \"hi\" }", "{ println \"hi\" }"),
        (
            "effect fn say text: String -> Unit with Console fails ConsoleError { println text }",
            "{ println text }",
        ),
        (
            "effect fn say -> Unit with { console: Console } { println \"hi\" }",
            "{ println \"hi\" }",
        ),
        (
            "operator infixr 4 <+> left: String -> right: String -> String { left }",
            "{ left }",
        ),
        (
            "rec {\n  fn even n: Int -> Bool { n == 0 }\n}",
            "{ n == 0 }",
        ),
        (
            "struct P { x: Int }\nimpl P {\n  fn get self: P -> Int { self.x }\n}",
            "{ self.x }",
        ),
        (
            "struct P { x: Int }\nimpl P {\n  pub fn get self: P -> Int { self.x }\n}",
            "{ self.x }",
        ),
        (
            "struct P { x: Int }\nimpl P {\n  operator + self -> other: P -> P { self }\n}",
            "{ self }",
        ),
        (
            "struct P { x: Int }\ninstance Show<P> {\n  fn show self: P -> String { \"P\" }\n}",
            "{ \"P\" }",
        ),
    ] {
        let source = format!("{declaration}{MAIN}");
        let diagnostics = parse_diagnostics("main.ssrg", &source).diagnostics;
        let keys = diagnostics
            .iter()
            .map(|diagnostic| diagnostic.message_key.as_str())
            .collect::<Vec<_>>();
        assert_eq!(keys, ["parser.body-equals-required"], "{declaration}");
        let primary = &diagnostics[0].primary;
        assert_eq!(&source[primary.start..primary.end], "{", "{declaration}");
        assert!(
            source[primary.start..].starts_with(body),
            "{declaration}: points at {}",
            &source[primary.start..]
        );
    }
}

/// A record type is not a body, even where a body could start.
#[test]
fn a_record_type_is_not_taken_for_a_block_body() {
    for declaration in [
        "fn point x: Int -> { x: Int }",
        "effect fn say -> Unit with { console: Console }",
        "effect fn say -> Unit with Console, { clock: Clock }",
        "effect fn say -> Unit fails { reason: String }",
        "fn wrap x: Int -> Option<{ x: Int }>",
        "fn first pair: { x: Int } -> Int",
        "struct P { x: Int }\nimpl P {\n  fn get self: P -> { x: Int }\n}",
    ] {
        let errors = errors(declaration);
        assert!(
            errors
                .iter()
                .all(|(message_key, _)| message_key != "parser.body-equals-required"),
            "{declaration}: {errors:?}"
        );
    }
}

#[test]
fn a_foreign_declaration_names_a_known_language() {
    assert_error(
        "foreign \"banana\" from \"node:url\" {\n  opaque type Item\n}",
        "parser.unknown-foreign-language",
        "\"banana\"",
    );
}

#[test]
fn code_that_is_not_a_member_is_an_error_where_it_is_written() {
    for head in [
        "foreign \"typescript\" from \"node:url\"",
        "trait X<A>",
        "instance X<Int>",
        "impl X",
    ] {
        for body in ["{\n  hello world\n}", "{ hello world }"] {
            assert_error(
                &format!("{head} {body}"),
                "parser.unexpected-member",
                "hello world",
            );
        }
    }
    let foreign = "foreign \"typescript\" from \"node:url\"";
    for body in [
        "{\n  hello world\n  opaque type Item\n}",
        "{\n  opaque type Item\n  hello world\n}",
        "{\n  opaque type Item\n  hello world\n  opaque type Other\n}",
        "{\n  pure fn make x: Int -> Int = \"make\"\n  hello world\n}",
        "{\n  namespace inner {\n    hello world\n  }\n}",
        "{\n  namespace inner {\n    opaque type Item\n  }\n  hello world\n}",
        "{ namespace inner { opaque type Item } hello world }",
    ] {
        assert_error(
            &format!("{foreign} {body}"),
            "parser.unexpected-member",
            "hello world",
        );
    }
}

#[test]
fn code_after_a_method_is_an_error_where_it_is_written() {
    for head in ["struct Y { a: Int }\nimpl Y", "instance X<Int>"] {
        for separator in ["; ", "\n  "] {
            let source = format!("{head} {{\n  fn run x: Int -> Int = 1{separator}hello world\n}}");
            assert!(
                errors(&source).contains(&(
                    "parser.unexpected-member".to_owned(),
                    "hello world".to_owned()
                )),
                "{source}"
            );
        }
    }
}

#[test]
fn an_effect_fn_in_a_body_is_an_error_that_tells_how_to_write_it() {
    let method = "effect fn run self: Y -> Unit with Console fails ConsoleError = println \"x\"";
    for body in [
        format!("{{\n  {method}\n}}"),
        format!("{{\n  {method}\n  fn other self: Y -> Int = 1\n}}"),
        format!("{{\n  fn other self: Y -> Int = 1\n  {method}\n}}"),
    ] {
        let source = format!("struct Y {{ a: Int }}\nimpl Y {body}");
        assert!(
            errors(&source).contains(&("parser.effect-fn-member".to_owned(), method.to_owned())),
            "{source}\n{:#?}",
            errors(&source)
        );
    }
}

#[test]
fn an_incomplete_foreign_member_is_an_error_at_the_member() {
    for member in [
        "opaque Item",
        "opaque type Item extra",
        "pure fn",
        "task value x: Int",
        "pure value x: Int = 3",
        "pure fn make x: Int -> Int = make",
        "pure fn make x: Int -> Int = \"make\" extra",
        "pure fn join ...parts: Array<String> -> separator: String -> String",
        "pure fn join x: Int -> ...a: Array<Int> -> ...b: Array<Int> -> Int",
        "pure property fn size self: Item -> ...rest: Array<Int> -> Int",
    ] {
        assert_error(
            &format!("foreign \"typescript\" from \"node:url\" {{\n  {member}\n}}"),
            "parser.invalid-foreign-member",
            member,
        );
    }
}

#[test]
fn complete_declarations_stay_valid() {
    for declaration in [
        "import { a, b as c } from \"./shop\"",
        "import * as shop from \"./shop\"",
        "import {} from \"./shop\"",
        "pub import { a } from \"./shop\";",
        "foreign \"typescript\" from \"node:url\" {}",
        "pub foreign \"typescript\" from \"node:url\" {\n  // the host type\n  opaque type Item<A>;\n  deprecated \"old\"\n  pure value item: Item<Int> = \"item\"\n  pure fn make\n    x: Int\n    -> Item<Int>\n  task method fn run self: Item<Int> -> Int = \"run\"\n  namespace inner = \"Inner\" { pure fn f x: Int -> Int; opaque type Other }\n}",
        "trait X<A> {}",
        "trait X<A>\nwhere Show<A> {\n  // a comment\n  fn run x: A -> Int\n}",
        "struct Y { a: Int }\nimpl Y {\n  pub fn run self: Y -> Int = self.a\n}",
    ] {
        assert_eq!(errors(declaration), [], "{declaration}");
    }
}

/// The body of a namespace ends it, without a separator. The members after it
/// used to disappear.
#[test]
fn members_on_the_line_of_a_namespace_are_all_kept() {
    let source = "foreign \"typescript\" from \"node:url\" { namespace a { opaque type A } namespace b { opaque type B } deprecated \"old\" opaque type C }\n";
    let module = seseragi_syntax::parse_surface_ast("main.ssrg", source);
    assert_eq!(module.foreign_modules[0].members.len(), 3, "{module:#?}");
    assert_eq!(errors(source), []);
}

#[test]
fn a_struct_field_mistake_is_an_error_at_the_field() {
    for (fields, message_key, text) in [
        ("{ a Int }", "parser.invalid-struct-field", "a"),
        ("{ a: Int, b }", "parser.invalid-struct-field", "b"),
        ("{ a: }", "parser.invalid-struct-field", "a"),
        ("{ a: Int b: Int }", "parser.struct-field-separator", "b"),
        (
            "{\n  a: Int\n  b: Int\n}",
            "parser.struct-field-separator",
            "b",
        ),
        ("{ a: Array<Int }", "parser.invalid-type", "Array<Int"),
        (
            "{ a: Map<String Int> }",
            "parser.invalid-type",
            "Map<String Int>",
        ),
        (
            "{ a: Map<String Int>, b: Int }",
            "parser.invalid-type",
            "Map<String Int>",
        ),
        (
            "{ a: Int, b: Array<Int, c: Int }",
            "parser.invalid-type",
            "Array<Int",
        ),
        ("{ a: Int = 1 }", "parser.invalid-type", "Int = 1"),
        (
            "{ a: Array<Int> b: Int }",
            "parser.struct-field-separator",
            "b",
        ),
    ] {
        assert_error(&format!("struct X {fields}"), message_key, text);
    }
}

#[test]
fn a_broken_type_after_the_equals_sign_is_an_error_at_the_type() {
    for (declaration, text) in [
        ("alias X = Array<Int", "Array<Int"),
        ("alias X = { a Int }", "{ a Int }"),
        ("alias X = Int ->", "Int ->"),
        ("newtype X = Map<String Int>", "Map<String Int>"),
        ("newtype X = Int Int", "Int Int"),
    ] {
        assert_error(declaration, "parser.invalid-type", text);
    }
    assert_error(
        "alias X = Int\nhello world",
        "parser.module-expression-statement",
        "hello world",
    );
}

/// The syntax tree reports a missing part of the same declaration, and used to
/// place it at the next one.
#[test]
fn one_mistake_in_a_declaration_is_one_error() {
    for (declaration, message_key, text) in [
        ("type = | A", "parser.invalid-declaration-name", "type"),
        ("alias = Int", "parser.invalid-declaration-name", "alias"),
        ("struct { a: Int }", "parser.invalid-declaration-name", "{"),
        ("opaque", "parser.invalid-declaration-modifiers", "opaque"),
        ("pub", "parser.invalid-declaration-modifiers", "pub"),
        (
            "deprecated hello",
            "parser.invalid-declaration-modifiers",
            "hello",
        ),
        ("type X =", "parser.expected-expression", ""),
    ] {
        assert_error(declaration, message_key, text);
    }
}

/// Each block body without `=` is checked within its own declaration, so a
/// file with many of them parses in time that grows with its length.
#[test]
fn many_block_bodies_without_equals_parse_in_linear_time() {
    let source = (0..4000)
        .map(|index| format!("fn f{index} x: Int -> Int {{ x + x }}\n"))
        .collect::<String>();
    let started = std::time::Instant::now();
    let diagnostics = parse_diagnostics("main.ssrg", &source).diagnostics;
    let elapsed = started.elapsed();
    assert_eq!(diagnostics.len(), 4000);
    assert!(diagnostics
        .iter()
        .all(|diagnostic| diagnostic.message_key == "parser.body-equals-required"));
    assert!(elapsed.as_secs() < 10, "took {elapsed:?}");
}
