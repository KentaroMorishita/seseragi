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
            [("SES-T0201".to_owned(), value.to_owned())],
            "{value}"
        );
    }
    assert_eq!(errors("String", "`${y > 1}`"), []);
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
