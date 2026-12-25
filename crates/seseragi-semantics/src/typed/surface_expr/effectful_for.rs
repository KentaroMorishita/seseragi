use crate::typed::effect_body::effect_success_semantic;
use crate::typed::pure_issues::{record_pattern_source, PureCallIssue, TypeSource};
use crate::typed::semantic_types::{
    intrinsic_primitive_identity, SemanticTypeKey, SemanticValueType,
};
use crate::typed::type_ref::{
    application_argument_type_from_expr, effect_from_value_type, inferred_type_from_expr,
    typed_type_contains_hole,
};
use crate::{TypedExpr, TypedMatchArm, TypedParameter, TypedType};
use seseragi_syntax::{ByteSpan, SurfaceExpr, SurfacePattern};

use super::pattern::type_pattern;
use super::{type_surface_expression, PureExpressionContext, SurfaceExpressionAnalysis};

pub(super) fn type_effectful_for(
    pattern: &SurfacePattern,
    source: &SurfaceExpr,
    body: &SurfaceExpr,
    span: ByteSpan,
    context: &PureExpressionContext<'_>,
) -> SurfaceExpressionAnalysis {
    type_effectful_for_with(
        pattern,
        source,
        body,
        span,
        context,
        type_surface_expression,
    )
}

/// Whether the body succeeds with the builtin `Unit`, which its checked type
/// tells apart from a type parameter named `Unit`.
fn succeeds_with_unit(success: &TypedType, body: &SurfaceExpressionAnalysis) -> bool {
    let checked = effect_success_semantic(body).filter(|checked| checked.type_ref == *success);
    match checked {
        Some(checked) if !matches!(checked.key, SemanticTypeKey::Invalid) => {
            intrinsic_primitive_identity(checked) == Some("std/prelude::Unit")
        }
        _ => matches!(success, TypedType::Named { name, .. } if name == "Unit"),
    }
}

pub(crate) fn type_effectful_for_with(
    pattern: &SurfacePattern,
    source: &SurfaceExpr,
    body: &SurfaceExpr,
    span: ByteSpan,
    context: &PureExpressionContext<'_>,
    mut type_body: impl FnMut(&SurfaceExpr, &PureExpressionContext<'_>) -> SurfaceExpressionAnalysis,
) -> SurfaceExpressionAnalysis {
    let source_analysis = type_surface_expression(source, &context.without_expected());
    let source_type = inferred_type_from_expr(&source_analysis.value);
    let (element_type, evidence, mut issue) =
        match context.select_iterable_evidence(source_type.clone()) {
            Ok((element_type, evidence)) => (element_type, Some(evidence), None),
            Err(constraint) => (
                TypedType::Hole,
                None,
                Some(PureCallIssue::MissingInstance {
                    scoped: context.scoped_evidence(),
                    callee: source.span(),
                    constraint,
                    unfixed_arguments: false,
                }),
            ),
        };
    let expected_element = if typed_type_contains_hole(&element_type) {
        SemanticValueType {
            type_ref: element_type.clone(),
            key: SemanticTypeKey::Other,
        }
    } else {
        context.semantic_value_from_typed_type(&element_type)
    };
    let mut pattern_analysis = type_pattern(pattern, &expected_element, context);
    record_pattern_source(
        &mut pattern_analysis.issues,
        pattern.span(),
        TypeSource::Value(source.span()),
    );
    let irrefutable = pattern_analysis.is_irrefutable();
    if issue.is_none() && pattern_analysis.is_refutable() {
        issue = Some(PureCallIssue::EffectfulForRefutablePattern {
            pattern: pattern.span(),
        });
    }

    let body_analysis = type_body(
        body,
        &context
            .with_locals(pattern_analysis.locals.clone())
            .without_expected(),
    );
    let body_type = application_argument_type_from_expr(&body_analysis.value);
    let body_effect = effect_from_value_type(&body_type);
    if issue.is_none() {
        issue = match &body_effect {
            None if !typed_type_contains_hole(&body_type) => {
                Some(PureCallIssue::EffectfulForBodyNotEffect {
                    body: body.span(),
                    actual: body_type.clone(),
                })
            }
            Some(effect)
                if !typed_type_contains_hole(&effect.success)
                    && !succeeds_with_unit(&effect.success, &body_analysis) =>
            {
                Some(PureCallIssue::EffectfulForBodyNotUnit {
                    body: body.span(),
                    actual: effect.success.clone(),
                })
            }
            _ => None,
        };
    }

    let action_parameter = "$ssrg_for_value".to_owned();
    let action_body = TypedExpr::Match {
        scrutinee: Box::new(TypedExpr::Variable {
            callable_signature: None,
            name: action_parameter.clone(),
            evidence: Vec::new(),
            type_ref: element_type.clone(),
            origin: pattern.span(),
        }),
        arms: vec![TypedMatchArm {
            pattern: pattern_analysis.typed,
            guard: None,
            body: body_analysis.value.clone(),
            origin: ByteSpan {
                start: pattern.span().start,
                end: body.span().end,
            },
        }],
        exhaustive: irrefutable,
        type_ref: body_type.clone(),
        origin: ByteSpan {
            start: pattern.span().start,
            end: body.span().end,
        },
    };
    let action = TypedExpr::Lambda {
        parameter: TypedParameter::Named {
            name: action_parameter,
            type_ref: element_type.clone(),
            origin: pattern.span(),
        },
        body: Box::new(action_body),
        type_ref: TypedType::Function {
            parameter: Box::new(element_type),
            result: Box::new(body_type.clone()),
        },
        origin: ByteSpan {
            start: pattern.span().start,
            end: body.span().end,
        },
    };
    let invalid = issue.is_some()
        || !pattern_analysis.issues.is_empty()
        || body_effect.is_none()
        || typed_type_contains_hole(&body_type);
    let mut result = SurfaceExpressionAnalysis::valid_with_semantic_type(
        TypedExpr::Call {
            callee_signature: None,
            callee: "std/prelude::forEach".to_owned(),
            arguments: vec![action, source_analysis.value.clone()],
            evidence: evidence.into_iter().collect(),
            deferred_evidence_parameters: Vec::new(),
            deferred_evidence_type_constructor_parameters: Vec::new(),
            evidence_argument_index: None,
            trait_dispatch: None,
            type_ref: if invalid { TypedType::Hole } else { body_type },
            origin: span,
        },
        if invalid {
            SemanticTypeKey::Invalid
        } else {
            body_analysis.semantic_type.clone()
        },
    );
    result.pure_call_issue = issue;
    result.match_issues = pattern_analysis.issues;
    result.merge_issues_from(source_analysis);
    result.merge_issues_from(body_analysis);
    result
}
