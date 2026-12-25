//! A name bound by `y <- Nothing` has no type of its own. These check the
//! errors of its uses other than a plain comparison;
//! `examples/spec/fixtures/rust-backend/unfixed-bind-uses` runs the accepted
//! forms on both targets.
use seseragi_driver::{analyze_module, CompileInput};

/// The code of each error and the source it points at.
fn errors(result: &str, value: &str) -> Vec<(String, String)> {
    let source = format!("let a: Maybe<{result}> = do {{\n  y <- Nothing\n  pure ({value})\n}}\n");
    source_errors(&source)
}

fn source_errors(source: &str) -> Vec<(String, String)> {
    analyze_module(CompileInput::new("unfixed.ssrg", "fixture/unfixed", source))
        .diagnostics
        .diagnostics
        .iter()
        .map(|diagnostic| {
            (
                diagnostic.code.clone(),
                source[diagnostic.primary.start..diagnostic.primary.end].to_owned(),
            )
        })
        .collect()
}

/// `${y}` needs the same instance as `show y`.
#[test]
fn a_template_cannot_show_a_value_without_a_type() {
    for value in ["y", "(y, 1)", "Just y", "y + 1"] {
        assert_eq!(
            errors("String", &format!("`${{{value}}}`")),
            [("SES-T0101".to_owned(), value.to_owned())],
            "{value}"
        );
    }
    assert_eq!(errors("String", "`${y > 1}`"), []);
}

/// No type of `y` lets the sum be what the place needs.
#[test]
fn a_sum_that_cannot_have_the_expected_type_is_an_error() {
    for (value, operator) in [
        ("y + 1 == \"a\"", "+"),
        ("1 + y == \"a\"", "+"),
        ("(y + 1) * 2 == \"a\"", "*"),
        ("Just (y + 1) == Just \"a\"", "+"),
        // `Float` has no `Eq`, whatever the sum is.
        ("y + 1 == 2.5", "=="),
    ] {
        assert_eq!(
            errors("Bool", value),
            [("SES-T0201".to_owned(), operator.to_owned())],
            "{value}"
        );
    }
    assert_eq!(
        source_errors("let a: Maybe<Bool> = do {\n  let w = nope\n  pure (w + 1 == \"a\")\n}\n"),
        [("SES-N0001".to_owned(), "nope".to_owned())]
    );
}

#[test]
fn an_unknown_name_is_the_only_error_of_its_template() {
    for value in ["nope", "(nope)", "nope + 1", "[nope]", "(nope, 1)"] {
        assert_eq!(
            errors("String", &format!("`${{{value}}}`")),
            [("SES-N0001".to_owned(), "nope".to_owned())],
            "{value}"
        );
    }
}

/// A name whose definition has an error has no type either, but that error is
/// the one to fix.
#[test]
fn an_error_in_a_definition_is_the_only_error_of_its_template() {
    for body in [
        "let t = total \"400\" 2\nlet a: String = `${t}`\n",
        "let t = total \"400\" 2\nlet a: String = `${(t, 1)} ${t + 1}`\n",
        "let a: String = {\n  let t = total \"400\" 2\n  `${t}`\n}\n",
        "let a: Maybe<String> = do {\n  let t = total \"400\" 2\n  pure `${t}`\n}\n",
        "pub effect fn main = do {\n  let t = total \"400\" 2\n  println `${t}`\n}\n",
    ] {
        let source = format!("fn total price: Int -> count: Int -> Int = price * count\n{body}");
        let errors = source_errors(&source);
        assert_eq!(
            errors,
            [("SES-T0101".to_owned(), "\"400\"".to_owned())],
            "{source}"
        );
    }
}

/// The error that a template reports for an unknown type gives way to every
/// other error of the function, wherever it is.
#[test]
fn a_template_does_not_hide_another_error() {
    let call = ("SES-T0101".to_owned(), "\"x\"".to_owned());
    for template in ["`${t}`", "`${(t, 1)}`", "id `${t}`", "[`${t}`]"] {
        for rest in [
            "let s = @\n  f \"x\"",
            "let s = @\n  let u = f \"x\"\n  u",
            "let u = f \"x\"\n  let s = @\n  u",
        ] {
            let body = rest.replace('@', template);
            let source = format!(
                "fn f n: Int -> Int = n\nfn id s: String -> String = s\nfn g n: Int -> Int = {{\n  let t = nope\n  {body}\n}}\n"
            );
            assert_eq!(
                source_errors(&source),
                [("SES-N0001".to_owned(), "nope".to_owned()), call.clone()],
                "{source}"
            );
        }
    }
    let source = "fn f n: Int -> Int = n\nlet a: Maybe<Int> = do {\n  y <- Nothing\n  let s = `${y}`\n  pure (f \"x\")\n}\n";
    assert_eq!(source_errors(source), [call]);
}

/// A template is a `String` even when it shows a value without a type, so the
/// expression around it has no mismatch of its own.
#[test]
fn a_template_with_an_error_is_still_a_string() {
    for (definition, shown, error) in [
        ("y <- Nothing", "y", ("SES-T0101", "y")),
        ("let t = nope", "t", ("SES-N0001", "nope")),
        ("let t = 1", "nope", ("SES-N0001", "nope")),
    ] {
        for value in [
            "@ == \"a\"",
            "\"a\" < @",
            "[@] == [\"b\"]",
            "(@, 1) == (\"b\", 1)",
            "Just @ == Just \"b\"",
            "if @ == \"a\" then True else False",
            "@ + \"b\" == \"a\"",
        ] {
            let value = value.replace('@', &format!("`${{{shown}}}`"));
            let source =
                format!("let a: Maybe<Bool> = do {{\n  {definition}\n  pure ({value})\n}}\n");
            assert_eq!(
                source_errors(&source),
                [(error.0.to_owned(), error.1.to_owned())],
                "{source}"
            );
        }
    }
}

/// A call error inside a template goes before the mismatch around it.
#[test]
fn a_call_error_inside_a_template_comes_first() {
    let source = "fn f n: Int -> Int = n\nlet a: Int = f `${f \"x\"}`\n";
    assert_eq!(
        source_errors(source),
        [("SES-T0101".to_owned(), "\"x\"".to_owned())]
    );
}

/// A template reports its error from anywhere in an expression.
#[test]
fn a_template_inside_an_expression_reports_its_error() {
    for value in [
        "id `${y}`",
        "`<${`${y}`}>`",
        "if True then `${y}` else \"a\"",
        "(match 1 { 1 -> `${y}`\n _ -> \"a\" })",
        "{\n    let s = `${y}`\n    s\n  }",
        "`${y}` + \"a\"",
        "(\\x: Int -> `${y}`) 1",
    ] {
        let source = format!(
            "fn id s: String -> String = s\nlet a: Maybe<String> = do {{\n  y <- Nothing\n  pure ({value})\n}}\n"
        );
        assert_eq!(
            source_errors(&source),
            [("SES-T0101".to_owned(), "y".to_owned())],
            "{source}"
        );
    }
}

/// An operand is typed again once its type is known, but the comparisons
/// inside it are not. The depths stay within the parser's nesting limit.
#[test]
fn nested_conditions_check_in_polynomial_time() {
    for (step, depth) in [
        ("(if @ > 1 then y else y)", 14),
        ("(if (@, y) == (1, 2) then y else y)", 9),
        ("(match y {\n 1 when @ > 1 -> y\n _ -> y\n })", 9),
    ] {
        let nested = (0..depth).fold("y".to_owned(), |value, _| step.replace('@', &value));
        let started = std::time::Instant::now();
        assert_eq!(errors("Bool", &format!("{nested} == 1")), [], "{step}");
        assert!(
            started.elapsed() < std::time::Duration::from_secs(10),
            "{step}"
        );
    }
}
