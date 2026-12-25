use crate::typed::{PureCallIssue, PureFunctionAnalysis};
use seseragi_syntax::{ByteRange, Diagnostic, DiagnosticSeverity, RelatedDiagnostic};

use super::{
    type_difference::type_difference,
    type_labels::{type_label, type_label_pair, TypeScope},
};

pub(super) fn collect_pure_function_diagnostics(
    analysis: &PureFunctionAnalysis,
    span: seseragi_syntax::ByteSpan,
    scope: &TypeScope,
    diagnostics: &mut Vec<Diagnostic>,
) {
    if let Some(issue) = &analysis.pure_call_issue {
        diagnostics.push(call_diagnostic(issue.clone(), span, scope));
    }
}

pub(super) fn call_diagnostic(
    issue: PureCallIssue,
    function_span: seseragi_syntax::ByteSpan,
    scope: &TypeScope,
) -> Diagnostic {
    let inference_conflict = super::inference::call_conflict(&issue, scope);
    let undetermined = has_undetermined_type(&issue, scope);
    let unexpected_lambda = matches!(
        issue,
        PureCallIssue::LambdaParameterTypeUnresolved {
            expected: false,
            ..
        }
    );
    let missing_constraint = match &issue {
        PureCallIssue::MissingInstance {
            constraint, scoped, ..
        } => Some((constraint.clone(), scoped.clone())),
        _ => None,
    };
    let (code, message_key, primary, related_message, type_difference) = match issue {
        PureCallIssue::LocalEffect { issue, function } => {
            return super::effect::diagnostic_from_issue(*issue, function, scope)
        }
        PureCallIssue::PolymorphicRecursion { callee } => (
            "SES-T0101",
            "rec.polymorphic-call",
            callee,
            "recursive group members must use one monomorphic type within the group".to_owned(),
            None,
        ),
        PureCallIssue::InvalidExpression { expression } => (
            "SES-T0101",
            "expression.invalid",
            expression,
            "the expression could not be resolved to a typed language construct".to_owned(),
            None,
        ),
        PureCallIssue::Arity {
            callee,
            expected,
            actual,
        } => (
            "SES-T0101",
            "call.arity-mismatch",
            callee,
            format!(
                "expected {} {}, received {actual}",
                expected,
                argument_word(expected)
            ),
            None,
        ),
        PureCallIssue::TypeArgumentArity {
            callee,
            expected,
            actual,
        } => (
            "SES-T0101",
            "call.type-argument-arity-mismatch",
            callee,
            format!(
                "expected {} type {}, received {actual}",
                expected,
                argument_word(expected)
            ),
            None,
        ),
        PureCallIssue::ArgumentType {
            argument,
            index,
            expected,
            actual,
            ..
        } => {
            let difference = type_difference(&expected, &actual, scope);
            let (expected, actual) = type_label_pair(&expected, &actual, scope);
            (
                "SES-T0101",
                "call.argument-type-mismatch",
                argument,
                format!("argument {} expected {expected}, received {actual}", index + 1),
                difference,
            )
        }
        PureCallIssue::UnaryOperandType {
            operand,
            operator,
            expected,
            actual,
            ..
        } => {
            let difference = (expected.len() == 1)
                .then(|| type_difference(&expected[0], &actual, scope))
                .flatten();
            (
                "SES-T0101",
                "unary.operand-type-mismatch",
                operand,
                format!(
                    "unary `{operator}` expects {}, received {}",
                    expected
                        .iter()
                        .map(type_label)
                        .collect::<Vec<_>>()
                        .join(" or "),
                    type_label(&actual)
                ),
                difference,
            )
        }
        PureCallIssue::MissingInstance {
            callee, constraint, ..
        } => (
            "SES-T0201",
            "instance.missing",
            callee,
            float_comparison_label(&constraint).unwrap_or_else(|| {
                format!(
                    "no {} instance matches the inferred call arguments",
                    constraint_label(&constraint)
                )
            }),
            None,
        ),
        PureCallIssue::TraitMethodAmbiguous { callee } => (
            "SES-T0202",
            "trait.method-ambiguous",
            callee,
            "multiple trait methods remain valid after type and instance selection".to_owned(),
            None,
        ),
        PureCallIssue::TraitMethodNoMatch { callee } => (
            "SES-T0101",
            "trait.method-no-match",
            callee,
            "no same-named trait method accepts the inferred call arguments".to_owned(),
            None,
        ),
        PureCallIssue::LambdaParameterTypeUnresolved { parameter, .. } => (
            "SES-T0101",
            "lambda.parameter-type-unresolved",
            parameter,
            "add a parameter type annotation or use the lambda where a function type is expected"
                .to_owned(),
            None,
        ),
        PureCallIssue::ForeignGenericCodecRequired { callee } => (
            "SES-F0102", "foreign.generic-codec-policy-required", callee,
            "generic foreign values require concrete supported ABI codec evidence; unresolved, higher-rank or structural forwarding needs an explicit codec boundary".to_owned(), None,
        ),
        PureCallIssue::CallableTypeUnresolved { callee } => (
            "SES-T0101",
            "call.value-type-unresolved",
            callee,
            "this generic callable needs a contextual function type or explicit type arguments"
                .to_owned(),
            None,
        ),
        PureCallIssue::AmbiguousTypeArguments { call } => (
            "SES-T0101",
            "call.type-arguments-unresolved",
            call,
            "add explicit type arguments or a type annotation that fixes the result type"
                .to_owned(),
            None,
        ),
        PureCallIssue::LambdaParameterTypeMismatch {
            parameter,
            expected,
            actual,
            ..
        } => mismatch(
            "lambda.parameter-type-mismatch",
            parameter,
            |expected, actual| format!("lambda context expects {expected}, annotation declares {actual}"),
            &expected,
            &actual,
            scope,
        ),
        PureCallIssue::LambdaBodyTypeMismatch {
            body,
            expected,
            actual,
            ..
        } => mismatch(
            "lambda.body-type-mismatch",
            body,
            |expected, actual| format!("lambda context expects {expected}, body produces {actual}"),
            &expected,
            &actual,
            scope,
        ),
        PureCallIssue::LocalBindingTypeMismatch {
            binding,
            expected,
            actual,
            ..
        } => mismatch(
            "let.type-mismatch",
            binding,
            |expected, actual| format!("local binding declares {expected}, value produces {actual}"),
            &expected,
            &actual,
            scope,
        ),
        PureCallIssue::LocalFunctionBodyTypeMismatch {
            body,
            expected,
            actual,
            ..
        } => mismatch(
            "function.return-type-mismatch",
            body,
            |expected, actual| format!("local function declares {expected}, body produces {actual}"),
            &expected,
            &actual,
            scope,
        ),
        PureCallIssue::EffectfulForBodyNotEffect { body, actual } => (
            "SES-T0101",
            "for.body-not-effect",
            body,
            format!(
                "effectful for expects an Effect body, received {}",
                type_label(&actual)
            ),
            None,
        ),
        PureCallIssue::EffectfulForBodyNotUnit { body, actual } => (
            "SES-T0101",
            "for.body-not-unit",
            body,
            format!(
                "effectful for expects a Unit-producing body, received {}",
                type_label(&actual)
            ),
            None,
        ),
        PureCallIssue::EffectfulForRefutablePattern { pattern } => (
            "SES-T0101",
            "for.refutable-pattern",
            pattern,
            "effectful for requires an irrefutable binding pattern".to_owned(),
            None,
        ),
        PureCallIssue::RefutableBindingPattern { pattern, surface } => (
            "SES-T0101",
            "binding.refutable-pattern",
            pattern,
            format!("{surface} requires an irrefutable binding pattern"),
            None,
        ),
    };
    if undetermined {
        scope.undetermined.note(primary, message_key);
        if unexpected_lambda {
            scope.undetermined.note_unexpected_lambda(primary);
        }
    } else if let Some((constraint, scoped)) = missing_constraint {
        scope
            .undetermined
            .note_missing_instance(primary, message_key, constraint, scoped);
    }
    Diagnostic {
        type_difference,
        inference_conflict,
        id: String::new(),
        code: code.to_owned(),
        severity: DiagnosticSeverity::Error,
        message_key: message_key.to_owned(),
        primary: ByteRange {
            start: primary.start,
            end: primary.end,
        },
        related: vec![RelatedDiagnostic {
            source: None,
            message: related_message,
            primary: ByteRange {
                start: function_span.start,
                end: function_span.end,
            },
        }],
        fixes: Vec::new(),
    }
}

/// Whether `issue` fails only where inference could not determine a type.
/// Such an error may follow from another one.
fn has_undetermined_type(issue: &PureCallIssue, scope: &TypeScope) -> bool {
    let undetermined = &scope.undetermined;
    match issue {
        PureCallIssue::MissingInstance {
            callee,
            constraint,
            unfixed_arguments,
            ..
        } => {
            *unfixed_arguments
                || crate::prelude::selecting_arguments(constraint)
                    .iter()
                    .any(|argument| undetermined.contains(argument, *callee))
        }
        PureCallIssue::AmbiguousTypeArguments { .. }
        | PureCallIssue::CallableTypeUnresolved { .. }
        | PureCallIssue::LambdaParameterTypeUnresolved { .. }
        | PureCallIssue::InvalidExpression { .. } => true,
        PureCallIssue::UnaryOperandType {
            operand: at,
            actual,
            ..
        }
        | PureCallIssue::EffectfulForBodyNotEffect { body: at, actual }
        | PureCallIssue::EffectfulForBodyNotUnit { body: at, actual } => {
            undetermined.is(actual, *at)
        }
        PureCallIssue::ArgumentType {
            argument: at,
            expected,
            actual,
            ..
        }
        | PureCallIssue::LambdaParameterTypeMismatch {
            parameter: at,
            expected,
            actual,
            ..
        }
        | PureCallIssue::LambdaBodyTypeMismatch {
            body: at,
            expected,
            actual,
            ..
        }
        | PureCallIssue::LocalBindingTypeMismatch {
            binding: at,
            expected,
            actual,
            ..
        }
        | PureCallIssue::LocalFunctionBodyTypeMismatch {
            body: at,
            expected,
            actual,
            ..
        } => undetermined.only_differ_there(expected, actual, *at),
        PureCallIssue::PolymorphicRecursion { .. }
        | PureCallIssue::LocalEffect { .. }
        | PureCallIssue::Arity { .. }
        | PureCallIssue::TypeArgumentArity { .. }
        | PureCallIssue::TraitMethodAmbiguous { .. }
        | PureCallIssue::TraitMethodNoMatch { .. }
        | PureCallIssue::ForeignGenericCodecRequired { .. }
        | PureCallIssue::RefutableBindingPattern { .. }
        | PureCallIssue::EffectfulForRefutablePattern { .. } => false,
    }
}

fn mismatch(
    message_key: &'static str,
    primary: seseragi_syntax::ByteSpan,
    message: impl FnOnce(&str, &str) -> String,
    expected: &crate::TypedType,
    actual: &crate::TypedType,
    scope: &TypeScope,
) -> (
    &'static str,
    &'static str,
    seseragi_syntax::ByteSpan,
    String,
    Option<seseragi_syntax::TypeDifference>,
) {
    let (expected_label, actual_label) = type_label_pair(expected, actual, scope);
    (
        "SES-T0101",
        message_key,
        primary,
        message(&expected_label, &actual_label),
        type_difference(expected, actual, scope),
    )
}

/// Float has no Eq or Ord, since NaN is not equal to itself (spec 9). Point
/// at the named comparisons that say which meaning they use.
fn float_comparison_label(constraint: &crate::TypedConstraint) -> Option<String> {
    let [crate::TypedType::Named { name, arguments }] = constraint.arguments.as_slice() else {
        return None;
    };
    (matches!(constraint.name.as_str(), "Eq" | "Ord") && name == "Float" && arguments.is_empty())
        .then(|| {
            format!(
                "Float has no {} instance; compare with `ieeeEq` or `totalCompare` from \"std/float\"",
                constraint.name
            )
        })
}

fn constraint_label(constraint: &crate::TypedConstraint) -> String {
    if constraint.arguments.is_empty() || !matches!(constraint.name.as_str(), "Show" | "Debug") {
        return constraint.name.clone();
    }
    format!(
        "{}<{}>",
        constraint.name,
        constraint
            .arguments
            .iter()
            .map(type_label)
            .collect::<Vec<_>>()
            .join(", ")
    )
}

fn argument_word(count: usize) -> &'static str {
    if count == 1 {
        "argument"
    } else {
        "arguments"
    }
}

#[cfg(test)]
mod tests {
    use crate::semantic_diagnostics;

    #[test]
    fn accepts_an_unconstrained_let_lambda() {
        let artifact =
            semantic_diagnostics("lambda-inferred.ssrg", "let identity = \\value -> value\n");
        assert!(
            artifact.diagnostics.is_empty(),
            "{:#?}",
            artifact.diagnostics
        );
    }

    #[test]
    fn reports_an_invalid_expression_instead_of_emitting_a_recovery_hole() {
        // Computed function values are callable; a literal is still not one.
        let callable = semantic_diagnostics(
            "computed-lambda.ssrg",
            "pub fn accepted -> Int = (\\value: Int -> value) 1\n",
        );
        assert!(callable.diagnostics.is_empty(), "{callable:#?}");
        let artifact =
            semantic_diagnostics("invalid-expression.ssrg", "pub fn broken -> Int = (1) 1\n");

        assert_eq!(artifact.diagnostics.len(), 1);
        assert_eq!(artifact.diagnostics[0].code, "SES-T0101");
        assert_eq!(artifact.diagnostics[0].message_key, "expression.invalid");
    }

    #[test]
    fn reports_concrete_unary_operand_type_mismatches() {
        let negative_bool = semantic_diagnostics("negative-bool.ssrg", "let broken = -True\n");
        assert_eq!(negative_bool.diagnostics.len(), 1);
        assert_eq!(negative_bool.diagnostics[0].code, "SES-T0101");
        assert_eq!(
            negative_bool.diagnostics[0].message_key,
            "unary.operand-type-mismatch"
        );
        assert_eq!(
            negative_bool.diagnostics[0].related[0].message,
            "unary `-` expects Int or Float, received Bool"
        );

        let not_int = semantic_diagnostics("not-int.ssrg", "let broken = !1\n");
        assert_eq!(not_int.diagnostics.len(), 1);
        assert_eq!(not_int.diagnostics[0].code, "SES-T0101");
        assert_eq!(
            not_int.diagnostics[0].message_key,
            "unary.operand-type-mismatch"
        );
        assert_eq!(
            not_int.diagnostics[0].related[0].message,
            "unary `!` expects Bool, received Int"
        );
    }

    #[test]
    fn reports_a_local_binding_type_mismatch() {
        let artifact = semantic_diagnostics(
            "local-binding-mismatch.ssrg",
            "fn broken -> Int = {\n  let label: String = 42\n  0\n}\n",
        );

        assert_eq!(artifact.diagnostics.len(), 1);
        assert_eq!(artifact.diagnostics[0].code, "SES-T0101");
        assert_eq!(artifact.diagnostics[0].message_key, "let.type-mismatch");
    }

    #[test]
    fn reports_a_local_function_return_type_mismatch() {
        let artifact = semantic_diagnostics(
            "local-function-mismatch.ssrg",
            "fn broken -> Int = {\n  fn label -> String = 42\n  0\n}\n",
        );

        assert_eq!(artifact.diagnostics.len(), 1);
        assert_eq!(artifact.diagnostics[0].code, "SES-T0101");
        assert_eq!(
            artifact.diagnostics[0].message_key,
            "function.return-type-mismatch"
        );
    }

    #[test]
    fn reports_a_non_function_higher_order_argument() {
        let artifact = semantic_diagnostics(
            "higher-order-mismatch.ssrg",
            concat!(
                "fn apply f: (Int -> Int) -> value: Int -> Int = f value\n",
                "fn broken value: Int -> Int = apply value value\n",
            ),
        );

        assert_eq!(artifact.diagnostics.len(), 1);
        assert_eq!(artifact.diagnostics[0].code, "SES-T0101");
        assert_eq!(
            artifact.diagnostics[0].message_key,
            "call.argument-type-mismatch"
        );
    }

    #[test]
    fn reports_missing_reducible_evidence_instead_of_an_unresolved_name() {
        let artifact = semantic_diagnostics(
            "missing-reducible.ssrg",
            "fn broken value: Int -> Int = reduce 0 (+) value\n",
        );

        assert_eq!(artifact.diagnostics.len(), 1);
        assert_eq!(artifact.diagnostics[0].code, "SES-T0201");
        assert_eq!(artifact.diagnostics[0].message_key, "instance.missing");
    }

    #[test]
    fn reports_a_missing_local_trait_instance_at_the_call_site() {
        let artifact = semantic_diagnostics(
            "missing-render.ssrg",
            "type Badge = | Active\n\
             trait Render<A> { fn render value: A -> String }\n\
             fn label value: Badge -> String = render value\n",
        );

        assert_eq!(artifact.diagnostics.len(), 1);
        assert_eq!(artifact.diagnostics[0].code, "SES-T0201");
        assert_eq!(artifact.diagnostics[0].message_key, "instance.missing");
    }

    #[test]
    fn reports_mixed_equality_operands_as_an_argument_type_mismatch() {
        let artifact = semantic_diagnostics(
            "mixed-equality.ssrg",
            "fn broken left: Int -> right: String -> Bool = left == right\n",
        );

        assert_eq!(artifact.diagnostics.len(), 1);
        assert_eq!(artifact.diagnostics[0].code, "SES-T0101");
        assert_eq!(
            artifact.diagnostics[0].message_key,
            "call.argument-type-mismatch"
        );
        assert_eq!(
            artifact.diagnostics[0].related[0].message,
            "argument 2 expected Int, received String"
        );
    }

    #[test]
    fn reports_missing_show_evidence_at_a_template_interpolation() {
        let artifact = semantic_diagnostics(
            "missing-template-show.ssrg",
            "type Badge = | Active\nfn label value: Badge -> String = `badge: ${value}`\n",
        );

        assert_eq!(artifact.diagnostics.len(), 1);
        assert_eq!(artifact.diagnostics[0].code, "SES-T0201");
        assert_eq!(artifact.diagnostics[0].message_key, "instance.missing");
        assert_eq!(
            artifact.diagnostics[0].related[0].message,
            "no Show<Badge> instance matches the inferred call arguments"
        );
    }

    #[test]
    fn preserves_argument_type_errors_inside_template_interpolations() {
        for (template, argument, message) in [
            (
                r#"`${total "400" 2}`"#,
                r#""400""#,
                "argument 1 expected Int, received String",
            ),
            (
                r#"`${total 400 "2"}`"#,
                r#""2""#,
                "argument 2 expected Int, received String",
            ),
            (
                r#"`${[total "400" 2]}`"#,
                r#""400""#,
                "argument 1 expected Int, received String",
            ),
            (
                r#"`${(total "400" 2, True)}`"#,
                r#""400""#,
                "argument 1 expected Int, received String",
            ),
            (
                r#"`outer ${`inner ${total "400" 2}`}`"#,
                r#""400""#,
                "argument 1 expected Int, received String",
            ),
        ] {
            let source = format!(
                "fn total price: Int -> qty: Int -> Int = price * qty\n\npub effect fn main = println {template}\n"
            );
            let artifact = semantic_diagnostics("template-argument.ssrg", &source);
            assert_eq!(artifact.diagnostics.len(), 1, "{source}\n{artifact:#?}");
            let diagnostic = &artifact.diagnostics[0];
            assert_eq!(diagnostic.code, "SES-T0101");
            assert_eq!(diagnostic.message_key, "call.argument-type-mismatch");
            assert_eq!(diagnostic.related[0].message, message);
            assert_eq!(
                &source[diagnostic.primary.start as usize..diagnostic.primary.end as usize],
                argument,
            );
        }
    }

    #[test]
    fn does_not_add_show_errors_for_values_from_invalid_bindings() {
        for body in [
            "let t = total \"400\" 2\npub effect fn main = println `${t}`\n",
            "let t = total \"400\" 2\nlet values = [t]\npub effect fn main = println `${values}`\n",
            "pub effect fn main = println {\n  let t = total \"400\" 2\n  `${t}`\n}\n",
        ] {
            let source = format!("fn total price: Int -> qty: Int -> Int = price * qty\n\n{body}");
            let artifact = semantic_diagnostics("template-invalid-binding.ssrg", &source);
            assert_eq!(artifact.diagnostics.len(), 1, "{source}\n{artifact:#?}");
            let diagnostic = &artifact.diagnostics[0];
            assert_eq!(diagnostic.code, "SES-T0101");
            assert_eq!(diagnostic.message_key, "call.argument-type-mismatch");
            assert_eq!(
                diagnostic.related[0].message,
                "argument 1 expected Int, received String"
            );
        }
    }

    #[test]
    fn preserves_missing_operator_instances_inside_template_interpolations() {
        for expression in ["n + 1", "[n + 1]"] {
            let source =
                format!("fn label n: Either<String, Int> -> String = `${{{expression}}}`\n");
            let artifact = semantic_diagnostics("template-add.ssrg", &source);
            assert_eq!(artifact.diagnostics.len(), 1, "{source}\n{artifact:#?}");
            let diagnostic = &artifact.diagnostics[0];
            assert_eq!(diagnostic.code, "SES-T0201");
            assert_eq!(diagnostic.message_key, "instance.missing");
            assert_eq!(
                diagnostic.related[0].message,
                "no Add instance matches the inferred call arguments"
            );
            assert_eq!(
                &source[diagnostic.primary.start as usize..diagnostic.primary.end as usize],
                "+",
            );
        }
    }

    #[test]
    fn prioritizes_expression_errors_over_show_errors_in_other_interpolations() {
        for (expression, message_key, message) in [
            (
                r#"total "400" 2"#,
                "call.argument-type-mismatch",
                "argument 1 expected Int, received String",
            ),
            (
                "(1) 1",
                "expression.invalid",
                "the expression could not be resolved to a typed language construct",
            ),
        ] {
            for template in [
                format!("`${{{expression}}} ${{Active}}`"),
                format!("`${{Active}} ${{{expression}}}`"),
            ] {
                let source = format!(
                    "type Badge = | Active\nfn total price: Int -> qty: Int -> Int = price * qty\nfn label -> String = {template}\n"
                );
                let artifact = semantic_diagnostics("template-error-priority.ssrg", &source);
                assert_eq!(artifact.diagnostics.len(), 1, "{source}\n{artifact:#?}");
                assert_eq!(artifact.diagnostics[0].code, "SES-T0101");
                assert_eq!(artifact.diagnostics[0].message_key, message_key);
                assert_eq!(artifact.diagnostics[0].related[0].message, message);
            }
        }
    }

    #[test]
    fn preserves_other_expression_errors_inside_template_interpolations() {
        for (expression, code, message_key) in [
            ("[1, \"wrong\"]", "SES-T0101", "array.element-type-mismatch"),
            (
                "if True then 1 else \"wrong\"",
                "SES-T0101",
                "if.branch-type-mismatch",
            ),
            ("(1) 1", "SES-T0101", "expression.invalid"),
            ("missing", "SES-N0001", "name.unresolved"),
        ] {
            let source = format!("fn label -> String = `${{{expression}}}`\n");
            let artifact = semantic_diagnostics("template-expression.ssrg", &source);
            assert_eq!(artifact.diagnostics.len(), 1, "{source}\n{artifact:#?}");
            assert_eq!(artifact.diagnostics[0].code, code);
            assert_eq!(artifact.diagnostics[0].message_key, message_key);
        }
    }

    #[test]
    fn still_checks_show_for_other_interpolations_after_a_binding_error() {
        for template in ["`${t} ${Active}`", "`${Active} ${t}`"] {
            let source = format!(
                "type Badge = | Active\nfn total price: Int -> qty: Int -> Int = price * qty\nlet t = total \"400\" 2\nfn label -> String = {template}\n"
            );
            let artifact = semantic_diagnostics("template-independent-show.ssrg", &source);
            assert_eq!(artifact.diagnostics.len(), 2, "{source}\n{artifact:#?}");
            assert_eq!(
                artifact.diagnostics[0].message_key,
                "call.argument-type-mismatch"
            );
            let diagnostic = &artifact.diagnostics[1];
            assert_eq!(diagnostic.code, "SES-T0201");
            assert_eq!(diagnostic.message_key, "instance.missing");
            assert_eq!(
                diagnostic.related[0].message,
                "no Show<Badge> instance matches the inferred call arguments"
            );
            assert_eq!(
                &source[diagnostic.primary.start as usize..diagnostic.primary.end as usize],
                "Active",
            );
        }
    }

    #[test]
    fn reports_the_missing_leaf_of_a_conditional_collection_instance() {
        let artifact = semantic_diagnostics(
            "missing-collection-show.ssrg",
            "type Token = | Token\n\
             fn render values: Array<Maybe<Token>> -> String = show values\n",
        );

        assert_eq!(artifact.diagnostics.len(), 1);
        assert_eq!(artifact.diagnostics[0].code, "SES-T0201");
        assert_eq!(artifact.diagnostics[0].message_key, "instance.missing");
        assert_eq!(
            artifact.diagnostics[0].related[0].message,
            "no Show<Token> instance matches the inferred call arguments"
        );
    }

    #[test]
    fn reports_missing_show_evidence_in_an_unannotated_let() {
        let artifact = semantic_diagnostics(
            "missing-let-template-show.ssrg",
            "type Badge = | Active\nlet label = `badge: ${Active}`\n",
        );

        assert_eq!(artifact.diagnostics.len(), 1);
        assert_eq!(artifact.diagnostics[0].code, "SES-T0201");
        assert_eq!(artifact.diagnostics[0].message_key, "instance.missing");
    }

    #[test]
    fn does_not_select_a_constrained_instance_without_required_evidence() {
        let artifact = semantic_diagnostics(
            "missing-instance-evidence.ssrg",
            "trait Ready<A> { fn ready value: A -> String }\n\
             trait Render<A> { fn render value: A -> String }\n\
             instance<T> Render<Maybe<T>> where Ready<T> {\n\
               fn render value: Maybe<T> -> String = \"ready\"\n\
             }\n\
             fn label value: Maybe<Int> -> String = render value\n",
        );

        assert_eq!(artifact.diagnostics.len(), 1);
        assert_eq!(artifact.diagnostics[0].code, "SES-T0201");
        assert_eq!(artifact.diagnostics[0].message_key, "instance.missing");
    }

    #[test]
    fn rejects_recursive_local_evidence_instead_of_recursing_forever() {
        let artifact = semantic_diagnostics(
            "recursive-instance-evidence.ssrg",
            "type Badge = | Active\n\
             trait Ready<A> { fn ready value: A -> String }\n\
             instance<T> Ready<T> where Ready<T> {\n\
               fn ready value: T -> String = \"ready\"\n\
             }\n\
             fn label value: Badge -> String = ready value\n",
        );

        assert_eq!(artifact.diagnostics.len(), 1);
        assert_eq!(artifact.diagnostics[0].code, "SES-T0201");
        assert_eq!(artifact.diagnostics[0].message_key, "instance.missing");
    }

    #[test]
    fn reports_same_named_trait_methods_when_type_and_instances_cannot_select_one() {
        let artifact = semantic_diagnostics(
            "ambiguous-trait-method.ssrg",
            "type Badge = | Active\n\
             trait Render<A> { fn present value: A -> String }\n\
             trait Describe<A> { fn present value: A -> String }\n\
             instance Render<Badge> { fn present value: Badge -> String = \"rendered\" }\n\
             instance Describe<Badge> { fn present value: Badge -> String = \"described\" }\n\
             fn label value: Badge -> String = present value\n",
        );

        assert_eq!(artifact.diagnostics.len(), 1);
        assert_eq!(artifact.diagnostics[0].code, "SES-T0202");
        assert_eq!(
            artifact.diagnostics[0].message_key,
            "trait.method-ambiguous"
        );
    }

    #[test]
    fn reports_when_no_same_named_trait_method_accepts_the_argument_type() {
        let artifact = semantic_diagnostics(
            "unmatched-trait-method.ssrg",
            "type Badge = | Active\n\
             trait Render<A> { fn present value: String -> String }\n\
             trait Describe<A> { fn present value: Int -> String }\n\
             fn label value: Badge -> String = present value\n",
        );

        assert_eq!(artifact.diagnostics.len(), 1);
        assert_eq!(artifact.diagnostics[0].code, "SES-T0101");
        assert_eq!(artifact.diagnostics[0].message_key, "trait.method-no-match");
    }
}
