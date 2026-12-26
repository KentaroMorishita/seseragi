use crate::lex;

/// The message keys, with the source text each one points at.
fn findings(source: &str) -> Vec<(String, &str)> {
    let stream = lex("main.ssrg", source);
    let module = super::parse_surface_ast_from_tokens(&stream);
    super::validation::declaration_diagnostics(&stream.tokens, &module)
        .into_iter()
        .map(|diagnostic| {
            let range = diagnostic.primary;
            (diagnostic.message_key, &source[range.start..range.end])
        })
        .collect()
}

#[test]
fn a_header_part_the_grammar_does_not_have_is_reported_where_it_is() {
    for (source, key, text) in [
        ("trait T {}\n", "parser.trait-type-parameter-required", "T"),
        ("trait T<> {}\n", "parser.empty-type-parameters", "<>"),
        (
            "fn f<> x: Int -> Int = x\n",
            "parser.empty-type-parameters",
            "<>",
        ),
        ("impl<> S {}\n", "parser.empty-type-parameters", "<>"),
        (
            "fn f x: Int -> Int where = x\n",
            "parser.empty-clause",
            "where",
        ),
        (
            "effect fn f u: Unit -> Unit with = g ()\n",
            "parser.empty-clause",
            "with",
        ),
        (
            "effect fn f -> Unit with Console, fails = g ()\n",
            "parser.empty-clause",
            "fails",
        ),
        (
            "struct S deriving { a: Int }\n",
            "parser.empty-clause",
            "deriving",
        ),
        (
            "effect fn f -> Unit with A with B = g ()\n",
            "parser.duplicate-clause",
            "with",
        ),
        (
            "effect fn f -> Unit fails A fails B = g ()\n",
            "parser.duplicate-clause",
            "fails",
        ),
        (
            "fn f<A> x: A -> A where Eq<A> where Show<A> = x\n",
            "parser.duplicate-clause",
            "where",
        ),
        (
            "operator<A> infix 4 <=> a: A -> b: A -> Bool where Eq<A> where Show<A> = c\n",
            "parser.duplicate-clause",
            "where",
        ),
        (
            "trait T<A> where Eq<A> where Show<A> {}\n",
            "parser.duplicate-clause",
            "where",
        ),
        (
            "struct S deriving Eq deriving Show { a: Int }\n",
            "parser.duplicate-clause",
            "deriving",
        ),
        (
            "let a = {\n  fn f<> x: Int -> Int = x\n  f 1\n}\n",
            "parser.empty-type-parameters",
            "<>",
        ),
        (
            "import {,} from \"a\"\n",
            "parser.invalid-import-declaration",
            ",",
        ),
        (
            "rec {\n  pub fn f x: Int -> Int = x\n}\n",
            "parser.rec-member-modifier",
            "pub",
        ),
        (
            "rec {\n  deprecated \"a\" fn f x: Int -> Int = x\n}\n",
            "parser.rec-member-modifier",
            "deprecated",
        ),
    ] {
        assert_eq!(findings(source), [(key.to_owned(), text)], "{source}");
    }
}

#[test]
fn an_operator_named_with_empty_angles_is_not_a_parameter_list() {
    let keys = |source| {
        findings(source)
            .into_iter()
            .map(|(key, _)| key)
            .collect::<Vec<_>>()
    };
    let named = keys("operator <> a: Int -> b: Int -> Int = a\n");
    assert!(!named.is_empty());
    assert!(!named.contains(&"parser.empty-type-parameters".to_owned()));
    assert_eq!(
        findings("operator<> infixl 5 <+> a: Int -> b: Int -> Int = a\n"),
        [("parser.empty-type-parameters".to_owned(), "<>")]
    );
}

#[test]
fn clauses_of_different_declarations_are_apart() {
    for source in [
        "effect fn f -> Unit where Eq<A> fails { a: Int } with { b: Int } = g ()\neffect fn h -> Unit with C = g ()\n",
        "trait T<A> where Eq<A> {\n  fn m x: A -> Int where Show<A>\n  fn n x: A -> Int where Show<A>\n}\n",
        "struct S deriving Eq {}\nstruct R deriving Eq {}\n",
        "rec {\n  fn f<A> x: A -> A where Eq<A> = x\n  fn g<A> x: A -> A where Eq<A> = x\n}\n",
        "import { a, } from \"a\"\nimport {} from \"b\"\n",
        "fn f x: Int -> Int = match x {\n  y when y > 0 -> 1\n  _ -> 2\n}\n",
    ] {
        assert_eq!(findings(source), [], "{source}");
    }
}

/// Forms that Appendix A lists apart from the plain ones.
#[test]
fn the_forms_of_the_appendix_parse() {
    for source in [
        "import { a, } from \"a\"\n",
        "let a = [1, 2,]\nlet b = `[1, 2,]\n",
        "let a: { x: Int, } = { x: 1 }\nlet b: Array<Int,> = []\n",
        "fn f<A,> x: A -> A where Eq<A,>, = x\n",
        "trait T<F<_, _>> {\n  fn m x: F<Int, Int> -> Int\n}\n",
        "alias Run = EitherT<String, Effect<{}, Never, _,>, Int>\n",
        "fn f x: Maybe<Int> -> Maybe<Int> = do {\n  let y: Int = 1\n  x\n}\n",
        "let a = Just 1 >>= \\x -> Just x\nlet b = 1 + if c then 1 else 2\n",
        "let a = 1 + match 1 {\n  _ -> 2\n}\nlet b = f $ for x <- xs {\n  g x\n}\n",
        "let a = match x {\n  Just (Just y) -> y\n  Just -1 -> 1\n  (z) -> 2\n}\n",
        "let a = match xs {\n  [x, ..._,] -> x\n  [...rest,] -> 1\n  [x, y,] -> 2\n}\n",
        "let f: Int -> Int = \\_ -> 1\n",
        "type T =\n  | A Int -> Int\n",
    ] {
        let diagnostics = crate::parse_diagnostics("main.ssrg", source).diagnostics;
        assert!(diagnostics.is_empty(), "{source}{diagnostics:#?}");
    }
    for source in [
        "let a = (1, 2,)\n",
        "let a: (Int, Int,) = b\n",
        "let a = match x {\n  (y, z,) -> y\n}\n",
        "struct S deriving Eq, { a: Int }\n",
    ] {
        let diagnostics = crate::parse_diagnostics("main.ssrg", source).diagnostics;
        assert!(!diagnostics.is_empty(), "{source}");
    }
}

#[test]
fn an_import_holds_only_what_the_grammar_has() {
    let key = "parser.invalid-import-declaration";
    for (clause, text) in [
        ("", "import  from"),
        ("*", "*"),
        ("* map", "map"),
        ("map", "map"),
        ("map, { filter }", "map"),
        ("{ map } { filter }", "{"),
        ("{ map filter }", "filter"),
        ("{ map,, filter }", ","),
        ("{ (map) }", "("),
        ("{ map: m }", ":"),
        ("{ list.map }", "."),
        ("{ \"map\" }", "\"map\""),
        ("{ * as m }", "*"),
    ] {
        for visibility in ["", "pub "] {
            let source = format!("{visibility}import {clause} from \"a\"\n");
            assert_eq!(findings(&source), [(key.to_owned(), text)], "{source}");
        }
    }
    for clause in [
        "{}",
        "{ map }",
        "{ map, }",
        "{ map as m, Maybe as M, operator <+>, operator <*, }",
        "{\n  map, // one\n  filter\n}",
        "* as array",
    ] {
        let source = format!("import {clause} from \"a\"\n");
        assert_eq!(findings(&source), [], "{source}");
    }
}

#[test]
fn a_constructor_parameter_takes_only_holes() {
    let key = "parser.invalid-constructor-parameter";
    for (source, text) in [
        ("trait T<F<>> {}\n", "<>"),
        ("trait T<F<Int>> {}\n", "Int"),
        ("trait T<A, F<_, Int>> {}\n", "Int"),
        ("fn f<F<>, A> x: Int -> Int = x\n", "<>"),
        ("type T<F<A>> = | A\n", "A"),
        ("impl<F<Int>> S<F> {}\n", "Int"),
        ("trait T<F<_ _>> {}\n", "_"),
        ("trait T<F<_,,_>> {}\n", ","),
        ("trait T<F<,_>> {}\n", ","),
        (
            "operator<A, F<>> infixl 5 <+> a: A -> b: A -> A = a\n",
            "<>",
        ),
    ] {
        assert_eq!(findings(source), [(key.to_owned(), text)], "{source}");
    }
    for source in [
        "trait T<F<_>> {}\n",
        "trait T<F<_, _>, A> {}\n",
        "trait T<F<_,>,> {}\n",
        "impl<A> S<Box<A>> {}\n",
    ] {
        assert_eq!(findings(source), [], "{source}");
    }
}

#[test]
fn an_imported_operator_keeps_its_name() {
    for (alias, text) in [("as <-+>", "as <-+>"), ("as plus", "as"), ("as", "as")] {
        let source = format!("import {{ operator <+> {alias} }} from \"a\"\n");
        assert_eq!(
            findings(&source),
            [("parser.operator-import-alias".to_owned(), text)],
            "{source}"
        );
    }
}

#[test]
fn type_parameters_are_names_between_commas() {
    for (parameters, text) in [
        ("<,>", ","),
        ("<, A>", ","),
        ("<A,, B>", ","),
        ("<A B>", "B"),
        ("<A _>", "_"),
        ("<_>", "_"),
        ("<1>", "1"),
        ("<A: Int>", ":"),
        ("<F<_> A>", "A"),
    ] {
        for source in [
            format!("trait T{parameters} {{}}\n"),
            format!("fn f{parameters} x: Int -> Int = x\n"),
            format!("effect fn f{parameters} x: Int = g x\n"),
        ] {
            assert_eq!(
                findings(&source),
                [("parser.invalid-type-parameters".to_owned(), text)],
                "{source}"
            );
        }
    }
    for source in [
        "trait T<A, B,> {}\n",
        "trait T<\n  A, // one\n  F<_>\n> {}\n",
        "import { operator <+>, operator <*, operator < } from \"a\"\n",
        "operator<A, F<_>> infixl 5 <+> a: F<A> -> b: F<A> -> F<A> = a\n",
    ] {
        assert_eq!(findings(source), [], "{source}");
    }
}

#[test]
fn an_effect_function_header_drops_nothing() {
    for header in [
        "f<<A>> x: Int",
        "f 1",
        "f , x: Int",
        "f x",
        "f x: Int,",
        "f x: Int y: Int",
        "f + x: Int",
        "f x: Int ->",
        "f x: Int Int -> Int",
        "f 1 -> Int with Console",
        "f x: Int y: Int -> Int fails String",
    ] {
        let source = format!("effect fn {header} = g ()\n");
        assert_eq!(
            findings(&source),
            [(
                "parser.invalid-effect-function-header".to_owned(),
                format!("effect fn {header}").as_str()
            )],
            "{source}"
        );
    }
    for header in [
        "f",
        "f x: Int",
        "f x: Int -> y: Array<Int>",
        "f<A> x: A -> g: (A -> Int)",
        "f -> Int with Console fails String",
        "f x: Int -> (Int -> Int) with g: (Int -> Int)",
    ] {
        let source = format!("effect fn {header} = g ()\n");
        assert_eq!(findings(&source), [], "{source}");
    }
}

/// The words with a meaning only in certain places (1.9).
const CONTEXTUAL: [&str; 18] = [
    "as",
    "alias",
    "deprecated",
    "deriving",
    "foreign",
    "from",
    "impl",
    "import",
    "infix",
    "infixl",
    "infixr",
    "instance",
    "newtype",
    "opaque",
    "operator",
    "struct",
    "trait",
    "type",
];

const NAME_POSITIONS: [&str; 13] = [
    "let K = 1\n",
    "fn K a: Int -> Int = a\n",
    "fn f K: Int -> b: Int -> Int = K + b\n",
    "fn f a: Int\n  -> K: Int\n  -> Int = a + K\n",
    "effect fn K K: Int = succeed K\n",
    "trait T<A> { fn K K: A -> Int }\n",
    "struct S { a: Int }\nimpl S {\n  fn K self: S -> K: Int -> Int = K\n}\n",
    "struct S { a: Int, K: Int }\nfn f s: S -> Int = s.K\n",
    "fn f r: { K: Int } -> Int = match r { { K: v } -> v }\n",
    "fn f a: Int -> Int = {\n  let K = a\n  K + a\n}\n",
    "fn f a: Int -> Int = (\\K -> K) a\n",
    "import * as K from \"std/array\"\n",
    "import { K, length as K } from \"std/array\"\n",
];

fn all_findings(source: &str) -> Vec<(String, String)> {
    crate::parse_diagnostics("main.ssrg", source)
        .diagnostics
        .into_iter()
        .map(|diagnostic| {
            let range = diagnostic.primary;
            (
                diagnostic.message_key,
                source[range.start..range.end].to_owned(),
            )
        })
        .collect()
}

#[test]
fn a_contextual_word_is_a_name_wherever_a_name_can_be() {
    for word in CONTEXTUAL {
        for position in NAME_POSITIONS {
            let source = position.replace('K', word);
            assert_eq!(all_findings(&source), [], "{source}");
        }
    }
}

#[test]
fn a_contextual_word_starts_no_declaration_inside_braces() {
    for word in CONTEXTUAL {
        for rest in ["Nothing", "< 2", "<Int> 1", "|> f", "+ 1"] {
            let source =
                format!("fn g x: Int -> Int = {{\n  let {word} = x\n  {word} {rest}\n}}\n");
            assert_eq!(all_findings(&source), [], "{source}");
        }
    }
    assert_eq!(
        all_findings("trait T {\n  fn f a: Int -> Int\n}\n"),
        [(
            "parser.trait-type-parameter-required".to_owned(),
            "T".to_owned()
        )]
    );
}

#[test]
fn a_reserved_word_is_a_name_nowhere() {
    for position in NAME_POSITIONS {
        let source = position.replace('K', "where");
        assert!(!all_findings(&source).is_empty(), "{source}");
    }
    assert_eq!(
        all_findings("fn f a: Int -> Int = {\n  let where = a\n  a\n}\n"),
        [("parser.reserved-name".to_owned(), "where".to_owned())]
    );
}

#[test]
fn an_import_tells_an_operator_from_a_value_named_operator() {
    let source = "import { operator, operator <+>, operator as op } from \"./lib\"\n";
    let module = super::parse_surface_ast("main.ssrg", source);
    let items: Vec<_> = module.imports[0]
        .items
        .iter()
        .map(|item| (item.namespace.as_str(), item.name.as_str()))
        .collect();
    assert_eq!(
        items,
        [
            ("value", "operator"),
            ("operator", "<+>"),
            ("value", "operator")
        ]
    );
    assert_eq!(all_findings(source), []);
}

#[test]
fn an_operator_can_be_a_dot_and_an_equals_sign() {
    let source = "operator infixl 5 .= a: Int -> b: Int -> Int = a + b\nlet c = 1 .= 2\n";
    assert_eq!(all_findings(source), []);
}

#[test]
fn a_foreign_member_has_the_shape_and_names_of_its_kind() {
    let findings = |member: &str| {
        all_findings(&format!(
            "foreign \"typescript\" from \"./h.js\" {{\n  {member}\n}}\n"
        ))
    };
    for member in [
        "pure property fn p self: C -> Int",
        "pure method fn m self: C -> Int",
        "pure method fn m self: C -> ...xs: Array<Int> -> Int",
        "pure constructor fn c -> C",
        "pure fn f -> Int",
        "pure value v: Array<Int> = \"V\"",
        "opaque type C<A>",
        "namespace n = \"N\" { namespace m { pure value v: Int = \"V\" } }",
    ] {
        assert_eq!(findings(member), [], "{member}");
    }
    for member in [
        "pure property fn p self: C -> k: Int -> Int",
        "pure property fn p -> Int",
        "pure method fn m -> Int",
        "pure constructor value v: Int",
        "pure method value v: Int",
        "pure property value v: Int",
        "pure value v: Int x y",
    ] {
        assert_eq!(
            findings(member),
            [(
                "parser.invalid-foreign-member".to_owned(),
                member.to_owned()
            )],
        );
    }
    for member in ["opaque type C<>", "namespace n { opaque type C<> }"] {
        assert_eq!(
            findings(member),
            [("parser.empty-type-parameters".to_owned(), "<>".to_owned())],
            "{member}"
        );
    }
    for (member, name) in [
        ("pure fn Add x: Int -> Int", "Add"),
        ("pure fn add X: Int -> Int", "X"),
        ("pure value VERSION: String", "VERSION"),
        ("opaque type c", "c"),
        ("namespace Ns { pure fn f -> Int }", "Ns"),
        ("namespace n { pure value V: Int }", "V"),
    ] {
        assert_eq!(
            findings(member),
            [(
                "parser.invalid-declaration-name".to_owned(),
                name.to_owned()
            )],
            "{member}"
        );
    }
}
