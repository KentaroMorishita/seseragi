use crate::typed::pure_issues::{record_pattern_source, MatchIssue, SavedConflict, TypeSource};
use crate::typed::semantic_types::{
    is_standard_never_value, semantic_values_have_same_identity, SemanticTypeKey, SemanticValueType,
};
use crate::typed::type_ref::{inferred_type_from_expr, typed_type_contains_hole};
use crate::{TypedExpr, TypedMatchArm, TypedType};
use seseragi_syntax::{ByteSpan, SurfaceExpr, SurfaceMatchArm};

use super::{
    primitive_type_is, type_surface_expression, PureExpressionContext, SurfaceExpressionAnalysis,
};

mod coverage;

use super::hidden_fields::{agree_on_expected_type, agree_on_shown_fields};
use super::open_branch::{checked_value, retype_against_siblings, share_open_type};
use super::pattern::type_pattern;
use coverage::analyze_coverage;

pub(super) fn type_match(
    scrutinee: &SurfaceExpr,
    arms: &[SurfaceMatchArm],
    span: ByteSpan,
    context: &PureExpressionContext<'_>,
) -> SurfaceExpressionAnalysis {
    type_match_with(scrutinee, arms, span, context, type_surface_expression)
}

pub(crate) fn type_match_with(
    scrutinee: &SurfaceExpr,
    arms: &[SurfaceMatchArm],
    span: ByteSpan,
    context: &PureExpressionContext<'_>,
    mut type_body: impl FnMut(&SurfaceExpr, &PureExpressionContext<'_>) -> SurfaceExpressionAnalysis,
) -> SurfaceExpressionAnalysis {
    let scrutinee_span = scrutinee.span();
    // `match w { Just v -> v; Nothing -> 0 }` after `let w = Nothing`: the
    // arms fix the open parameter of `w`, as an argument position would.
    let solved = super::let_inference::names_open_value(scrutinee, context)
        .then(|| super::let_inference::infer_match_scrutinee(scrutinee, arms, context))
        .flatten();
    let scrutinee_context = context.with_expected(solved);
    let scrutinee = type_surface_expression(scrutinee, &scrutinee_context);
    let expected = SemanticValueType {
        type_ref: inferred_type_from_expr(&scrutinee.value),
        key: scrutinee.semantic_type.clone(),
    };
    let mut result_type: Option<(TypedType, ByteSpan)> = None;
    let mut result_value: Option<SemanticValueType> = None;
    let mut checked_arms = Vec::with_capacity(arms.len());
    let mut bodies = Vec::with_capacity(arms.len());
    let mut typed_arms = Vec::with_capacity(arms.len());
    let mut coverage_arms = Vec::with_capacity(arms.len());
    let mut issues = Vec::new();
    let mut invalid_pattern = false;
    let mut coverage_proves_total = false;
    let mut child_analyses = Vec::new();

    for arm in arms {
        let mut pattern = type_pattern(&arm.pattern, &expected, context);
        record_pattern_source(
            &mut pattern.issues,
            arm.pattern.span(),
            TypeSource::Scrutinee(scrutinee_span),
        );
        invalid_pattern |= pattern.invalid;
        issues.extend(pattern.issues);
        coverage_arms.push((pattern.coverage, arm.guard.is_some()));
        let arm_context = context.with_locals(pattern.locals);

        let guard = arm.guard.as_ref().map(|guard| {
            let guard_context = arm_context.without_expected();
            type_surface_expression(guard, &guard_context)
        });
        if let Some(guard) = &guard {
            let guard_type = inferred_type_from_expr(&guard.value);
            if !typed_type_contains_hole(&guard_type)
                && !primitive_type_is(&guard_type, &guard.semantic_type, "Bool")
            {
                let guard_span = arm.guard.as_ref().expect("guard analysis exists").span();
                issues.push(MatchIssue::GuardNotBool {
                    guard: guard_span,
                    conflict: Some(SavedConflict::bool_position(
                        "guard",
                        guard_span,
                        guard_span,
                        &guard_type,
                        context.resolution,
                    )),
                    actual: guard_type,
                });
            }
        }

        bodies.push(type_body(&arm.body, &arm_context));
        checked_arms.push((pattern.typed, guard, arm_context));
    }

    // `Nothing` in one arm takes its type from `Just 1` in another one,
    // wherever the two stand.
    if context
        .expected()
        .is_none_or(|value| typed_type_contains_hole(&value.type_ref))
    {
        for (index, (arm, (_, _, arm_context))) in arms.iter().zip(&checked_arms).enumerate() {
            let siblings = bodies[..index].iter().chain(&bodies[index + 1..]);
            if let Some(retyped) = retype_against_siblings(
                &arm.body,
                &bodies[index],
                siblings,
                arm_context,
                &mut type_body,
            ) {
                bodies[index] = retyped;
            }
        }
        share_open_type(&mut bodies, context, |index, expected| {
            type_body(
                &arms[index].body,
                &checked_arms[index].2.with_expected(Some(expected)),
            )
        });
    }

    agree_on_shown_fields(&mut bodies, context);
    agree_on_expected_type(&mut bodies, context);

    for ((arm, (pattern, guard, _)), body) in arms.iter().zip(checked_arms).zip(bodies) {
        let body_value = checked_value(&body);
        let body_type = body_value.type_ref.clone();
        let same_identity = result_value
            .as_ref()
            .is_some_and(|expected| semantic_values_have_same_identity(expected, &body_value));
        let body_is_never = is_standard_never_value(&body_value);
        let result_is_never = result_value.as_ref().is_some_and(is_standard_never_value);
        let mut joined_effect = None;
        if !typed_type_contains_hole(&body_type) {
            if let Some((expected_type, expected_span)) = &mut result_type {
                let joined = if same_identity || body_is_never {
                    Some(expected_type.clone())
                } else if result_is_never {
                    Some(body_type.clone())
                } else {
                    let expected_value = SemanticValueType {
                        type_ref: expected_type.clone(),
                        key: result_value
                            .as_ref()
                            .map_or(SemanticTypeKey::Invalid, |value| value.key.clone()),
                    };
                    crate::typed::effect::join_branch_types(&expected_value, &body_value)
                };
                if let Some(joined) = joined {
                    if !same_identity
                        && !body_is_never
                        && !result_is_never
                        && crate::typed::type_ref::effect_from_value_type(&joined).is_some()
                    {
                        // Later arms compare their channels with this joined
                        // Effect, so it keeps a valid key of its own.
                        joined_effect = Some(context.semantic_value_from_typed_type(&joined));
                    }
                    *expected_type = joined;
                } else {
                    issues.push(MatchIssue::BranchTypeMismatch {
                        expected_branch: *expected_span,
                        actual_branch: arm.body.span(),
                        expected: expected_type.clone(),
                        actual: body_type.clone(),
                        conflict: result_value.as_ref().map(|value| {
                            let expected = SemanticValueType {
                                type_ref: expected_type.clone(),
                                key: value.key.clone(),
                            };
                            SavedConflict::new(
                                ("branch", *expected_span),
                                ("branch", arm.body.span()),
                                &expected,
                                &body_value,
                            )
                        }),
                    });
                }
            } else {
                result_type = Some((body_type.clone(), arm.body.span()));
            }
        }
        if let Some(joined) = joined_effect {
            result_value = Some(joined);
        } else if body.semantic_type != SemanticTypeKey::Invalid {
            match &result_value {
                Some(_) if body_is_never => {}
                Some(_) if result_is_never => result_value = Some(body_value),
                Some(expected) if expected.key != body.semantic_type && !same_identity => {
                    result_value = Some(SemanticValueType {
                        type_ref: body_type.clone(),
                        key: SemanticTypeKey::Invalid,
                    });
                }
                None => result_value = Some(body_value),
                _ => {}
            }
        }

        let typed_guard = guard.as_ref().map(|guard| guard.value.clone());
        typed_arms.push(TypedMatchArm {
            pattern,
            guard: typed_guard,
            body: body.value.clone(),
            origin: arm.span,
        });
        if let Some(guard) = guard {
            child_analyses.push(guard);
        }
        child_analyses.push(body);
    }

    let suppress_coverage = invalid_pattern
        || typed_type_contains_hole(&expected.type_ref)
        || expected.key == SemanticTypeKey::Invalid;
    if !suppress_coverage {
        let coverage = analyze_coverage(&expected, context, &coverage_arms);
        coverage_proves_total =
            !coverage.limited && coverage.missing.is_empty() && coverage.unreachable.is_empty();
        if coverage.limited {
            issues.push(MatchIssue::CoverageLimit { expression: span });
        }
        for index in coverage.unreachable {
            issues.push(MatchIssue::Unreachable {
                arm: arms[index].span,
            });
        }
        if !coverage.missing.is_empty() {
            issues.push(MatchIssue::NonExhaustive {
                expression: span,
                missing: coverage.missing,
                more_missing: coverage.more_missing,
            });
        }
    }

    let has_branch_mismatch = issues
        .iter()
        .any(|issue| matches!(issue, MatchIssue::BranchTypeMismatch { .. }));
    let type_ref = if has_branch_mismatch {
        TypedType::Hole
    } else {
        result_type
            .map(|(type_ref, _)| type_ref)
            .unwrap_or(TypedType::Hole)
    };
    let semantic_type = if has_branch_mismatch {
        SemanticTypeKey::Invalid
    } else {
        result_value.map_or(SemanticTypeKey::Invalid, |value| value.key)
    };
    let semantic_type = if crate::typed::type_ref::effect_from_value_type(&type_ref).is_some() {
        context.semantic_value_from_typed_type(&type_ref).key
    } else {
        semantic_type
    };
    let exhaustive = coverage_proves_total && issues.is_empty();
    let mut result = SurfaceExpressionAnalysis::valid_with_semantic_type(
        TypedExpr::Match {
            scrutinee: Box::new(scrutinee.value.clone()),
            arms: typed_arms,
            exhaustive,
            type_ref,
            origin: span,
        },
        semantic_type,
    );
    result.match_issues = issues;
    result.merge_issues_from(scrutinee);
    for child in child_analyses {
        result.merge_issues_from(child);
    }
    result
}
