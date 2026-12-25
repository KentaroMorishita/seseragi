//! A top-level value that is read before it is initialized, inside a function
//! that a standard function calls at once.
use seseragi_driver::{analyze_module, CompileInput};

fn codes(source: &str) -> Vec<String> {
    analyze_module(CompileInput::new("main.ssrg", "fixture/order", source))
        .diagnostics
        .diagnostics
        .iter()
        .map(|diagnostic| {
            format!(
                "{} {}",
                diagnostic.code,
                &source[diagnostic.primary.start..diagnostic.primary.end]
            )
        })
        .collect()
}

fn program(imports: &str, early: &str) -> String {
    format!("{imports}\nlet early = {early}\nlet later = 41\n")
}

#[test]
fn a_function_that_runs_at_once_cannot_read_a_later_value() {
    for (imports, early, call) in [
        ("", "[1] |> map (\\x: Int -> x + later)", "map"),
        ("", "Just 1 |> map (\\x: Int -> x + later)", "map"),
        ("", "any (\\x: Int -> x == later) [1]", "any"),
        ("", "all (\\x: Int -> x == later) [1]", "all"),
        ("", "flip (\\a: Int -> \\b: Int -> a + later) 1 2", "flip"),
        (
            "",
            "compose (\\a: Int -> a + later) (\\b: Int -> b) 1",
            "compose",
        ),
        ("", "(\\x: Int -> x + later) <$> [1]", "<$>"),
        ("", "Just 1 >>= (\\x: Int -> Just (x + later))", ">>="),
        ("", "[\\x: Int -> x + later] <*> [1]", "<*>"),
        ("", "Just (\\x: Int -> x + later) <*> Just 1", "<*>"),
        (
            "",
            "traverse (\\x: Int -> succeed (x + later)) [1]",
            "traverse",
        ),
        (
            "",
            "reduce 0 (\\a: Int -> \\x: Int -> a + x + later) [1]",
            "reduce",
        ),
        (
            "import * as arrays from \"std/array\"",
            "arrays.filter (\\x: Int -> x > later) [1]",
            "arrays.filter",
        ),
        (
            "import { zipWith } from \"std/list\"",
            "zipWith (\\x: Int -> \\y: Int -> x + y + later) `[1] `[2]",
            "zipWith",
        ),
        (
            "import * as eithers from \"std/either\"",
            "eithers.fold (\\x: Int -> x) (\\x: Int -> x + later) (Right 1)",
            "eithers.fold",
        ),
        // Whether the call reaches the function does not matter, as for the
        // branches of `if`.
        ("", "Nothing |> map (\\x: Int -> x + later)", "map"),
    ] {
        assert_eq!(
            codes(&program(imports, early)),
            [format!("SES-N0201 {call}")],
            "{early}"
        );
    }
}

#[test]
fn a_function_inside_a_called_function_counts_too() {
    let source = "fn add x: Int -> Int = x + later\n\
                  fn all values: Array<Int> -> Array<Int> = values |> map add\n\
                  let early = all [1]\n\
                  let later = 41\n";
    assert_eq!(codes(source), ["SES-N0201 all"]);
}

#[test]
fn a_function_that_runs_later_may_read_a_later_value() {
    for (imports, early) in [
        (
            "",
            "succeed 1 |> flatMap (\\x: Int -> println $ show (x + later))",
        ),
        ("", "succeed 1 |> map (\\x: Int -> x + later)"),
        ("", "succeed 1 >>= (\\x: Int -> succeed (x + later))"),
        ("", "[1] |> map (\\x: Int -> \\y: Int -> x + y + later)"),
        ("", "map (\\x: Int -> x + later)"),
        (
            "",
            "\\values: Array<Int> -> values |> map (\\x: Int -> x + later)",
        ),
        (
            "import * as streams from \"std/stream\"",
            "streams.fromArray [1] |> streams.map (\\x: Int -> x + later)",
        ),
    ] {
        let found = codes(&program(imports, early));
        assert!(
            !found.iter().any(|code| code.starts_with("SES-N0201")),
            "{early}: {found:?}"
        );
    }
}
