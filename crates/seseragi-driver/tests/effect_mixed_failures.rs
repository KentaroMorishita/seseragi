//! Two failures other than `Never` are an error wherever an Effect is built
//! (spec 5.6), also where the context leaves the failure open.

use seseragi_driver::{compile_module, CompileInput};

const HELPERS: &str = "\
import * as effects from \"std/effect\"
alias Reason = String
struct Bad { n: Int }
type Problem = | Problem
effect fn text -> Int fails String = effects.fail \"text\"
effect fn reason -> Int fails Reason = effects.fail \"reason\"
effect fn bad -> Int fails Bad = effects.fail (Bad { n: 1 })
effect fn problem -> Int fails Problem = effects.fail Problem
effect fn maybe -> Int fails Maybe<Int> = effects.fail (Just 1)
effect fn plain -> Int = succeed 1
effect fn loud -> Int with Console fails ConsoleError = println \"loud\" |> map (\\_ -> 1)
fn same<R, E, A> x: Effect<R, E, A> -> y: Effect<R, E, A> -> Effect<R, E, A> = y
";

fn diagnostics(action: &str) -> Vec<String> {
    diagnostics_of(&format!("_ <- effects.attempt ({action})"))
}

fn diagnostics_of(statement: &str) -> Vec<String> {
    let source =
        format!("{HELPERS}pub effect fn main = do {{\n  {statement}\n  println \"end\"\n}}\n");
    let input = CompileInput::new("main.ssrg", "fixture/mixed-failures", &source);
    match compile_module(input) {
        Ok(_) => Vec::new(),
        Err(errors) => errors
            .diagnostics
            .into_iter()
            .map(|diagnostic| {
                let primary = &source[diagnostic.primary.start..diagnostic.primary.end];
                format!("{} {primary}", diagnostic.code)
            })
            .collect(),
    }
}

#[test]
fn two_failures_do_not_join_in_an_open_context() {
    for (action, primary) in [
        ("flatMap (\\_ -> loud ()) (text ())", "(text ())"),
        ("text () >>= \\_ -> loud ()", "text ()"),
        ("same (loud ()) (text ())", "(text ())"),
        ("do {\n    _ <- loud ()\n    text ()\n  }", "text ()"),
        (
            "do {\n    text ()\n    loud ()\n    succeed 1\n  }",
            "loud ()",
        ),
        (
            "flatMap (\\_ -> do {\n    loud ()\n    text ()\n  }) (plain ())",
            "text ()",
        ),
    ] {
        assert_eq!(
            diagnostics(action),
            [format!("SES-T0101 {primary}")],
            "{action}"
        );
    }
}

#[test]
fn two_failures_do_not_join_without_a_context() {
    for (value, primary) in [
        ("flatMap (\\_ -> text ()) (bad ())", "(bad ())"),
        ("flatMap (\\_ -> bad ()) (text ())", "(text ())"),
        ("flatMap (\\_ -> text ()) (problem ())", "(problem ())"),
        ("flatMap (\\_ -> text ()) (maybe ())", "(maybe ())"),
        ("bad () >>= \\_ -> text ()", "bad ()"),
        ("same (bad ()) (text ())", "(text ())"),
    ] {
        assert_eq!(
            diagnostics_of(&format!("let saved = {value}")),
            [format!("SES-T0101 {primary}")],
            "{value}"
        );
    }
    for value in [
        "flatMap (\\_ -> plain ()) (bad ())",
        "flatMap (\\_ -> bad ()) (plain ())",
        "bad () >>= \\_ -> bad ()",
    ] {
        let found = diagnostics_of(&format!("let saved = {value}"));
        assert!(found.is_empty(), "{value}\n{found:#?}");
    }
}

#[test]
fn one_failure_joins_effects_that_never_fail() {
    for action in [
        "flatMap (\\_ -> plain ()) (text ())",
        "plain () >>= \\_ -> text ()",
        "do {\n    plain ()\n    _ <- text ()\n    reason ()\n  }",
        "do {\n    _ <- loud () |> effects.mapError show\n    text ()\n  }",
        "do {\n    _ <- text ()\n    effects.fail \"again\"\n  }",
        "same (effects.fail \"first\") (text ())",
    ] {
        assert!(
            diagnostics(action).is_empty(),
            "{action}\n{:#?}",
            diagnostics(action)
        );
    }
}

#[test]
fn a_callback_takes_its_parameter_from_a_failure() {
    for action in [
        "(\\_ -> 1) <$> effects.fail \"f\"",
        "map (\\_ -> 1) (effects.fail \"f\")",
        "flatMap (\\_ -> plain ()) (effects.fail \"f\")",
        "do {\n    text ()\n    (\\_ -> 1) <$> effects.fail \"f\"\n  }",
    ] {
        assert!(
            diagnostics(action).is_empty(),
            "{action}\n{:#?}",
            diagnostics(action)
        );
    }
}

/// The success type that a `fail` takes from the other arguments does not hide
/// a failure, or a success type, that differs.
#[test]
fn a_failure_typed_by_its_siblings_keeps_their_errors() {
    for (action, primary) in [
        (
            "same ((\\x -> x) <$> text ()) (effects.fail (Bad { n: 1 }))",
            "(effects.fail (Bad { n: 1 }))",
        ),
        (
            "same ((\\x -> x) <$> loud ()) (effects.fail \"f\")",
            "(effects.fail \"f\")",
        ),
        (
            "flatMap (\\n: Int -> bad ()) (effects.fail \"f\")",
            "(effects.fail \"f\")",
        ),
        (
            "same ((\\x -> x) <$> plain ()) (map (\\_ -> \"s\") (effects.fail \"f\"))",
            "\"s\"",
        ),
        (
            "effects.recover (\\error -> match error { \"f\" -> succeed 1\n _ -> succeed \"s\" }) (effects.fail \"f\")",
            "succeed \"s\"",
        ),
        (
            "effects.recover (\\error -> match error { \"f\" -> effects.fail 1\n \"g\" -> succeed 2\n _ -> effects.fail \"s\" }) (effects.fail \"f\")",
            "effects.fail \"s\"",
        ),
    ] {
        assert_eq!(
            diagnostics(action),
            [format!("SES-T0101 {primary}")],
            "{action}"
        );
    }
}
