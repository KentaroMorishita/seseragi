//! A `let` value with a part that nothing fixes yet, such as `[Nothing]`, has a
//! type scheme whatever expression gives it, as spec 2.5 says. Each use takes
//! its own type, and the names of type parameters do not matter.

use seseragi_driver::{analyze_module, CompileInput};

fn diagnostics(source: &str) -> Vec<String> {
    analyze_module(CompileInput::new("main.ssrg", "fixture/let", source))
        .diagnostics
        .diagnostics
        .iter()
        .map(|diagnostic| format!("{diagnostic:?}"))
        .collect()
}

/// The type that an editor shows for the name at the last `name` in `source`.
fn shown_type(source: &str, name: &str) -> String {
    let analysis = analyze_module(CompileInput::new("main.ssrg", "fixture/shared", source));
    assert_eq!(analysis.diagnostics.diagnostics, Vec::new(), "{source}");
    let symbol = analysis
        .symbol_at(source.rfind(name).expect("the name is in the source"))
        .expect("the name has a symbol");
    symbol.type_name.clone().expect("the name has a type")
}

#[test]
fn a_let_value_with_an_open_part_fits_each_use_under_any_name() {
    let values = [
        ("Cell { v: Nothing, n: 3 }", "Cell<#>"),
        ("Cell { ...Cell { v: Nothing, n: 3 }, n: 4 }", "Cell<#>"),
        ("Cell { v: Nothing, n: 3 }.v", "Maybe<#>"),
        ("[Nothing]", "Array<Maybe<#>>"),
        ("`[Nothing]", "List<Maybe<#>>"),
        ("[Nothing | z <- [1, 2]]", "Array<Maybe<#>>"),
        ("if 1 == 1 then Nothing else Nothing", "Maybe<#>"),
        (
            "match 1 {\n    1 -> [Nothing]\n    _ -> []\n  }",
            "Array<Maybe<#>>",
        ),
        ("{\n    let (k, _) = (1, 2)\n    Nothing\n  }", "Maybe<#>"),
        ("do {\n    z <- Just 1\n    Nothing\n  }", "Maybe<#>"),
    ];
    for (value, type_ref) in values {
        for parameter in ["A", "B"] {
            let of = |argument: &str| type_ref.replace('#', argument);
            let source = format!(
                "struct Cell<A> {{ v: Maybe<A>, n: Int }}\n\
                 fn f<{parameter}> u: Unit -> ({}, {}) = {{\n  let c = {value}\n  (c, c)\n}}\n\
                 pub effect fn main = do {{\n  let r: ({}, {}) = f ()\n  println \"ok\"\n}}\n",
                of(parameter),
                of("Int"),
                of("String"),
                of("Int"),
            );
            assert_eq!(diagnostics(&source), Vec::<String>::new(), "{source}");
        }
    }
}

#[test]
fn branches_that_leave_different_parts_open_agree() {
    let source = "fn f<B> first: Bool -> Maybe<B> = {\n  let c = [Nothing]\n  \
                  let d = match c {\n    [q] -> q\n    _ -> Nothing\n  }\n  \
                  let e = if first then d else Nothing\n  e\n}\n\
                  pub effect fn main = do {\n  let r: Maybe<Int> = f True\n  println \"ok\"\n}\n";
    assert_eq!(diagnostics(source), Vec::<String>::new());
}

#[test]
fn a_let_value_with_a_problem_reports_it_once() {
    let source = "pub effect fn main = do {\n  let e = match 1 {\n    1 -> [Nothing]\n    \
                  _ -> [2, \"z\"]\n  }\n  println \"ok\"\n}\n";
    assert_eq!(diagnostics(source).len(), 1, "{:?}", diagnostics(source));
}

#[test]
fn a_reader_never_sees_the_names_that_keep_open_parts_apart() {
    let source = "fn f<A> x: A -> Int = {\n  let c = Nothing\n  let d = [Nothing]\n  1\n}\n\
                  pub effect fn main = println (show (f 1))\n";
    assert_eq!(
        shown_type(&source.replace("  1\n", "  let e = c\n  1\n"), "c\n"),
        "Maybe<A>"
    );
    assert_eq!(
        shown_type(&source.replace("  1\n", "  let e = d\n  1\n"), "d\n"),
        "Array<Maybe<A>>"
    );
    // The types of the expressions in the source, as an editor shows them.
    let analysis = analyze_module(CompileInput::new("main.ssrg", "fixture/let", source));
    let serialized = serde_json::to_string(&analysis).expect("the analysis serializes");
    let made_up = |prefix: &str| {
        serialized
            .match_indices(prefix)
            .any(|(at, _)| serialized.as_bytes()[at + prefix.len()].is_ascii_digit())
    };
    assert!(!made_up("Open") && !made_up("Let"), "{serialized}");
    let wrong = "fn f<A> x: A -> Maybe<A> = [Nothing]\npub effect fn main = println \"ok\"\n";
    let found = diagnostics(wrong);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(!found[0].contains("Open"), "{found:?}");
}
