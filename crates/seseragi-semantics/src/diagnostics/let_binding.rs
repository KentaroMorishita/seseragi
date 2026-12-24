use crate::typed::{
    analyze_resolved_expression, binding_value_rule, explain_value, inferred_type_from_expr,
    record_expected_source, record_pattern_source, semantic_values_are_compatible, type_ref_span,
    typed_type_contains_hole, ExplainedTypes, PureExpressionContext, TypeSource, TypedResolution,
};
use seseragi_syntax::{
    ByteRange, ByteSpan, Diagnostic, DiagnosticSeverity, RelatedDiagnostic, SurfaceExpr,
    SurfacePattern, TypeRef,
};

use super::{
    inference::{explained_conflict, Side},
    type_difference::type_difference,
    type_labels::{type_label_pair, TypeScope},
};

pub(super) fn collect_let_binding_diagnostics(
    pattern: &SurfacePattern,
    annotation: Option<&TypeRef>,
    body: Option<&SurfaceExpr>,
    declaration: ByteSpan,
    resolution: &TypedResolution<'_>,
    scope: &TypeScope,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let Some(body) = body else {
        return;
    };
    let context = PureExpressionContext::new(&[], resolution).with_expected(
        annotation.map(|annotation| resolution.semantic_value_from_type_ref(annotation)),
    );
    let context = context.with_let_expectation(body);
    let mut analysis = analyze_resolved_expression(body, &context);
    let source = annotation.map_or(TypeSource::Value(body.span()), |annotation| {
        TypeSource::Annotation(type_ref_span(annotation))
    });
    record_expected_source(&mut analysis, body, source.clone());
    if analysis.array_issue.is_some()
        || analysis.range_issue.is_some()
        || analysis.conditional_issue.is_some()
        || !analysis.match_issues.is_empty()
        || analysis.record_issue.is_some()
        || analysis.pure_call_issue.is_some()
        || analysis.monad_do_issue.is_some()
    {
        super::array::collect_array_diagnostic(
            analysis.array_issue.as_ref(),
            declaration,
            scope,
            diagnostics,
        );
        super::range::collect_range_diagnostic(
            analysis.range_issue.as_deref(),
            declaration,
            scope,
            diagnostics,
        );
        super::record::collect_record_diagnostic(
            analysis.record_issue.as_ref(),
            declaration,
            scope,
            diagnostics,
        );
        super::conditional::collect_conditional_diagnostics(
            analysis.conditional_issue.as_deref(),
            declaration,
            scope,
            diagnostics,
        );
        super::match_expression::collect_match_diagnostics(
            &analysis.match_issues,
            scope,
            diagnostics,
        );
        if let Some(issue) = analysis.pure_call_issue {
            diagnostics.push(super::pure_call::call_diagnostic(issue, declaration, scope));
        }
        super::monad_do::collect_monad_do_diagnostic(
            analysis.monad_do_issue.as_ref(),
            declaration,
            scope,
            diagnostics,
        );
        return;
    }

    let actual = inferred_type_from_expr(&analysis.value);
    let input = annotation
        .map(|annotation| resolution.semantic_value_from_type_ref(annotation))
        .unwrap_or_else(|| resolution.semantic_value_from_typed_type(&actual));
    let mut pattern_analysis = crate::typed::type_pattern(pattern, &input, &context);
    record_pattern_source(&mut pattern_analysis.issues, pattern.span(), source);
    super::match_expression::collect_match_diagnostics(
        &pattern_analysis.issues,
        scope,
        diagnostics,
    );
    if pattern_analysis.is_refutable() {
        diagnostics.push(super::pure_call::call_diagnostic(
            crate::typed::PureCallIssue::RefutableBindingPattern {
                pattern: pattern.span(),
                surface: "top-level let",
            },
            declaration,
            scope,
        ));
        return;
    }

    let Some(annotation) = annotation else {
        return;
    };

    let expected_value = resolution.semantic_value_from_type_ref(annotation);
    let expected = expected_value.type_ref.clone();
    let mut actual_value = resolution.semantic_value_from_typed_type(&actual);
    // The expression owns its identity; resolving its display name can pick a local shadow.
    actual_value.key = analysis.semantic_type.clone();
    if typed_type_contains_hole(&expected)
        || typed_type_contains_hole(&actual)
        || semantic_values_are_compatible(&expected_value, &actual_value)
    {
        return;
    }

    let mut explained = ExplainedTypes::new(&expected_value, &actual_value);
    explain_value(&mut explained, body, &actual_value, &context);
    diagnostics.push(Diagnostic {
        inference_conflict: Some(explained_conflict(
            Side::new(
                "annotation",
                type_ref_span(annotation),
                explained.expected(),
            ),
            Side::new(binding_value_rule(body), body.span(), explained.actual()),
            explained.uses(),
            scope,
        )),
        type_difference: type_difference(&expected, &actual, scope),
        id: String::new(),
        code: "SES-T0101".to_owned(),
        severity: DiagnosticSeverity::Error,
        message_key: "binding.annotation-type-mismatch".to_owned(),
        primary: byte_range(body.span()),
        related: vec![RelatedDiagnostic {
            source: None,
            message: format!(
                "declared {}, initializer produces {}",
                type_label_pair(&expected, &actual, scope).0,
                type_label_pair(&expected, &actual, scope).1
            ),
            primary: byte_range(declaration),
        }],
        fixes: Vec::new(),
    });
}

fn byte_range(span: ByteSpan) -> ByteRange {
    ByteRange {
        start: span.start,
        end: span.end,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_branch_errors_in_top_level_initializers() {
        for (source, key) in [
            (
                "let value = if True then 1 else \"wrong\"\n",
                "if.branch-type-mismatch",
            ),
            (
                "let value = match True { True -> 1; False -> \"wrong\" }\n",
                "match.branch-type-mismatch",
            ),
        ] {
            let artifact = crate::semantic_diagnostics("branches.ssrg", source);
            assert_eq!(artifact.diagnostics.len(), 1, "{:#?}", artifact.diagnostics);
            assert_eq!(artifact.diagnostics[0].code, "SES-T0101");
            assert_eq!(artifact.diagnostics[0].message_key, key);
            assert!(artifact.diagnostics[0].primary.end > artifact.diagnostics[0].primary.start);
        }
    }

    #[test]
    fn accepts_matching_adt_constructor_annotation() {
        let artifact = crate::semantic_diagnostics(
            "artifact/let-matching-adt/main.ssrg",
            "type Hand = | Rock\nlet hand: Hand = Rock\n",
        );

        assert!(artifact.diagnostics.is_empty());
    }

    #[test]
    fn accepts_an_initializer_matching_an_expanded_higher_kinded_alias() {
        let artifact = crate::semantic_diagnostics(
            "artifact/let-higher-kinded-alias/main.ssrg",
            concat!(
                "alias Wrapped<F<_>, A> = F<A>\n",
                "type Box<A> = | Boxed A\n",
                "let optional: Wrapped<Maybe, Int> = Just 42\n",
                "let boxed: Wrapped<Box, Int> = Boxed 42\n",
            ),
        );

        assert!(
            artifact.diagnostics.is_empty(),
            "{:#?}",
            artifact.diagnostics
        );
    }

    #[test]
    fn reports_mismatched_adt_constructor_annotation() {
        let artifact = crate::semantic_diagnostics(
            "artifact/let-mismatched-adt/main.ssrg",
            "type Hand = | Rock\ntype Optional = | Missing\nlet hand: Hand = Missing\n",
        );

        assert_eq!(artifact.diagnostics.len(), 1);
        assert_eq!(artifact.diagnostics[0].code, "SES-T0101");
        assert_eq!(
            artifact.diagnostics[0].message_key,
            "binding.annotation-type-mismatch"
        );
        assert_eq!(
            artifact.diagnostics[0].primary,
            ByteRange { start: 62, end: 69 }
        );
        assert_eq!(artifact.diagnostics[0].related.len(), 1);
        assert_eq!(
            artifact.diagnostics[0].related[0].message,
            "declared Hand, initializer produces Optional"
        );
        assert_eq!(
            artifact.diagnostics[0].related[0].primary,
            ByteRange { start: 45, end: 69 }
        );
    }
}
