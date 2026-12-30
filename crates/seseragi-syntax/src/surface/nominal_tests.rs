use super::*;

use crate::surface_model::{SurfaceField, SurfaceVariant};

#[test]
fn parses_alias_declarations() {
    let module = parse_surface_ast("main.ssrg", "pub alias Boxed<A> = Box<A>\n");

    assert_eq!(
        module.declarations[0],
        SurfaceDecl::Alias {
            visibility: Visibility::Public,
            name: "Boxed".to_owned(),
            name_span: ByteSpan { start: 10, end: 15 },
            type_parameters: vec![crate::TypeParameter::value("A")],
            target: TypeRef::Named {
                name: "Box".to_owned(),
                arguments: vec![TypeRef::Named {
                    name: "A".to_owned(),
                    arguments: Vec::new(),
                    span: ByteSpan { start: 25, end: 26 },
                }],
                span: ByteSpan { start: 21, end: 27 },
            },
            span: ByteSpan { start: 0, end: 27 },
        }
    );
}

#[test]
fn parses_type_declarations() {
    let module = parse_surface_ast(
        "main.ssrg",
        "pub type Maybe<A> =\n  | Nothing\n  | Just A\n",
    );

    assert_eq!(
        module.declarations[0],
        SurfaceDecl::Type {
            visibility: Visibility::Public,
            opaque: false,
            name: "Maybe".to_owned(),
            name_span: ByteSpan { start: 9, end: 14 },
            type_parameters: vec![crate::TypeParameter::value("A")],
            deriving: Vec::new(),
            variants: vec![
                SurfaceVariant {
                    name: "Nothing".to_owned(),
                    name_span: ByteSpan { start: 24, end: 31 },
                    payload: None,
                    span: ByteSpan { start: 22, end: 31 },
                },
                SurfaceVariant {
                    name: "Just".to_owned(),
                    name_span: ByteSpan { start: 36, end: 40 },
                    payload: Some(TypeRef::Named {
                        name: "A".to_owned(),
                        arguments: Vec::new(),
                        span: ByteSpan { start: 41, end: 42 },
                    }),
                    span: ByteSpan { start: 34, end: 42 },
                },
            ],
            span: ByteSpan { start: 0, end: 42 },
        }
    );
}

#[test]
fn rejects_adt_names_that_are_not_uppercase_identifiers() {
    for source in ["type bad = | Rock\n", "type Bad = | rock\n"] {
        let cst = crate::parse_cst("main.ssrg", source);
        let surface = parse_surface_ast("main.ssrg", source);
        let diagnostics = crate::parse_diagnostics("main.ssrg", source);
        let interface = crate::parse_module_interface("artifact/invalid/main.ssrg", source);

        assert_eq!(cst.errors.len(), 1, "{source:?}");
        assert!(surface.declarations.is_empty(), "{source:?}");
        assert_eq!(diagnostics.diagnostics.len(), 1, "{source:?}");
        assert!(interface.exports.is_empty(), "{source:?}");
    }
}

#[test]
fn parses_deriving_clauses_on_nominal_types() {
    let module = parse_surface_ast(
        "main.ssrg",
        "type Color deriving Eq, Ord, Show =\n  | Red\n  | Blue\n",
    );

    assert_eq!(
        module.declarations[0],
        SurfaceDecl::Type {
            visibility: Visibility::Private,
            opaque: false,
            name: "Color".to_owned(),
            name_span: ByteSpan { start: 5, end: 10 },
            type_parameters: Vec::new(),
            deriving: vec!["Eq".to_owned(), "Ord".to_owned(), "Show".to_owned()],
            variants: vec![
                SurfaceVariant {
                    name: "Red".to_owned(),
                    name_span: ByteSpan { start: 40, end: 43 },
                    payload: None,
                    span: ByteSpan { start: 38, end: 43 },
                },
                SurfaceVariant {
                    name: "Blue".to_owned(),
                    name_span: ByteSpan { start: 48, end: 52 },
                    payload: None,
                    span: ByteSpan { start: 46, end: 52 },
                },
            ],
            span: ByteSpan { start: 0, end: 52 },
        }
    );
}

#[test]
fn parses_opaque_nominal_declarations() {
    let module = parse_surface_ast("main.ssrg", "pub opaque newtype UserId = Int\n");

    assert_eq!(
        module.declarations[0],
        SurfaceDecl::Newtype {
            visibility: Visibility::Public,
            opaque: true,
            name: "UserId".to_owned(),
            name_span: ByteSpan { start: 19, end: 25 },
            type_parameters: Vec::new(),
            deriving: Vec::new(),
            representation: TypeRef::Named {
                name: "Int".to_owned(),
                arguments: Vec::new(),
                span: ByteSpan { start: 28, end: 31 },
            },
            span: ByteSpan { start: 0, end: 31 },
        }
    );
}

#[test]
fn parses_private_opaque_nominal_declarations() {
    let module = parse_surface_ast("main.ssrg", "opaque newtype Secret = Int\n");

    assert_eq!(
        module.declarations[0],
        SurfaceDecl::Newtype {
            visibility: Visibility::Private,
            opaque: true,
            name: "Secret".to_owned(),
            name_span: ByteSpan { start: 15, end: 21 },
            type_parameters: Vec::new(),
            deriving: Vec::new(),
            representation: TypeRef::Named {
                name: "Int".to_owned(),
                arguments: Vec::new(),
                span: ByteSpan { start: 24, end: 27 },
            },
            span: ByteSpan { start: 0, end: 27 },
        }
    );
}

#[test]
fn parses_struct_declarations() {
    let module = parse_surface_ast("main.ssrg", "pub struct Box<A> {\n  value: A,\n}\n");

    assert_eq!(
        module.declarations[0],
        SurfaceDecl::Struct {
            visibility: Visibility::Public,
            opaque: false,
            name: "Box".to_owned(),
            name_span: ByteSpan { start: 11, end: 14 },
            type_parameters: vec![crate::TypeParameter::value("A")],
            deriving: Vec::new(),
            fields: vec![SurfaceField {
                name: "value".to_owned(),
                name_span: ByteSpan { start: 22, end: 27 },
                type_ref: TypeRef::Named {
                    name: "A".to_owned(),
                    arguments: Vec::new(),
                    span: ByteSpan { start: 29, end: 30 },
                },
            }],
            span: ByteSpan { start: 0, end: 33 },
        }
    );
}

#[test]
fn nested_record_types_keep_their_struct_fields_and_following_utf8_ranges() {
    let source = "// 雪🙂\npub struct Envelope<A> { first: A, payload: { inner: { label: String }, note?: Bool }, after: Bool }\n";
    let module = parse_surface_ast("nested-雪🙂.ssrg", source);
    let SurfaceDecl::Struct { fields, span, .. } = &module.declarations[0] else {
        panic!()
    };
    assert_eq!(
        fields.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(),
        ["first", "payload", "after"]
    );
    for field in fields {
        assert_eq!(
            &source[field.name_span.start..field.name_span.end],
            field.name
        );
    }
    let TypeRef::Record {
        closed: true,
        fields: record_fields,
        span: record_span,
    } = &fields[1].type_ref
    else {
        panic!()
    };
    assert_eq!(
        &source[record_span.start..record_span.end],
        "{ inner: { label: String }, note?: Bool }"
    );
    assert_eq!(
        record_fields
            .iter()
            .map(|f| f.name.as_str())
            .collect::<Vec<_>>(),
        ["inner", "note"]
    );
    assert!(record_fields[1].optional);
    assert!(matches!(record_fields[0].type_ref, TypeRef::Record { .. }));
    assert_eq!(
        &source[span.start..span.end],
        source.trim_end().trim_start_matches("// 雪🙂\n")
    );
}

#[test]
fn type_declarations_reject_invalid_fields_deriving_and_extra_tokens() {
    let invalid_cases = [
        "struct A deriving (Show, Eq) { x: Int }\n",
        "struct A deriving { x: Int }\n",
        "struct A deriving Show, { x: Int }\n",
        "struct A extra { x: Int }\n",
        "struct B { a: Int, b?: String }\n",
        "struct C { a: Int, garbage }\n",
        "struct D { a foo bar: Int }\n",
        "struct E { a: Int b: String }\n",
        "struct F { a: Int,, b: String }\n",
        "struct G { a: Int\n",
        "pub struct H { pub a: Int }\n",
        "type E deriving (Show, Eq) = | E1\n",
        "type E deriving = | E1\n",
        "type E extra = | E1\n",
        "type F = garbage | F1\n",
        "newtype G deriving (Show, Eq) = Int\n",
        "newtype G deriving = Int\n",
        "newtype G extra = Int\n",
        "newtype G = Int extra\n",
        "alias H foo bar = Int\n",
        "alias H = Int extra\n",
    ];
    for source in invalid_cases {
        let module = parse_surface_ast("invalid-type-decl.ssrg", source);
        let diagnostics = crate::parse_diagnostics("invalid-type-decl.ssrg", source);
        assert!(
            module.declarations.is_empty(),
            "unexpected parsed declaration for:\n{source}\n{:#?}",
            module.declarations
        );
        assert!(
            diagnostics
                .diagnostics
                .iter()
                .any(|d| d.code == "SES-P0001"),
            "expected SES-P0001 for:\n{source}\n{:#?}",
            diagnostics.diagnostics
        );
    }
}

#[test]
fn valid_type_declarations_with_deriving_and_trailing_comma_still_parse() {
    let source = "\
struct Empty deriving Show {}\n\
struct Point<A> deriving Show, Eq {\n\
  x: A,\n\
  y: { label?: String },\n\
}\n\
type Choice<A> deriving Show, Eq =\n\
  | Left A\n\
  | Right Int\n\
newtype Id deriving Show, Eq = Int\n\
alias Pair<A> = (A, A)\n";
    let module = parse_surface_ast("valid-type-decl.ssrg", source);
    let diagnostics = crate::parse_diagnostics("valid-type-decl.ssrg", source);
    assert!(
        diagnostics.diagnostics.is_empty(),
        "unexpected diagnostics: {:#?}",
        diagnostics.diagnostics
    );
    assert_eq!(module.declarations.len(), 5);
}

#[test]
fn record_types_and_declaration_modifiers_reject_extra_tokens_and_invalid_targets() {
    let invalid_cases = [
        // Record types with extra tokens, missing commas, or malformed fields
        "alias A = { a: Int garbage }\n",
        "alias B = { garbage a: Int }\n",
        "alias C = { a: Int b: String }\n",
        "alias D = { a foo: Int }\n",
        "alias E = { a: Int,, b: Int }\n",
        "alias E2 = { , a: Int }\n",
        "alias E3 = { a: Int, garbage }\n",
        "alias E4 = { a: { x: Int y: Int } }\n",
        "type F = | F1 { a: Int garbage }\n",
        "fn g x: { a: Int b: Int } -> Int = x.a\n",
        "fn g<A> x: A -> Int where Show<{ a: Int b: Int }> = 1\n",
        "let h: { a: Int b: Int } = { a: 1, b: 2 }\n",
        "pub let h: { a: Int b: Int } = { a: 1, b: 2 }\n",
        "fn local_let -> Int = { let h: { a: Int b: Int } = { a: 1, b: 2 }; h.a }\n",
        "effect fn do_let -> Int = do { let h: { a: Int b: Int } = { a: 1, b: 2 }; pure h.a }\n",
        "effect fn k -> Int fails { a: Int b: Int } = succeed 1\n",
        "effect fn k x: { a: Int b: Int } -> Int = succeed 1\n",
        "effect fn k -> { a: Int b: Int } = succeed { a: 1, b: 2 }\n",
        "effect fn k -> Int with env: { a: Int b: Int } = succeed 1\n",
        "effect fn k -> Int where Show<{ a: Int b: Int }> = succeed 1\n",
        "foreign \"typescript\" from \"./h.mjs\" { pure fn hid x: { a: Int b: Int } -> Int }\n",
        "foreign \"typescript\" from \"./h.mjs\" { pure fn hid x: Int -> { a: Int b: Int } }\n",
        "operator infixl 6 <+> left: { a: Int b: Int } -> right: Int -> Int = left.a\n",
        "trait T where Show<{ a: Int b: Int }> {}\n",
    ];
    for source in invalid_cases {
        let diagnostics = crate::parse_diagnostics("invalid-record-and-prefix.ssrg", source);
        assert!(
            diagnostics
                .diagnostics
                .iter()
                .any(|d| d.code == "SES-P0001"),
            "expected SES-P0001 for:\n{source}\n{:#?}",
            diagnostics.diagnostics
        );
    }

    let invalid_modifier_cases = [
        // Extra tokens between `pub` and declaration, or disallowed `pub` targets
        ("pub garbage struct S { x: Int }\n", "garbage"),
        ("pub garbage fn i x: Int -> Int = x\n", "garbage"),
        ("pub 1 let j = 1\n", "1"),
        (
            "struct S { x: Int }\npub impl S { fn id self: S -> Int = self.x }\n",
            "impl",
        ),
        (
            "struct S { x: Int }\npub instance Show<S> { fn show self: S -> String = \"\" }\n",
            "instance",
        ),
        ("pub rec { fn a n: Int -> Int = n }\n", "rec"),
        // `opaque` without a type/newtype/struct target
        ("pub opaque fn k x: Int -> Int = x\n", "fn"),
        ("pub opaque T = | T1\n", "T"),
        ("pub opaque N = Int\n", "N"),
        ("opaque fn k x: Int -> Int = x\n", "fn"),
        ("opaque T = | T1\n", "T"),
        ("opaque N = Int\n", "N"),
        // Invalid modifiers on member declarations
        (
            "struct S { x: Int }\nimpl S { pub garbage fn id self: S -> Int = self.x }\n",
            "garbage",
        ),
        (
            "struct S { x: Int }\nimpl S { pub opaque fn id self: S -> Int = self.x }\n",
            "fn",
        ),
        // Invalid deprecated target: destructuring let
        (
            "deprecated \"old\" let (a, b) = (1, 2)\n",
            "deprecated \"old\"",
        ),
    ];
    for (source, expected_token) in invalid_modifier_cases {
        let diagnostics = crate::parse_diagnostics("invalid-modifier.ssrg", source);
        assert!(
            diagnostics.diagnostics.iter().any(|d| {
                d.code == "SES-P0001"
                    && d.message_key == "parser.invalid-declaration-modifiers"
                    && &source[d.primary.start..d.primary.end] == expected_token
            }),
            "expected SES-P0001 modifier diagnostic at `{expected_token}` for:\n{source}\n{:#?}",
            diagnostics.diagnostics
        );
    }

    for source in [
        "deprecated \"old\" struct S deriving = { a: Int }\n",
        "deprecated \"old\" type T = | A Int Int\n",
        "deprecated \"old\" newtype N = Array<Int\n",
        "deprecated \"old\" fn f x: -> Int = 1\n",
    ] {
        let diagnostics = crate::parse_diagnostics("deprecated-body-error.ssrg", source);
        assert!(
            !diagnostics.diagnostics.is_empty(),
            "expected body/clause diagnostic for:\n{source}"
        );
        assert!(
            diagnostics
                .diagnostics
                .iter()
                .all(|d| d.message_key != "parser.invalid-declaration-modifiers"),
            "unexpected invalid-declaration-modifiers for:\n{source}\n{:#?}",
            diagnostics.diagnostics
        );
    }
}

#[test]
fn valid_record_types_and_declaration_modifiers_still_parse() {
    let source = "\
pub import { dep } from \"./dep.ssrg\"\n\
pub foreign \"typescript\" from \"./host.mjs\" {\n\
  pure fn host_id x: Int -> Int\n\
}\n\
alias EmptyRec = {}\n\
alias TrailingComma = { a: Int, }\n\
alias OptionalField = { a?: Int, b ? : String, }\n\
alias MultilineRec = {\n\
  a: Int,\n\
  b?: { nested: String },\n\
}\n\
pub opaque type Hidden = | H1\n\
pub opaque newtype Secret = Int\n\
pub opaque struct Boxed { value: Int }\n\
pub let answer: { a: Int, b?: String } = { a: 1 }\n\
pub fn read x: { a: Int, b?: String } -> Int = x.a\n\
effect fn fails_before_with -> Int fails String with Console = succeed 1\n\
effect fn where_before_fails<A> x: A -> Int where Show<A> fails String = succeed 1\n\
effect fn where_with_fails<A> x: A -> Int where Show<A> with Console fails String = succeed 1\n";
    let diagnostics = crate::parse_diagnostics("valid-record-and-prefix.ssrg", source);
    assert!(
        diagnostics.diagnostics.is_empty(),
        "unexpected diagnostics: {:#?}",
        diagnostics.diagnostics
    );
}

#[test]
fn declarations_and_members_accept_trailing_semicolons() {
    let source = "\
alias S = Int;\n\
newtype N = Int;\n\
struct Boxed { v: Int };\n\
alias A = Int; alias B = String\n\
type T = | T1 | T2;\n\
type U = | U1 Int | U2 { a: Int };\n\
trait Showable<A> {\n\
  fn render self: Self -> String;\n\
  fn show_more self: Self -> String where Show<Self>;\n\
};\n\
foreign \"typescript\" from \"./h.mjs\" {\n\
  pure fn hid x: Int -> Int;\n\
  task fn fetch url: String -> String = \"fetch\";\n\
  pure value version: String;\n\
  opaque type Handle;\n\
  pure fn one x: Int -> Int; pure fn two x: Int -> Int;\n\
  namespace ns {\n\
    pure fn nested x: Int -> Int;\n\
  };\n\
};\n\
pub effect fn main = println \"x\";\n";
    let module = parse_surface_ast("trailing-semicolons.ssrg", source);
    let diagnostics = crate::parse_diagnostics("trailing-semicolons.ssrg", source);
    assert!(
        diagnostics.diagnostics.is_empty(),
        "unexpected diagnostics: {:#?}",
        diagnostics.diagnostics
    );
    // 9 top-level declarations + 7 projected foreign members
    assert_eq!(module.declarations.len(), 16);
    assert_eq!(module.foreign_modules.len(), 1);
    assert_eq!(module.foreign_modules[0].members.len(), 7);

    let invalid_cases = [
        "alias A = Int extra;\n",
        "newtype N = Int extra;\n",
        "struct S { v: Int } extra;\n",
        "struct S { v: Int; }\n",
        "type T = | A; | B\n",
        "foreign \"typescript\" from \"./h.mjs\" { pure fn hid x: { a: Int b: Int } -> Int; }\n",
    ];
    for source in invalid_cases {
        let diagnostics = crate::parse_diagnostics("invalid-semicolons.ssrg", source);
        assert!(
            diagnostics
                .diagnostics
                .iter()
                .any(|d| d.code == "SES-P0001"),
            "expected SES-P0001 for:\n{source}\n{:#?}",
            diagnostics.diagnostics
        );
    }
}
