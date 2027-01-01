use crate::{TypedExpr, TypedType};
use seseragi_syntax::{
    standard_operator, ByteSpan, StandardOperatorKind, SurfaceExpr, SurfaceRecordItem,
};

use super::open_branch::missing_instance_of;
use super::retyped::Reader;
use super::{
    named_type, primitive_type_is, type_surface_expression, PureExpressionContext,
    SurfaceExpressionAnalysis,
};
use crate::typed::pure_issues::{ExpectedBy, PureCallIssue, RangeIssue, SavedConflict};
use crate::typed::semantic_types::{semantic_values_have_same_identity, SemanticValueType};
use crate::typed::type_ref::{inferred_type_from_expr, typed_type_contains_hole};

pub(super) fn type_binary(
    operator: &str,
    operator_span: ByteSpan,
    left: &SurfaceExpr,
    right: &SurfaceExpr,
    span: ByteSpan,
    context: &PureExpressionContext<'_>,
) -> SurfaceExpressionAnalysis {
    if operator == ":" {
        return super::cons::type_cons(left, right, span, context);
    }
    if operator == "??" {
        return super::fallback::type_fallback(left, right, span, context);
    }
    if let Some(known) = &context.retyped {
        if known.holds(Reader::Comparison, span, context) {
            return known.analysis(Reader::Comparison, span, context);
        }
    }
    let operand_context = operand_context(operator, context);
    let left_span = left.span();
    let right_span = right.span();
    let solved = solve_open_operands(operator, left, right, context);
    let (left_expected, right_expected) = match &solved {
        Some(Some((left, right))) => (left.clone(), right.clone()),
        _ => (None, None),
    };
    // Both sides open but unifiable (`w == Nothing`): the ambiguity is the
    // missing instance below, as for `Nothing == Nothing`, not a mismatch.
    let unified_open = matches!(&solved, Some(Some((None, None))));
    let (left_source, right_source) = (left, right);
    let mut left =
        type_surface_expression(left_source, &operand_context.with_expected(left_expected));
    let mut right =
        type_surface_expression(right_source, &operand_context.with_expected(right_expected));
    let retyped = type_open_operands(
        operator,
        [left_source, right_source],
        [&mut left, &mut right],
        context.expected(),
        &operand_context,
    );
    let left_value_type = value_type(&left);
    let right_value_type = value_type(&right);
    let left_type = left_value_type.type_ref.clone();
    let right_type = right_value_type.type_ref.clone();
    let left_evidence_type = context.evidence_type(&left_value_type);
    let right_evidence_type = context.evidence_type(&right_value_type);
    let mut missing_instance = None;
    let mut arithmetic_output_identity = None;
    let standard = standard_operator(operator);
    let (result_type, evidence) = if let Some(standard) =
        standard.filter(|operator| operator.kind == StandardOperatorKind::Arithmetic)
    {
        // An open operand matches every instance, so one that happens to be in
        // scope must not fix its type.
        if left_type == TypedType::Hole || right_type == TypedType::Hole {
            missing_instance = unfilled_arithmetic(
                standard.trait_name,
                operator_span,
                [&left, &right],
                context.expected(),
            );
            (TypedType::Hole, Vec::new())
        } else {
            match context.select_binary_operator_evidence(
                standard.trait_name,
                left_evidence_type.clone(),
                right_evidence_type.clone(),
            ) {
                Ok((output, evidence)) => {
                    arithmetic_output_identity = Some(output.key);
                    (output.type_ref, vec![evidence])
                }
                Err(constraint) => {
                    missing_instance = Some(PureCallIssue::MissingInstance {
                        scoped: context.scoped_evidence(),
                        callee: operator_span,
                        constraint,
                        unfixed_arguments: false,
                    });
                    (TypedType::Hole, Vec::new())
                }
            }
        }
    } else if let Some(standard) = standard.filter(|operator| {
        matches!(
            operator.kind,
            StandardOperatorKind::Equality | StandardOperatorKind::Comparison
        )
    }) {
        // An annotation and a constructor may spell the same checked owner
        // differently. Compare resolved identities and scoped arguments before
        // selecting evidence; equal display names cannot prove nominal identity.
        if left_type != TypedType::Hole
            && right_type != TypedType::Hole
            && !unified_open
            && !semantic_values_have_same_identity(&left_value_type, &right_value_type)
        {
            missing_instance = Some(PureCallIssue::operand(
                right_span,
                1,
                ExpectedBy::Operand(left_span),
                &left_value_type,
                &right_value_type,
            ));
            (TypedType::Hole, Vec::new())
        } else {
            match select_operand_evidence(
                standard.trait_name,
                &left_evidence_type,
                &right_evidence_type,
                context,
            ) {
                Ok(evidence) => (named_type("Bool"), vec![evidence]),
                Err(constraint) => {
                    missing_instance = Some(missing_instance_of(
                        &[
                            (left_span, &left_value_type),
                            (right_span, &right_value_type),
                        ],
                        operator_span,
                        constraint,
                        context,
                    ));
                    (TypedType::Hole, Vec::new())
                }
            }
        }
    } else if matches!(operator, "&&" | "||") {
        let bool_type = named_type("Bool");
        missing_instance = if left_type != TypedType::Hole
            && !primitive_type_is(&left_type, &left.semantic_type, "Bool")
        {
            Some(PureCallIssue::bool_operand(
                left_span,
                0,
                operator_span,
                &left_value_type,
                context.resolution,
            ))
        } else if right_type != TypedType::Hole
            && !primitive_type_is(&right_type, &right.semantic_type, "Bool")
        {
            Some(PureCallIssue::bool_operand(
                right_span,
                1,
                operator_span,
                &right_value_type,
                context.resolution,
            ))
        } else {
            None
        };
        (bool_type, Vec::new())
    } else {
        let result_type = binary_result_type(operator, &left, &right);
        (result_type, Vec::new())
    };
    let range_issue = range_issue(
        (operator, operator_span),
        [left_span, right_span],
        [&left, &right],
        context,
    );
    let semantic_type = if missing_instance.is_some() || result_type == TypedType::Hole {
        crate::typed::semantic_types::SemanticTypeKey::Invalid
    } else if let Some(key) = arithmetic_output_identity {
        key
    } else if standard.is_some_and(|operator| {
        matches!(
            operator.kind,
            StandardOperatorKind::Equality | StandardOperatorKind::Comparison
        )
    }) || matches!(operator, "&&" | "||")
    {
        crate::typed::semantic_types::SemanticTypeKey::Other
    } else {
        context.semantic_value_from_typed_type(&result_type).key
    };
    let mut result = SurfaceExpressionAnalysis::valid_with_semantic_type(
        TypedExpr::Binary {
            operator: operator.to_owned(),
            left: boxed_operand(&left),
            right: boxed_operand(&right),
            evidence,
            type_ref: result_type,
            origin: span,
        },
        semantic_type,
    );
    result.merge_issues_from(left);
    result.merge_issues_from(right);
    result.range_issue = result.range_issue.or(range_issue.map(Box::new));
    result.pure_call_issue = result.pure_call_issue.or(missing_instance);
    if retyped {
        if let Some(known) = &operand_context.retyped {
            known.record(Reader::Comparison, span, context, &result);
        }
    }
    result
}

/// Kept out of `type_binary`, whose frame repeats at every level of a nested
/// expression and would hold the copy.
#[inline(never)]
fn boxed_operand(operand: &SurfaceExpressionAnalysis) -> Box<TypedExpr> {
    Box::new(operand.value.clone())
}

#[inline(never)]
fn operand_context<'a>(
    operator: &str,
    context: &PureExpressionContext<'a>,
) -> PureExpressionContext<'a> {
    let mut operands = context.without_expected();
    if is_comparison(operator) {
        operands.retyped.get_or_insert_default();
    }
    operands
}

fn is_comparison(operator: &str) -> bool {
    standard_operator(operator).is_some_and(|operator| {
        matches!(
            operator.kind,
            StandardOperatorKind::Equality | StandardOperatorKind::Comparison
        )
    })
}

/// `Nothing == Just 1`, `w == Just 1` after `let w = Nothing`, or
/// `maps.empty () == known`: an open operand takes its type from the other
/// side, solved together. The outer `None` means that no operand can be open.
#[inline(never)]
#[allow(clippy::type_complexity)]
fn solve_open_operands(
    operator: &str,
    left: &SurfaceExpr,
    right: &SurfaceExpr,
    context: &PureExpressionContext<'_>,
) -> Option<Option<(Option<SemanticValueType>, Option<SemanticValueType>)>> {
    use super::let_inference::{calls_generic_function, infer_binary_operands, names_open_value};
    let standard = standard_operator(operator)?;
    let opens = |operand| {
        names_open_value(operand, context)
            || is_comparison(operator) && calls_generic_function(operand, context)
    };
    (opens(left) || opens(right)).then(|| infer_binary_operands(standard, left, right, context))
}

/// `y > 1` after `y <- Nothing`: nothing but the other operand fixes the type
/// of `y`, so types it again with that type. Returns whether a comparison did
/// so. Kept out of `type_binary`, whose frame repeats at every level of a
/// nested expression.
#[inline(never)]
fn type_open_operands(
    operator: &str,
    sources: [&SurfaceExpr; 2],
    [left, right]: [&mut SurfaceExpressionAnalysis; 2],
    expected: Option<&SemanticValueType>,
    context: &PureExpressionContext<'_>,
) -> bool {
    if !is_comparison(operator) {
        if let Some(expected) = expected {
            type_open_arithmetic(operator, sources, [left, right], expected, context);
        }
        return false;
    }
    let mut retyped = false;
    let types = [value_type(left), value_type(right)];
    // `y + 1 == 2.5`: no operand can make up for the `Eq` that `Float` lacks,
    // so leave them open and let the comparison report that.
    let comparable = |filled: &SemanticValueType| {
        let operand = context.evidence_type(filled);
        standard_operator(operator).is_some_and(|standard| {
            context
                .select_binary_same_type_evidence(standard.trait_name, operand.clone(), operand)
                .is_ok()
        })
    };
    // An operand with an error stays open for that reason. Typing it again
    // would double the work at every level around it.
    if !left.has_issues() {
        if let Some(filled) = filled_from(&types[0], &types[1], context).filter(comparable) {
            *left = type_surface_expression(sources[0], &context.with_expected(Some(filled)));
            retyped = true;
        }
    }
    if !right.has_issues() {
        if let Some(filled) = filled_from(&types[1], &types[0], context).filter(comparable) {
            *right = type_surface_expression(sources[1], &context.with_expected(Some(filled)));
            retyped = true;
        }
    }
    retyped |= retype_literal(sources[0], left, right, &comparable, context);
    retyped |= retype_literal(sources[1], right, left, &comparable, context);
    retyped
}

/// `a == { m: Nothing }` or `a == []`: a literal that does not have the type of
/// the other operand by itself is typed again with that type, and keeps the
/// result only if it fits. Returns whether it was typed again.
#[inline(never)]
fn retype_literal(
    source: &SurfaceExpr,
    operand: &mut SurfaceExpressionAnalysis,
    other: &SurfaceExpressionAnalysis,
    comparable: &dyn Fn(&SemanticValueType) -> bool,
    context: &PureExpressionContext<'_>,
) -> bool {
    if other.has_issues() || !is_collection_literal(source) {
        return false;
    }
    let known = value_type(other);
    if typed_type_contains_hole(&super::monad_do::unfixed_as_hole(
        known.type_ref.clone(),
        context,
    )) || !operand.has_issues()
        && semantic_values_have_same_identity(&value_type(operand), &known)
        || !literal_shows_fields(source, &known.type_ref, context)
        || !comparable(&known)
    {
        return false;
    }
    let mut retyped = type_surface_expression(source, &context.with_expected(Some(known.clone())));
    // `{ y: 1 }` does not name the optional field of `{ f?: Int, y: Int }`.
    super::hidden_fields::take_fixed_type(&mut retyped, &known, None);
    if !retyped.has_issues() && semantic_values_have_same_identity(&value_type(&retyped), &known) {
        *operand = retyped;
    }
    true
}

fn is_collection_literal(source: &SurfaceExpr) -> bool {
    match source {
        SurfaceExpr::Grouped { value, .. } => is_collection_literal(value),
        SurfaceExpr::Record { .. }
        | SurfaceExpr::Tuple { .. }
        | SurfaceExpr::Array { .. }
        | SurfaceExpr::List { .. } => true,
        _ => false,
    }
}

/// Whether the literal gives the other type everything that it holds. An
/// expected type would hide the fields that the other type does not have, and
/// the comparison would ignore them: `[o] == [{ y: 1 }]` must not, when `o` has
/// more fields than `y`.
fn literal_shows_fields(
    source: &SurfaceExpr,
    known: &TypedType,
    context: &PureExpressionContext<'_>,
) -> bool {
    match (source, known) {
        (SurfaceExpr::Grouped { value, .. }, _) => literal_shows_fields(value, known, context),
        (SurfaceExpr::Record { items, .. }, TypedType::Record { fields, .. }) => {
            items.iter().all(|item| match item {
                SurfaceRecordItem::Field { name, value, .. } => fields
                    .iter()
                    .find(|field| field.name == *name)
                    .is_some_and(|field| literal_shows_fields(value, &field.type_ref, context)),
                SurfaceRecordItem::Spread { .. } => false,
            })
        }
        (SurfaceExpr::Tuple { elements, .. }, TypedType::Tuple { elements: known }) => elements
            .iter()
            .zip(known)
            .all(|(element, known)| literal_shows_fields(element, known, context)),
        (
            SurfaceExpr::Array { elements, .. } | SurfaceExpr::List { elements, .. },
            TypedType::Named { arguments, .. },
        ) => arguments.first().is_some_and(|known| {
            elements
                .iter()
                .all(|element| literal_shows_fields(element, known, context))
        }),
        _ => has_type_by_itself(source, known, context),
    }
}

/// Whether a part that is no literal has the other type without an expected
/// one, apart from what it leaves open, such as the `A` of `Nothing`.
fn has_type_by_itself(
    source: &SurfaceExpr,
    known: &TypedType,
    context: &PureExpressionContext<'_>,
) -> bool {
    let known = context.semantic_value_from_typed_type(known);
    if !holds_record(&known.type_ref) {
        return true;
    }
    let own = type_surface_expression(source, &context.without_expected());
    let open = super::monad_do::unfixed_as_hole(value_type(&own).type_ref, context);
    let filled = super::application::fill_holes(&open, &known.type_ref);
    !own.has_issues()
        && semantic_values_have_same_identity(
            &context.semantic_value_from_typed_type(&filled),
            &known,
        )
}

fn holds_record(type_ref: &TypedType) -> bool {
    match type_ref {
        TypedType::Record { .. } => true,
        TypedType::Named { arguments, .. } | TypedType::ExternalNamed { arguments, .. } => {
            arguments.iter().any(holds_record)
        }
        TypedType::Tuple { elements } => elements.iter().any(holds_record),
        TypedType::Function { parameter, result } => {
            holds_record(parameter) || holds_record(result)
        }
        _ => false,
    }
}

/// `y + 1` where an `Int` is expected: an open operand takes the type of the
/// other one, or the expected type, if the operator then gives the expected
/// type. Otherwise it stays open.
fn type_open_arithmetic(
    operator: &str,
    sources: [&SurfaceExpr; 2],
    [left, right]: [&mut SurfaceExpressionAnalysis; 2],
    expected: &SemanticValueType,
    context: &PureExpressionContext<'_>,
) {
    let Some(standard) = standard_operator(operator)
        .filter(|operator| operator.kind == StandardOperatorKind::Arithmetic)
    else {
        return;
    };
    let types = [value_type(left), value_type(right)];
    let open = types
        .each_ref()
        .map(|operand| operand.type_ref == TypedType::Hole);
    if left.has_issues()
        || right.has_issues()
        || open == [false, false]
        || typed_type_contains_hole(&expected.type_ref)
    {
        return;
    }
    // The other operand first: `y + 1` is an `Int` sum. Then the expected type,
    // for an instance such as `Add<Meters, Int, Meters>`.
    let filled = [&types[1], &types[0], expected]
        .into_iter()
        .find(|candidate| {
            if typed_type_contains_hole(&candidate.type_ref) {
                return false;
            }
            let side = |index: usize| {
                context.evidence_type(if open[index] {
                    candidate
                } else {
                    &types[index]
                })
            };
            context
                .select_binary_operator_evidence(standard.trait_name, side(0), side(1))
                .is_ok_and(|(output, _)| semantic_values_have_same_identity(&output, expected))
        });
    let Some(filled) = filled else {
        return;
    };
    let operand_context = context.with_expected(Some(filled.clone()));
    if open[0] {
        *left = type_surface_expression(sources[0], &operand_context);
    }
    if open[1] {
        *right = type_surface_expression(sources[1], &operand_context);
    }
}

/// `y + 1` where a `String` is expected: `type_open_arithmetic` found no type
/// for the open operand, so no instance gives what the expression needs.
#[inline(never)]
fn unfilled_arithmetic(
    trait_name: &str,
    operator: ByteSpan,
    operands: [&SurfaceExpressionAnalysis; 2],
    expected: Option<&SemanticValueType>,
) -> Option<PureCallIssue> {
    expected.filter(|expected| !typed_type_contains_hole(&expected.type_ref))?;
    if operands.iter().any(|operand| operand.has_issues()) {
        return None;
    }
    Some(PureCallIssue::MissingInstance {
        scoped: Vec::new(),
        callee: operator,
        constraint: crate::TypedConstraint {
            name: trait_name.to_owned(),
            arguments: operands.map(|operand| value_type(operand).type_ref).into(),
        },
        unfixed_arguments: true,
    })
}

/// An operand that name resolution reports stays open. The other one still
/// says which instance the operator needs.
#[inline(never)]
fn select_operand_evidence(
    trait_name: &str,
    left: &TypedType,
    right: &TypedType,
    context: &PureExpressionContext<'_>,
) -> Result<crate::TypedCallEvidence, crate::TypedConstraint> {
    let known = |operand: &TypedType, other: &TypedType| {
        if *operand == TypedType::Hole {
            other.clone()
        } else {
            operand.clone()
        }
    };
    context.select_binary_same_type_evidence(trait_name, known(left, right), known(right, left))
}

fn value_type(analysis: &SurfaceExpressionAnalysis) -> SemanticValueType {
    SemanticValueType {
        type_ref: inferred_type_from_expr(&analysis.value),
        key: analysis.semantic_type.clone(),
    }
}

/// The type of `operand` with the parts that nothing fixes taken from `other`.
/// `None` when it has no such part, or when `other` leaves one open too.
fn filled_from(
    operand: &SemanticValueType,
    other: &SemanticValueType,
    context: &PureExpressionContext<'_>,
) -> Option<SemanticValueType> {
    if operand.type_ref == TypedType::Hole {
        return (!typed_type_contains_hole(&other.type_ref)).then(|| other.clone());
    }
    // `Just y` keeps the type parameter of `Just` in place of the type of `y`.
    let open = super::monad_do::unfixed_as_hole(operand.type_ref.clone(), context);
    if !typed_type_contains_hole(&open) {
        return None;
    }
    let known = super::monad_do::unfixed_as_hole(other.type_ref.clone(), context);
    let filled = super::application::fill_holes(&open, &known);
    (!typed_type_contains_hole(&filled)).then(|| context.semantic_value_from_typed_type(&filled))
}

fn binary_result_type(
    operator: &str,
    left: &SurfaceExpressionAnalysis,
    right: &SurfaceExpressionAnalysis,
) -> TypedType {
    let both = |primitive| operand_is(left, primitive) && operand_is(right, primitive);
    let operand = || inferred_type_from_expr(&left.value);
    match operator {
        ".." | "..=" if both("Int") => TypedType::Named {
            name: "Range".to_owned(),
            arguments: vec![operand()],
        },
        "+" | "-" | "*" | "/" | "%" | "**" if both("Int") => operand(),
        "+" if both("String") => operand(),
        _ => TypedType::Hole,
    }
}

fn operand_is(operand: &SurfaceExpressionAnalysis, primitive: &str) -> bool {
    primitive_type_is(
        &inferred_type_from_expr(&operand.value),
        &operand.semantic_type,
        primitive,
    )
}

// Out of the frames of the recursion over nested operators.
#[inline(never)]
fn range_issue(
    (operator, operator_span): (&str, ByteSpan),
    spans: [ByteSpan; 2],
    operands: [&SurfaceExpressionAnalysis; 2],
    context: &PureExpressionContext<'_>,
) -> Option<RangeIssue> {
    if !matches!(operator, ".." | "..=") {
        return None;
    }
    ["start", "end"]
        .into_iter()
        .zip(spans)
        .zip(operands)
        .find(|(_, operand)| !operand_is(operand, "Int"))
        .map(|((position, endpoint), operand)| {
            let actual = inferred_type_from_expr(&operand.value);
            RangeIssue {
                position,
                conflict: SavedConflict::primitive(
                    "Int",
                    ("operator", operator_span),
                    ("operand", endpoint),
                    &actual,
                    context.resolution,
                ),
                actual,
            }
        })
}
