use std::collections::BTreeMap;

use crate::{TypedExpr, TypedParameter, TypedType};
use seseragi_syntax::{ByteSpan, SurfaceExpr, SurfaceLambdaParameter};

use super::{type_surface_expression, PureExpressionContext, SurfaceExpressionAnalysis};
use crate::typed::effect_analysis::contracts::type_ref_span;
use crate::typed::pure_issues::PureCallIssue;
use crate::typed::semantic_types::{
    semantic_values_are_compatible, SemanticTypeKey, SemanticValueType,
};
use crate::typed::type_ref::{
    application_argument_type_from_expr, effect_value_type, typed_type_contains_hole,
};

pub(super) fn type_lambda(
    parameter: &SurfaceLambdaParameter,
    body: &SurfaceExpr,
    span: ByteSpan,
    context: &PureExpressionContext<'_>,
) -> SurfaceExpressionAnalysis {
    type_lambda_with(parameter, body, span, context, type_surface_expression)
}

pub(crate) fn type_lambda_with(
    parameter: &SurfaceLambdaParameter,
    body: &SurfaceExpr,
    span: ByteSpan,
    context: &PureExpressionContext<'_>,
    type_body: impl FnOnce(&SurfaceExpr, &PureExpressionContext<'_>) -> SurfaceExpressionAnalysis,
) -> SurfaceExpressionAnalysis {
    let expected_parts = context.expected().and_then(|expected| {
        let (parameter, result) = expected.function_parts()?;
        Some((
            context.hydrate_semantic_value(parameter),
            context.hydrate_semantic_value(result),
        ))
    });
    let annotated = parameter
        .type_ref
        .as_ref()
        .map(|type_ref| context.semantic_value_from_type_ref(type_ref));
    let mut issue = match (&expected_parts, &annotated) {
        (Some((expected, _)), Some(actual))
            if !typed_type_contains_hole(&expected.type_ref)
                && !semantic_values_are_compatible(expected, actual) =>
        {
            Some(PureCallIssue::lambda_parameter(
                parameter.name_span,
                parameter
                    .type_ref
                    .as_ref()
                    .map_or(parameter.name_span, type_ref_span),
                expected,
                actual,
            ))
        }
        _ => None,
    };
    let parameter_type = annotated
        .or_else(|| {
            expected_parts
                .as_ref()
                .map(|(parameter, _)| parameter.clone())
        })
        .unwrap_or_else(|| {
            issue.get_or_insert(PureCallIssue::LambdaParameterTypeUnresolved {
                parameter: parameter.name_span,
                expected: context.expected().is_some(),
            });
            SemanticValueType {
                type_ref: TypedType::Hole,
                key: SemanticTypeKey::Invalid,
            }
        });
    // An annotation that `SES-T0601`, `SES-T0604` or `SES-T0606` already
    // reports leaves a hole; that error is the only one.
    let annotation_reported = parameter
        .type_ref
        .as_ref()
        .is_some_and(|type_ref| context.resolution.arity_mismatches().within(type_ref));
    if typed_type_contains_hole(&parameter_type.type_ref) && !annotation_reported {
        issue.get_or_insert(PureCallIssue::LambdaParameterTypeUnresolved {
            parameter: parameter.name_span,
            expected: context.expected().is_some(),
        });
    }

    let mut locals = BTreeMap::new();
    if let Some(symbol) = context.lambda_parameter_symbol(parameter.name_span) {
        locals.insert(symbol, parameter_type.clone());
    }
    let expected_result = expected_parts.as_ref().map(|(_, result)| result.clone());
    let body_analysis = type_body(
        body,
        &context
            .with_locals(locals)
            .with_expected(expected_result.clone()),
    );
    let actual_type = if matches!(body_analysis.value, TypedExpr::DoBlock { .. }) {
        effect_value_type(&crate::typed::effect::infer_compact_effect(
            &body_analysis.value,
        ))
    } else {
        application_argument_type_from_expr(&body_analysis.value)
    };
    let actual_result = SemanticValueType {
        type_ref: actual_type,
        key: body_analysis.semantic_type.clone(),
    };
    if let Some(expected) = expected_result {
        if !typed_type_contains_hole(&expected.type_ref)
            && !typed_type_contains_hole(&actual_result.type_ref)
            && !semantic_values_are_compatible(&expected, &actual_result)
        {
            issue.get_or_insert_with(|| {
                PureCallIssue::lambda_body(body.span(), &expected, &actual_result)
            });
        }
    }

    let function = SemanticValueType::function(parameter_type.clone(), actual_result);
    let mut result = SurfaceExpressionAnalysis::valid_with_semantic_type(
        TypedExpr::Lambda {
            parameter: TypedParameter::Named {
                name: parameter.name.clone(),
                type_ref: parameter_type.type_ref,
                origin: parameter.name_span,
            },
            body: Box::new(body_analysis.value.clone()),
            type_ref: function.type_ref,
            origin: span,
        },
        if issue.is_some() {
            SemanticTypeKey::Invalid
        } else {
            function.key
        },
    );
    result.pure_call_issue = issue;
    result.merge_issues_from(body_analysis);
    result
}
