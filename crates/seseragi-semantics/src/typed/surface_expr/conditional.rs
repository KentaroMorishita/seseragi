use crate::{TypedExpr, TypedType};
use seseragi_syntax::{ByteSpan, SurfaceExpr};

use super::hidden_fields::{agree_on_expected_type, agree_on_shown_fields};
use super::open_branch::{retype_against_siblings, share_open_type};
use super::{
    primitive_type_is, type_surface_expression, PureExpressionContext, Reader,
    SurfaceExpressionAnalysis,
};
use crate::typed::pure_issues::{ConditionalIssue, SavedConflict};
use crate::typed::semantic_types::{
    is_standard_never_value, semantic_values_have_same_identity, SemanticTypeKey, SemanticValueType,
};
use crate::typed::type_ref::{
    application_argument_type_from_expr, inferred_type_from_expr, typed_type_contains_hole,
};

pub(super) fn type_if(
    condition: &SurfaceExpr,
    then_branch: &SurfaceExpr,
    else_branch: &SurfaceExpr,
    span: ByteSpan,
    context: &PureExpressionContext<'_>,
) -> SurfaceExpressionAnalysis {
    if let Some(known) = &context.retyped {
        if known.holds(Reader::Conditional, span, context) {
            return known.analysis(Reader::Conditional, span, context);
        }
    }
    let analysis = type_if_with(
        condition,
        then_branch,
        else_branch,
        span,
        context,
        type_surface_expression,
    );
    if let Some(known) = &context.retyped {
        known.record(Reader::Conditional, span, context, &analysis);
    }
    analysis
}

pub(crate) fn type_if_with(
    condition: &SurfaceExpr,
    then_branch: &SurfaceExpr,
    else_branch: &SurfaceExpr,
    span: ByteSpan,
    context: &PureExpressionContext<'_>,
    mut type_body: impl FnMut(&SurfaceExpr, &PureExpressionContext<'_>) -> SurfaceExpressionAnalysis,
) -> SurfaceExpressionAnalysis {
    let condition_span = condition.span();
    let then_span = then_branch.span();
    let else_span = else_branch.span();
    let condition_context = context.without_expected();
    let condition = type_surface_expression(condition, &condition_context);
    let inferred = context
        .expected()
        .is_none_or(|value| typed_type_contains_hole(&value.type_ref))
        .then(|| super::let_inference::infer_branch_result(then_branch, else_branch, context))
        .flatten();
    let branch_context =
        context.with_branch_expected(inferred.or_else(|| context.expected().cloned()));
    let then_surface = then_branch;
    let else_surface = else_branch;
    let mut then_branch = type_body(then_surface, &branch_context);
    let mut else_branch = type_body(else_surface, &branch_context);
    // A branch such as `fail "neg"` or `Left "x"` leaves a type argument open
    // that only the other branch fixes; type it again against that branch.
    // `Left 1` and `Right n` fix one argument each, so both are typed again.
    if let Some(retyped) = retype_against_siblings(
        then_surface,
        &then_branch,
        [&else_branch].into_iter(),
        &branch_context,
        &mut type_body,
    ) {
        then_branch = retyped;
    }
    if let Some(retyped) = retype_against_siblings(
        else_surface,
        &else_branch,
        [&then_branch].into_iter(),
        &branch_context,
        &mut type_body,
    ) {
        else_branch = retyped;
    }
    let mut branches = [then_branch, else_branch];
    share_open_type(&mut branches, context, |index, expected| {
        type_body(
            [then_surface, else_surface][index],
            &branch_context.with_expected(Some(expected)),
        )
    });
    agree_on_shown_fields(&mut branches, context);
    agree_on_expected_type(&mut branches, context);
    let [then_branch, else_branch] = branches;
    let condition_type = inferred_type_from_expr(&condition.value);
    let then_type = application_argument_type_from_expr(&then_branch.value);
    let else_type = application_argument_type_from_expr(&else_branch.value);
    let then_value = SemanticValueType {
        type_ref: then_type.clone(),
        key: then_branch.semantic_type.clone(),
    };
    let else_value = SemanticValueType {
        type_ref: else_type.clone(),
        key: else_branch.semantic_type.clone(),
    };
    let same_identity = semantic_values_have_same_identity(&then_value, &else_value);
    let then_is_never = is_standard_never_value(&then_value);
    let else_is_never = is_standard_never_value(&else_value);
    let joined_type = if same_identity {
        Some(then_type.clone())
    } else if then_is_never {
        Some(else_type.clone())
    } else if else_is_never {
        Some(then_type.clone())
    } else {
        crate::typed::effect::join_branch_types(&then_value, &else_value)
    };
    // A `_` both branches share with the expected type is the written
    // spelling of a partly applied base monad, as the `Effect<R, E, _>` in
    // `EitherT<String, Effect<R, E, _>, Int>`, not an unresolved type.
    let branches_are_expected = context
        .expected()
        .is_some_and(|expected| expected.type_ref == then_type && expected.type_ref == else_type);
    let has_unresolved_type = typed_type_contains_hole(&condition_type)
        || (!branches_are_expected
            && (typed_type_contains_hole(&then_type) || typed_type_contains_hole(&else_type)));
    let conditional_issue = if typed_type_contains_hole(&condition_type) {
        None
    } else if !primitive_type_is(&condition_type, &condition.semantic_type, "Bool") {
        Some(ConditionalIssue::ConditionNotBool {
            condition: condition_span,
            conflict: Some(SavedConflict::bool_position(
                "if",
                ByteSpan {
                    start: span.start,
                    end: span.start + "if".len(),
                },
                condition_span,
                &condition_type,
                context.resolution,
            )),
            actual: condition_type,
        })
    } else if !typed_type_contains_hole(&then_type)
        && !typed_type_contains_hole(&else_type)
        && joined_type.is_none()
    {
        Some(ConditionalIssue::BranchTypeMismatch {
            then_branch: then_span,
            else_branch: else_span,
            then_type: then_type.clone(),
            else_type: else_type.clone(),
            conflict: Some(SavedConflict::new(
                ("then branch", then_span),
                ("else branch", else_span),
                &then_value,
                &else_value,
            )),
        })
    } else {
        None
    };
    let type_ref = if conditional_issue.is_none() && !has_unresolved_type {
        joined_type.unwrap_or(TypedType::Hole)
    } else {
        TypedType::Hole
    };
    let semantic_type = if conditional_issue.is_none() && then_is_never {
        else_branch.semantic_type.clone()
    } else if conditional_issue.is_none()
        && (else_is_never
            || same_identity
            || then_branch.semantic_type == else_branch.semantic_type)
    {
        then_branch.semantic_type.clone()
    } else {
        SemanticTypeKey::Invalid
    };
    let semantic_type = if crate::typed::type_ref::effect_from_value_type(&type_ref).is_some() {
        context.semantic_value_from_typed_type(&type_ref).key
    } else {
        semantic_type
    };
    let mut result = SurfaceExpressionAnalysis::valid_with_semantic_type(
        TypedExpr::If {
            condition: Box::new(condition.value.clone()),
            then_branch: Box::new(then_branch.value.clone()),
            else_branch: Box::new(else_branch.value.clone()),
            type_ref,
            origin: span,
        },
        semantic_type,
    );
    result.conditional_issue = conditional_issue.map(Box::new);
    result.merge_issues_from(condition);
    result.merge_issues_from(then_branch);
    result.merge_issues_from(else_branch);
    result
}
