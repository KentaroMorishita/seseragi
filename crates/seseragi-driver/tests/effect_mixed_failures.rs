//! Two failures other than `Never` are an error wherever an Effect is built
//! (spec 5.6), also where the context leaves the failure open.

use seseragi_driver::{compile_module, CompileInput};

const HELPERS: &str = "\
import * as effects from \"std/effect\"
alias Reason = String
effect fn text -> Int fails String = effects.fail \"text\"
effect fn reason -> Int fails Reason = effects.fail \"reason\"
effect fn plain -> Int = succeed 1
effect fn loud -> Int with Console fails ConsoleError = println \"loud\" |> map (\\_ -> 1)
fn same<R, E, A> x: Effect<R, E, A> -> y: Effect<R, E, A> -> Effect<R, E, A> = y
";

fn diagnostics(action: &str) -> Vec<String> {
    let source = format!(
        "{HELPERS}pub effect fn main = do {{\n  _ <- effects.attempt ({action})\n  println \"end\"\n}}\n"
    );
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
