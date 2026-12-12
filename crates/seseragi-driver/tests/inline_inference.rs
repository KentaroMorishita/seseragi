use seseragi_driver::{analyze_module, compile_module, CompileInput};

#[test]
fn inline_comprehension_instantiates_effect_payload() {
    let source = r#"
import * as random from "std/random"
import * as arrays from "std/array"
pub effect fn main -> Unit
with Console, Random
fails ConsoleError = do {
  shuffled <- random.shuffle [n | n <- 1..=9]
  println $ show shuffled
  println $ show (arrays.sort shuffled)
}
"#;
    let analysis = analyze_module(CompileInput::new("inline.ssrg", "fixture/inline", source));
    assert!(
        analysis.diagnostics.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    compile_module(CompileInput::new("inline.ssrg", "fixture/inline", source))
        .expect("inline effect payload is concrete before evidence and lowering");
}

#[test]
fn inline_collection_matrix_matches_let_bound_pure_effect_and_partial_calls() {
    for (container, prefix) in [("Array", ""), ("List", "`")] {
        let literal = format!("{prefix}[1, 2, 3]");
        let comprehension = format!("{prefix}[n | n <- 1..=3]");
        let expressions = [
            literal.clone(),
            comprehension.clone(),
            format!("{prefix}[n | n <- [1, 2, 3]]"),
            format!("(if True then {comprehension} else {literal})"),
            format!("(match True {{ True -> {comprehension}\n False -> {literal} }})"),
            format!("{{ let values = {comprehension}\n values }}"),
        ];
        for expression in expressions {
            let source = format!(
                r#"
fn keep<A> values: {container}<A> -> {container}<A> = values
fn keepFirst<A> values: {container}<A> -> ignored: {container}<A> -> {container}<A> = values
effect fn echo<A> values: {container}<A> -> {container}<A> = succeed values
let standalone = {expression}
let inlineValue = keep {expression}
let boundValue = keep standalone
let partial = keepFirst {expression}
let partialValue = partial standalone
pub effect fn main = do {{
  effectValue <- echo {expression}
  boundEffectValue <- echo standalone
  println $ show inlineValue
  println $ show partialValue
  println $ show effectValue
  println $ show boundEffectValue
}}
"#
            );
            let analysis =
                analyze_module(CompileInput::new("matrix.ssrg", "fixture/matrix", &source));
            assert!(
                analysis.diagnostics.diagnostics.is_empty(),
                "{container} {expression}: {:?}",
                analysis.diagnostics
            );
            for name in [
                "standalone",
                "inlineValue",
                "boundValue",
                "partialValue",
                "effectValue",
                "boundEffectValue",
            ] {
                let symbol = analysis
                    .symbols
                    .iter()
                    .find(|symbol| symbol.name == name)
                    .unwrap();
                assert_eq!(
                    symbol.type_name.as_deref(),
                    Some(format!("{container}<Int>").as_str()),
                    "{expression}: {name}"
                );
            }
            compile_module(CompileInput::new("matrix.ssrg", "fixture/matrix", &source))
                .unwrap_or_else(|diagnostics| panic!("{container} {expression}: {diagnostics:?}"));
        }
    }
}

#[test]
fn nested_expected_collection_elements_preserve_inferred_fields() {
    for (element_type, expression, concrete_type) in [
        ("(Int, A)", "[(n, n + 1) | n <- 1..=3]", "(Int, Int)"),
        (
            "{ value: A }",
            "[{ value: n } | n <- 1..=3]",
            "{ value: Int }",
        ),
        ("{ value: A }", "[{ value: 1 }]", "{ value: Int }"),
        ("(Int, A)", "[(1, 2)]", "(Int, Int)"),
    ] {
        let source = format!(
            r#"
fn keep<A> values: Array<{element_type}> -> Array<{element_type}> = values
let result = keep {expression}
pub let checked: Array<{concrete_type}> = result
let rendered = show result
"#
        );
        compile_module(CompileInput::new("nested.ssrg", "fixture/nested", &source))
            .unwrap_or_else(|diagnostics| panic!("{expression}: {diagnostics:?}"));
    }
}

#[test]
fn imported_generic_calls_keep_concrete_analysis_and_compile_types() {
    use seseragi_driver::{analyze_project, compile_project, ProjectModuleInput};
    use seseragi_project::ModuleGraph;
    let mut graph = ModuleGraph::new();
    graph
        .add_module(
            "fixture/inline::domain".to_owned(),
            std::iter::empty::<(String, String)>(),
        )
        .unwrap();
    graph
        .add_module(
            "fixture/inline::main".to_owned(),
            [("./domain".to_owned(), "fixture/inline::domain".to_owned())],
        )
        .unwrap();
    let inputs = [
        ProjectModuleInput::new("domain.ssrg", "fixture/inline::domain", include_str!("../../../examples/spec/fixtures/projects/inline-polymorphic-inference/src/domain.ssrg"), "dist/domain.js"),
        ProjectModuleInput::new("main.ssrg", "fixture/inline::main", include_str!("../../../examples/spec/fixtures/projects/inline-polymorphic-inference/src/main.ssrg"), "dist/main.js"),
    ];
    let analysis = analyze_project(graph.clone(), inputs.clone()).unwrap();
    let document = &analysis.documents["fixture/inline::main"];
    assert!(
        document.diagnostics.diagnostics.is_empty(),
        "{:?}",
        document.diagnostics
    );
    for (name, expected) in [
        ("inlineArray", "Array<Int>"),
        ("inlineList", "List<Int>"),
        ("arrayValue", "Array<Int>"),
        ("listValue", "List<Int>"),
        ("shuffled", "Array<Int>"),
    ] {
        let symbol = document
            .symbols
            .iter()
            .find(|symbol| symbol.name == name)
            .unwrap();
        assert_eq!(symbol.type_name.as_deref(), Some(expected), "{name}");
    }
    compile_project(graph, inputs)
        .expect("imported inferred payloads materialize evidence and lower");
}

#[test]
fn refining_inference_holes_preserves_concrete_element_requirements() {
    for (element_type, expression) in [
        ("(Bool, A)", "[(n, n) | n <- 1..=3]"),
        (
            "{ fixed: Bool, value: A }",
            "[{ fixed: n, value: n } | n <- 1..=3]",
        ),
    ] {
        let source = format!("fn keep<A> values: Array<{element_type}> -> Array<{element_type}> = values\nlet invalid = keep {expression}\n");
        let diagnostics = compile_module(CompileInput::new(
            "invalid.ssrg",
            "fixture/invalid",
            &source,
        ))
        .expect_err("filling unknown generic fields must not erase concrete type mismatches");
        assert!(
            diagnostics
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == "SES-T0101"),
            "{diagnostics:?}"
        );
        assert!(diagnostics
            .diagnostics
            .iter()
            .all(|diagnostic| diagnostic.code != "SES-P0001"));
    }
}

#[test]
fn nested_calls_to_a_service_effect_parameter_check_in_polynomial_time() {
    let depth = 16;
    let calls = format!(
        "{}effects.succeed 1{}",
        "wrap (".repeat(depth),
        ")".repeat(depth)
    );
    let source = format!(
        r#"
import * as effects from "std/effect"
fn wrap action: Effect<{{ console: String }}, Never, Int> -> Effect<{{ console: String }}, Never, Int> = action
fn deep -> Effect<{{ console: String }}, Never, Int> = {calls}
"#
    );
    let started = std::time::Instant::now();
    let analysis = analyze_module(CompileInput::new("deep.ssrg", "fixture/deep", &source));
    assert!(
        analysis.diagnostics.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    assert!(
        started.elapsed() < std::time::Duration::from_secs(20),
        "checking {depth} nested calls took {:?}",
        started.elapsed()
    );
}

#[test]
fn chained_flat_maps_check_in_polynomial_time() {
    let depth = 16;
    for start in ["Just 1", "Nothing"] {
        let left = (0..depth)
            .map(|step| format!(" >>= (\\x{step} -> Just (x{step} + 1))"))
            .collect::<String>();
        let right = (0..depth)
            .map(|step| format!("{start} >>= \\x{step} -> "))
            .collect::<String>();
        let source = format!(
            "fn left -> Maybe<Int> = {start}{left}\nfn right -> Maybe<Int> = {right}Just 1\n"
        );
        let started = std::time::Instant::now();
        let analysis = analyze_module(CompileInput::new("chain.ssrg", "fixture/chain", &source));
        assert!(
            analysis.diagnostics.diagnostics.is_empty(),
            "{start}: {:?}",
            analysis.diagnostics
        );
        assert!(
            started.elapsed() < std::time::Duration::from_secs(20),
            "checking {depth} chained binds from {start} took {:?}",
            started.elapsed()
        );
    }
}

#[test]
fn flat_map_checks_an_annotated_lambda_after_an_unfixed_value() {
    for (body, code) in [("takesInt n", "SES-T0101"), ("Just (n + 1)", "SES-T0201")] {
        let source = format!(
            "fn takesInt n: Int -> Maybe<Int> = Just n\nfn bad -> Maybe<Int> = Nothing >>= \\n: String -> {body}\n"
        );
        let analysis = analyze_module(CompileInput::new("bad.ssrg", "fixture/bad", &source));
        assert!(
            analysis
                .diagnostics
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == code),
            "{body}: {:?}",
            analysis.diagnostics
        );
    }
}

#[test]
fn an_annotated_lambda_does_not_change_a_type_the_value_fixes() {
    for source in [
        "let bad = Right 1 >>= \\n: String -> Right n\n",
        "let bad = map (\\n: String -> n) (Just 1)\n",
        "let bad = [1] >>= \\n: String -> [n]\n",
        "let bad = (if True then Right 1 else Left \"y\") >>= \\n: String -> Right n\n",
        // `A` is the caller's type here, although `Left` leaves one open with
        // the same spelling.
        "fn bad<A> x: Either<String, A> -> Either<String, Int> = x >>= \\n: Int -> Right n\n",
        "fn bad<A> x: A -> Either<String, Int> = Right x >>= \\n: Int -> Right n\n",
    ] {
        let analysis = analyze_module(CompileInput::new("bad.ssrg", "fixture/bad", source));
        assert!(
            analysis
                .diagnostics
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == "SES-T0101"),
            "{source}: {:?}",
            analysis.diagnostics
        );
    }
}

/// `map` and `flatMap` declare `A` and `B` themselves, so a caller's parameter
/// of the same name must stay the caller's.
#[test]
fn an_annotation_may_name_any_type_parameter_of_the_caller() {
    for name in ["A", "B", "F", "M", "T"] {
        for source in [
            format!("fn f<{name}> x: {name} -> Either<String, {name}> = Left \"x\" >>= \\n: {name} -> Right n\n"),
            format!("fn f<E, {name}> x: E -> y: {name} -> Either<String, E> = Left \"x\" >>= \\n: {name} -> Right x\n"),
            format!("fn f<{name}> x: {name} -> Maybe<{name}> = map (\\n: Maybe<{name}> -> x) (Just Nothing)\n"),
            format!("fn f<{name}> x: {name} -> Array<{name}> = [] >>= \\n: {name} -> [n]\n"),
        ] {
            let analysis = analyze_module(CompileInput::new("f.ssrg", "fixture/f", &source));
            assert!(
                analysis.diagnostics.diagnostics.is_empty(),
                "{source}: {:?}",
                analysis.diagnostics
            );
        }
        let source = format!(
            "fn bad<{name}, C> y: C -> Either<String, {name}> = Right y >>= \\n: {name} -> Right n\n"
        );
        let analysis = analyze_module(CompileInput::new("bad.ssrg", "fixture/bad", &source));
        assert!(
            analysis
                .diagnostics
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == "SES-T0101"),
            "{source}: {:?}",
            analysis.diagnostics
        );
    }
}

/// A value must not be typed again at every level of nesting.
#[test]
fn nested_annotated_flat_maps_check_in_polynomial_time() {
    let nested = (0..10).fold("\"x\"".to_owned(), |value, index| {
        format!("(Left {value} >>= \\n{index}: Int -> Right (n{index} + 1))")
    });
    let source = format!("fn one<A> x: A -> Int = 1\nlet count = one {nested}\n");
    let started = std::time::Instant::now();
    let analysis = analyze_module(CompileInput::new("deep.ssrg", "fixture/deep", &source));
    assert!(
        analysis.diagnostics.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    assert!(started.elapsed() < std::time::Duration::from_secs(20));
}

#[test]
fn an_issue_inside_a_flat_map_operand_counts_its_own_arguments() {
    let source = "let bad = Right 1 >>= \\n: String -> Right n\n";
    let analysis = analyze_module(CompileInput::new("bad.ssrg", "fixture/bad", source));
    let text = format!("{:?}", analysis.diagnostics);
    assert!(
        text.contains("argument 1 expected String, received Int"),
        "{text}"
    );
}
