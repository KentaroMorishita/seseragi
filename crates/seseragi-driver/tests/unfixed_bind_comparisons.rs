//! A name bound by `y <- Nothing` has no type of its own, and a comparison
//! takes one from the other operand. These check the errors;
//! `examples/spec/fixtures/rust-backend/unfixed-bind-comparisons` runs the
//! accepted forms on both targets.
use seseragi_driver::{analyze_module, CompileInput};

/// The code of each error and the source it points at.
fn errors(comparison: &str) -> Vec<(String, String)> {
    let source = format!(
        "struct Q {{ v: Int }}\n\
         let a: Maybe<Bool> = do {{\n  y <- Nothing\n  pure ({comparison})\n}}\n"
    );
    analyze_module(CompileInput::new(
        "unfixed.ssrg",
        "fixture/unfixed",
        &source,
    ))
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

#[test]
fn a_comparison_that_fixes_no_type_points_at_the_open_operand() {
    for operator in [">", ">=", "<", "<=", "==", "!="] {
        for (left, right) in [("y", "y"), ("y", "Nothing"), ("Just y", "Nothing")] {
            // No type gives `Maybe` an order.
            let unordered = !matches!(operator, "==" | "!=") && right == "Nothing";
            let expected = if unordered {
                ("SES-T0201".to_owned(), operator.to_owned())
            } else {
                ("SES-T0101".to_owned(), left.to_owned())
            };
            assert_eq!(
                errors(&format!("{left} {operator} {right}")),
                [expected],
                "{left} {operator} {right}"
            );
        }
    }
}

#[test]
fn the_type_from_the_other_operand_needs_an_instance() {
    for (comparison, operator) in [
        ("Q { v: 1 } > y", ">"),
        ("y == Q { v: 1 }", "=="),
        ("1.5 < y", "<"),
    ] {
        assert_eq!(
            errors(comparison),
            [("SES-T0201".to_owned(), operator.to_owned())],
            "{comparison}"
        );
    }
}

#[test]
fn an_unknown_name_is_the_only_error_of_its_comparison() {
    for (comparison, names) in [
        ("nope > 1", 1),
        ("1 == nope", 1),
        ("y > nope", 1),
        ("nope > nope", 2),
    ] {
        assert_eq!(
            errors(comparison),
            vec![("SES-N0001".to_owned(), "nope".to_owned()); names],
            "{comparison}"
        );
    }
}

/// An operand must not be typed again at every level of nesting.
#[test]
fn nested_comparisons_check_in_polynomial_time() {
    for inner in ["(1 > \"a\")", "(y > 1)", "(y > y)"] {
        let nested = (0..24).fold(inner.to_owned(), |value, _| format!("({value} == True)"));
        let started = std::time::Instant::now();
        errors(&nested);
        assert!(
            started.elapsed() < std::time::Duration::from_secs(20),
            "{inner}"
        );
    }
}
