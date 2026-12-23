use seseragi_driver::{compile_module, CompileInput};
use seseragi_syntax::Diagnostic;

fn diagnostics(source: &str) -> Vec<Diagnostic> {
    compile_module(CompileInput::new("main.ssrg", "main.ssrg", source))
        .expect_err("invalid source must stop before code generation")
        .diagnostics
}

fn codes(diagnostics: &[Diagnostic]) -> Vec<(&str, &str)> {
    diagnostics
        .iter()
        .map(|diagnostic| (diagnostic.code.as_str(), diagnostic.message_key.as_str()))
        .collect()
}

const MAIN: &str = "pub effect fn main -> Unit with Console fails ConsoleError = println \"x\"\n";

#[test]
fn comparison_operators_do_not_chain() {
    for source in [
        "pub effect fn main -> Unit with Console fails ConsoleError = println $ show (1 == 1 == True)\n",
        "pub effect fn main -> Unit with Console fails ConsoleError = do {\n  let ok = 1 < 2 < 3\n  println \"x\"\n}\n",
        "fn f a: Int -> Bool = a < 2 + 1 >= False\n",
    ] {
        let found = diagnostics(source);
        assert_eq!(
            codes(&found),
            vec![("SES-P0102", "operator.comparison-chain")],
            "{source}"
        );
    }
}

#[test]
fn joined_and_parenthesized_comparisons_still_compile() {
    let source = "fn f a: Int -> b: Int -> Bool = a < b && b < 3 && (a == b) == False\n\
                  pub effect fn main -> Unit with Console fails ConsoleError = println $ show (f 1 2)\n";
    compile_module(CompileInput::new("main.ssrg", "main.ssrg", source)).unwrap();
}

#[test]
fn a_for_body_is_a_block_whose_lines_are_not_joined() {
    let sequence = "pub effect fn main -> Unit with Console fails ConsoleError = do {\n\
                    \x20 for n <- [7] {\n\
                    \x20   println \"a\"\n\
                    \x20   println \"b\"\n\
                    \x20 }\n\
                    }\n";
    assert_eq!(
        codes(&diagnostics(sequence)),
        vec![("SES-P0001", "parser.block-sequence")]
    );

    let block = "pub effect fn main -> Unit with Console fails ConsoleError = do {\n\
                 \x20 for n <- [7, 8] {\n\
                 \x20   let m = n + 1\n\
                 \x20   println $ show m\n\
                 \x20 }\n\
                 \x20 for n <- [1] { println \"one\" }\n\
                 }\n";
    compile_module(CompileInput::new("main.ssrg", "main.ssrg", block)).unwrap();
}

#[test]
fn a_then_block_with_two_statements_suggests_do() {
    let source = "pub effect fn main -> Unit with Console fails ConsoleError = if True then {\n\
                  \x20 println \"a\"\n\
                  \x20 println \"b\"\n\
                  } else println \"c\"\n";
    assert_eq!(
        codes(&diagnostics(source)),
        vec![("SES-P0001", "parser.block-sequence")]
    );
}

#[test]
fn a_local_alias_without_arguments_reports_only_the_arity() {
    let source = format!(
        "alias Pair<A> = (A, A)\nfn f -> Int = {{\n  let p: Pair = (1, 2)\n  0\n}}\n{MAIN}"
    );
    assert_eq!(
        codes(&diagnostics(&source)),
        vec![("SES-T0601", "alias.arity-mismatch")]
    );
}

#[test]
fn a_newtype_cannot_contain_itself() {
    for (declarations, names) in [
        ("newtype Loop = Loop\n", vec!["Loop"]),
        (
            "alias Inner = Outer\nnewtype Outer = Inner\n",
            vec!["Outer"],
        ),
        (
            "newtype Left = Right\nnewtype Right = Left\n",
            vec!["Left", "Right"],
        ),
    ] {
        let source = format!("{declarations}{MAIN}");
        let found = diagnostics(&source);
        let cycles = found
            .iter()
            .filter(|diagnostic| diagnostic.code == "SES-T0605")
            .map(|diagnostic| &source[diagnostic.primary.start..diagnostic.primary.end])
            .collect::<Vec<_>>();
        assert_eq!(cycles, names, "{source}\n{found:#?}");
    }
}

#[test]
fn a_newtype_may_refer_to_itself_inside_another_type() {
    let source = format!(
        "struct Node {{ next: Maybe<Tree> }}\nnewtype Tree = Node\n\
         type List = | Nil | Cons (Int, Chain)\nnewtype Chain = List\n\
         newtype Deep = Maybe<Deep>\nnewtype Pairs = (Int, Array<Pairs>)\n{MAIN}"
    );
    compile_module(CompileInput::new("main.ssrg", "main.ssrg", &source)).unwrap();
}

#[test]
fn an_impl_type_parameter_must_appear_in_the_target() {
    let source = format!(
        "struct Box<A> {{ value: A }}\nimpl<A, B> Box<A> {{\n  fn get self: Box<A> -> A = self.value\n}}\n{MAIN}"
    );
    let found = diagnostics(&source);
    assert_eq!(
        codes(&found),
        vec![("SES-T0503", "impl.unused-type-parameter")]
    );
    assert_eq!(
        found[0].related[0].message,
        "impl type parameter B does not appear in the impl target"
    );
}

#[test]
fn a_namespace_qualified_struct_pattern_resolves_to_the_struct() {
    use seseragi_driver::{compile_project, ProjectModuleInput};
    use seseragi_project::ModuleGraph;

    let mut graph = ModuleGraph::new();
    graph.add_module("fixture/model".into(), vec![]).unwrap();
    graph
        .add_module(
            "fixture/main".into(),
            vec![("./model".into(), "fixture/model".into())],
        )
        .unwrap();
    let model = "pub struct Profile { name: String, age: Int }\n\
                 pub type User =\n  | Guest\n  | Member { id: Int, name: String }\n";
    let main = "import * as model from \"./model\"\n\
                fn nameOf p: model.Profile -> String =\n\
                \x20 match p { model.Profile { name } -> name }\n\
                fn label u: model.User -> String =\n\
                \x20 match u {\n\
                \x20   model.Guest -> \"guest\"\n\
                \x20   model.Member { name } -> name\n\
                \x20 }\n\
                pub effect fn main -> Unit with Console fails ConsoleError = do {\n\
                \x20 println $ nameOf (model.Profile { name: \"p\", age: 3 })\n\
                \x20 println $ label model.Guest\n\
                }\n";
    let compiled = compile_project(
        graph,
        [("model", model), ("main", main)].map(|(name, source)| {
            ProjectModuleInput::new(
                format!("{name}.ssrg"),
                format!("fixture/{name}"),
                source,
                format!("{name}.js"),
            )
        }),
    );
    assert!(compiled.is_ok(), "{:#?}", compiled.err());
}

#[test]
fn deeply_nested_multiline_for_bodies_parse_in_linear_work() {
    // Each level used to parse its body twice, so the work doubled per level
    // and ran out of the parser's budget.
    let mut body = "println \"x\"".to_owned();
    for _ in 0..12 {
        body = format!("for x <- [1] {{\n{body}\n}}");
    }
    let source =
        format!("pub effect fn main -> Unit with Console fails ConsoleError = do {{\n{body}\n}}\n");
    std::thread::Builder::new()
        .stack_size(64 * 1024 * 1024)
        .spawn(move || {
            compile_module(CompileInput::new("main.ssrg", "main.ssrg", &source)).unwrap();
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn a_for_body_may_continue_a_line_with_an_operator() {
    let continued = "pub effect fn main -> Unit with Console fails ConsoleError = do {\n\
                     \x20 for n <- [1, 2] {\n\
                     \x20   show n\n\
                     \x20     |> println\n\
                     \x20 }\n\
                     }\n";
    compile_module(CompileInput::new("main.ssrg", "main.ssrg", continued)).unwrap();

    let separated = "pub effect fn main -> Unit with Console fails ConsoleError = do {\n\
                     \x20 for n <- [3] { println \"a\"; println \"b\" }\n\
                     }\n";
    assert!(compile_module(CompileInput::new("main.ssrg", "main.ssrg", separated)).is_err());
}

#[test]
fn a_declaration_names_each_member_once() {
    for declaration in [
        "struct S { a: Int, a: String }\n",
        "struct S deriving Eq, Eq { a: Int }\n",
        "newtype K deriving Show, Show = Int\n",
        "type T deriving Eq, Eq = | A | B\n",
        "alias R = { a: Int, a: String }\n",
        "fn f x: { a: Int, a: Int } -> Int = 1\n",
        "trait T<A> {\n  fn t x: A -> Int\n  fn t x: A -> String\n}\n",
    ] {
        let found = diagnostics(&format!("{declaration}{MAIN}"));
        assert_eq!(
            codes(&found),
            vec![("SES-N0002", "name.duplicate-definition")],
            "{declaration}"
        );
    }
}

#[test]
fn a_trait_cannot_require_itself() {
    let found = diagnostics(&format!(
        "trait P<A> where Q<A> {{ fn p x: A -> Int }}\n\
         trait Q<A> where P<A> {{ fn q x: A -> Int }}\n\
         trait R<A> where P<A> {{ fn r x: A -> Int }}\n{MAIN}"
    ));
    assert_eq!(
        codes(&found),
        vec![("SES-T0203", "trait.supertrait-cycle"); 2]
    );
}

#[test]
fn an_impl_needs_a_type_of_its_own_module() {
    for declaration in [
        "impl Maybe<Int> { fn g self: Maybe<Int> -> Int = 1 }\n",
        "alias M = Maybe<Int>\nimpl M { fn g self: M -> Int = 1 }\n",
    ] {
        let found = diagnostics(&format!("{declaration}{MAIN}"));
        assert_eq!(
            codes(&found),
            vec![("SES-T0503", "impl.target-not-local-nominal")],
            "{declaration}"
        );
    }
}

#[test]
fn a_spread_cannot_leave_the_type_of_a_field_open() {
    let merge = |items: &str| {
        format!("fn merge o: {{ x?: String }} -> {{ x?: String }} = {{ {items} }}\n{MAIN}")
    };
    let found = diagnostics(&merge("...{ x: 1 }, ...o"));
    assert_eq!(
        codes(&found),
        vec![("SES-T0101", "record.spread-optional-field")]
    );
    for settled in ["...{ x: 1 }, ...o, x: \"s\"", "...{ x: \"s\" }, ...o"] {
        compile_module(CompileInput::new("main.ssrg", "main.ssrg", &merge(settled))).unwrap();
    }
}

#[test]
fn a_top_level_let_sees_only_earlier_values() {
    for (declaration, key) in [
        (
            "let f: Int -> Int = \\x -> f x\n",
            "module.initialization-cycle",
        ),
        (
            "let a = \\x: Int -> b + x\nlet b = 1\n",
            "module.initialization-order",
        ),
    ] {
        let found = diagnostics(&format!("{declaration}{MAIN}"));
        assert_eq!(codes(&found), vec![("SES-N0201", key)], "{declaration}");
    }
    let source = format!("fn f x: Int -> Int = if x == 0 then b else f (x - 1)\nlet b = 1\n{MAIN}");
    compile_module(CompileInput::new("main.ssrg", "main.ssrg", &source)).unwrap();
}
