//! Drops the fields that a wider record type would show again.
//!
//! A value of type `{ y: Int }` may hold any other field, such as `x: 1`. The
//! type is a subtype of `{ x?: String, y: Int }`, which would read that `x` as
//! a `String`. A value that takes such a type is rebuilt from the fields that
//! its earlier type shows.

use super::open_branch::checked_value;
use super::{PureExpressionContext, SurfaceExpressionAnalysis};
use crate::typed::effect_analysis::expression_origin;
use crate::typed::functions::is_effect_or_stream;
use crate::typed::semantic_types::{
    is_standard_never_value, semantic_values_are_compatible, semantic_values_have_same_identity,
    SemanticValueType,
};
use crate::typed::type_ref::{inferred_type_from_expr, typed_type_contains_hole};
use crate::{
    SymbolId, TypedBlockStatement, TypedExpr, TypedParameter, TypedPattern, TypedRecordValueItem,
    TypedType,
};
use seseragi_syntax::{ByteSpan, SurfaceExpr};

/// Whether the value was rebuilt, and now has the `expected` type.
#[inline(never)]
pub(super) fn drop_hidden_fields(
    analysis: &mut SurfaceExpressionAnalysis,
    expected: Option<&SemanticValueType>,
) -> bool {
    let Some(expected) = expected else {
        return false;
    };
    if !shows_new_field(
        &expected.type_ref,
        &inferred_type_from_expr(&analysis.value),
    ) || holds_only_typed_fields(&analysis.value)
        || analysis.has_issues()
    {
        return false;
    }
    let actual = SemanticValueType {
        type_ref: inferred_type_from_expr(&analysis.value),
        key: analysis.semantic_type.clone(),
    };
    if !semantic_values_are_compatible(expected, &actual) {
        return false;
    }
    let origin = expression_origin(&analysis.value);
    let value = std::mem::replace(
        &mut analysis.value,
        TypedExpr::Unit {
            type_ref: expected.type_ref.clone(),
            origin,
        },
    );
    analysis.value = rebuild(value, &expected.type_ref, origin, 0, shows_new_field);
    analysis.semantic_type = expected.key.clone();
    true
}

/// Whether the expression may keep its own type until the call around it has
/// fixed the expected one.
pub(super) fn keeps_own_type(mut expression: &SurfaceExpr) -> bool {
    while let SurfaceExpr::Grouped { value, .. } = expression {
        expression = value;
    }
    matches!(
        expression,
        SurfaceExpr::Name { .. }
            | SurfaceExpr::Member { .. }
            | SurfaceExpr::Application { .. }
            | SurfaceExpr::If { .. }
            | SurfaceExpr::Match { .. }
            | SurfaceExpr::Block { .. }
    )
}

/// Whether some value could show a new field when it takes the `expected` type.
/// Most expected types hold no such record, and then nothing else is checked.
pub(super) fn may_show_new_field(expected: Option<&SemanticValueType>) -> bool {
    /// `read` is whether the program reads this part of the value, rather than
    /// passes it to the value.
    fn holds_record(expected: &TypedType, read: bool) -> bool {
        match expected {
            TypedType::Record { fields, .. } => !read || fields.iter().any(|field| field.optional),
            TypedType::Function { parameter, result } => {
                holds_record(parameter, !read) || holds_record(result, read)
            }
            TypedType::Tuple { elements } => {
                elements.iter().any(|element| holds_record(element, read))
            }
            _ => false,
        }
    }
    expected.is_some_and(|expected| holds_record(&expected.type_ref, true))
}

/// Whether reading a value of type `actual` as `expected` can find a field
/// that `actual` does not mention.
fn shows_new_field(expected: &TypedType, actual: &TypedType) -> bool {
    match (expected, actual) {
        (
            TypedType::Record {
                fields: expected, ..
            },
            TypedType::Record { fields: actual, .. },
        ) => expected
            .iter()
            .any(|field| field.optional && !actual.iter().any(|item| item.name == field.name)),
        (
            TypedType::Function {
                parameter: expected_parameter,
                result: expected_result,
            },
            TypedType::Function { parameter, result },
        ) => {
            shows_new_field(parameter, expected_parameter)
                || shows_new_field(expected_result, result)
        }
        (TypedType::Tuple { elements: expected }, TypedType::Tuple { elements: actual }) => {
            expected.len() == actual.len()
                && expected
                    .iter()
                    .zip(actual)
                    .any(|(expected, actual)| shows_new_field(expected, actual))
        }
        _ => false,
    }
}

/// A record literal holds exactly the fields of its type, so nothing is hidden.
fn holds_only_typed_fields(value: &TypedExpr) -> bool {
    match value {
        TypedExpr::Record { .. } => true,
        TypedExpr::Block { result, .. } => holds_only_typed_fields(result),
        TypedExpr::If {
            then_branch,
            else_branch,
            ..
        } => holds_only_typed_fields(then_branch) && holds_only_typed_fields(else_branch),
        TypedExpr::Match { arms, .. } => arms.iter().all(|arm| holds_only_typed_fields(&arm.body)),
        _ => false,
    }
}

/// Gives an argument or a field the type that the whole call fixed for it.
/// Returns whether its type changed. Targets may compare the two types, so a
/// record literal must not keep `{ y: Int }` where `{ x?: String, y: Int }` is
/// expected. A `declared` type without type parameters for records fixes
/// nothing, and the record is passed on without a copy.
pub(super) fn take_fixed_type(
    analysis: &mut SurfaceExpressionAnalysis,
    expected: &SemanticValueType,
    declared: Option<&TypedType>,
) -> bool {
    drop_hidden_fields(analysis, Some(expected))
        || (declared.is_none_or(|declared| fixes_record(declared, &expected.type_ref))
            && convert_records(analysis, expected))
}

/// Whether a type parameter of `declared` stands for a record. A parameter that
/// is declared as a record, such as the attributes of an HTML element, takes a
/// literal with fewer fields as it is.
fn fixes_record(declared: &TypedType, fixed: &TypedType) -> bool {
    match (declared, fixed) {
        (
            TypedType::Record {
                fields: declared, ..
            },
            TypedType::Record { fields: fixed, .. },
        ) => declared.iter().any(|field| {
            fixed
                .iter()
                .find(|item| item.name == field.name)
                .is_some_and(|item| fixes_record(&field.type_ref, &item.type_ref))
        }),
        (TypedType::Tuple { elements: declared }, TypedType::Tuple { elements: fixed }) => declared
            .iter()
            .zip(fixed)
            .any(|(declared, fixed)| fixes_record(declared, fixed)),
        (_, TypedType::Record { .. } | TypedType::Tuple { .. }) => true,
        _ => false,
    }
}

/// Gives the value of a record field the declared type of the field, where the
/// value lacks only optional fields. A field that the declared type does not
/// have stays a mismatch: the type of a field has no subtypes (spec 2.6).
pub(super) fn take_field_type(
    analysis: &mut SurfaceExpressionAnalysis,
    declared: &SemanticValueType,
) {
    if lacks_only_fields(
        &declared.type_ref,
        &inferred_type_from_expr(&analysis.value),
    ) {
        convert_records(analysis, declared);
    }
}

fn lacks_only_fields(declared: &TypedType, actual: &TypedType) -> bool {
    match (declared, actual) {
        (TypedType::Tuple { elements: declared }, TypedType::Tuple { elements: actual }) => {
            declared.len() == actual.len()
                && declared.iter().zip(actual).all(|(declared, actual)| {
                    declared == actual || lacks_only_fields(declared, actual)
                })
        }
        _ => mentions_every_field(declared, actual),
    }
}

/// Gives a literal the expected type, and copies any other record whose type
/// differs from it, such as `x: Int` where `x?: Int` is expected.
#[inline(never)]
fn convert_records(analysis: &mut SurfaceExpressionAnalysis, expected: &SemanticValueType) -> bool {
    let actual = SemanticValueType {
        type_ref: inferred_type_from_expr(&analysis.value),
        key: analysis.semantic_type.clone(),
    };
    if analysis.has_issues()
        || !holds_other_record(&expected.type_ref, &actual.type_ref)
        || !semantic_values_are_compatible(expected, &actual)
    {
        return false;
    }
    if holds_only_typed_fields(&analysis.value)
        && mentions_every_field(&expected.type_ref, &actual.type_ref)
    {
        retype(&mut analysis.value, &expected.type_ref);
    } else {
        let origin = expression_origin(&analysis.value);
        let value = std::mem::replace(
            &mut analysis.value,
            TypedExpr::Unit {
                type_ref: expected.type_ref.clone(),
                origin,
            },
        );
        analysis.value = rebuild(value, &expected.type_ref, origin, 0, holds_other_record);
    }
    analysis.semantic_type = expected.key.clone();
    true
}

/// Whether the two types hold records with different fields. Functions are
/// left alone.
fn holds_other_record(expected: &TypedType, actual: &TypedType) -> bool {
    match (expected, actual) {
        (
            TypedType::Record {
                fields: expected, ..
            },
            TypedType::Record { fields: actual, .. },
        ) => {
            expected.len() != actual.len()
                || expected.iter().any(|field| {
                    !actual
                        .iter()
                        .any(|item| item.name == field.name && item.optional == field.optional)
                })
        }
        (TypedType::Tuple { elements: expected }, TypedType::Tuple { elements: actual }) => {
            expected.len() == actual.len()
                && expected
                    .iter()
                    .zip(actual)
                    .any(|(expected, actual)| holds_other_record(expected, actual))
        }
        _ => false,
    }
}

fn mentions_every_field(expected: &TypedType, actual: &TypedType) -> bool {
    match (expected, actual) {
        (
            TypedType::Record {
                fields: expected, ..
            },
            TypedType::Record { fields: actual, .. },
        ) => actual
            .iter()
            .all(|field| expected.iter().any(|item| item.name == field.name)),
        _ => false,
    }
}

fn retype_literal(analysis: &mut SurfaceExpressionAnalysis, expected: &SemanticValueType) -> bool {
    let actual = SemanticValueType {
        type_ref: inferred_type_from_expr(&analysis.value),
        key: analysis.semantic_type.clone(),
    };
    let takes = !analysis.has_issues()
        && shows_new_field(&expected.type_ref, &actual.type_ref)
        && holds_only_typed_fields(&analysis.value)
        && semantic_values_are_compatible(expected, &actual);
    if takes {
        retype(&mut analysis.value, &expected.type_ref);
        analysis.semantic_type = expected.key.clone();
    }
    takes
}

/// Gives `branches` that differ the expected type, where each one fits it. The
/// branches must agree, but `{ y: 1 }` and `{ f: 1, y: 1 }` are both values of
/// `{ f?: Int, y: Int }`. Effects join their channels instead.
pub(super) fn agree_on_expected_type(
    branches: &mut [SurfaceExpressionAnalysis],
    context: &PureExpressionContext<'_>,
) {
    let Some(expected) = context.expected().filter(|expected| {
        !typed_type_contains_hole(&expected.type_ref) && !is_effect_or_stream(&expected.type_ref)
    }) else {
        return;
    };
    let values = branches.iter().map(checked_value).collect::<Vec<_>>();
    let agree = values
        .windows(2)
        .all(|pair| semantic_values_have_same_identity(&pair[0], &pair[1]));
    let fits = |value: &SemanticValueType| {
        is_standard_never_value(value)
            || !typed_type_contains_hole(&value.type_ref)
                && semantic_values_are_compatible(expected, value)
    };
    if agree || !values.iter().all(fits) {
        return;
    }
    for branch in branches {
        convert_records(branch, expected);
    }
}

/// Gives the record literals among `branches` the expected type when another
/// branch has it. The branches must agree, and `r` in `if b then { y: 1 } else r`
/// may have been rebuilt to the expected type.
pub(super) fn agree_on_shown_fields(
    branches: &mut [SurfaceExpressionAnalysis],
    context: &PureExpressionContext<'_>,
) {
    let Some(expected) = context
        .expected()
        .filter(|expected| may_show_new_field(Some(expected)))
    else {
        return;
    };
    let type_of = |branch: &SurfaceExpressionAnalysis| SemanticValueType {
        type_ref: inferred_type_from_expr(&branch.value),
        key: branch.semantic_type.clone(),
    };
    if context.expected_may_change {
        // Branches that agree can wait for the call to fix the type.
        let first = branches.first().map(type_of);
        if branches.iter().all(|branch| Some(type_of(branch)) == first) {
            return;
        }
        for branch in &mut *branches {
            drop_hidden_fields(branch, Some(expected));
        }
    }
    if !branches.iter().any(|branch| type_of(branch) == *expected) {
        return;
    }
    for branch in branches {
        retype_literal(branch, expected);
    }
}

fn retype(value: &mut TypedExpr, expected: &TypedType) {
    match value {
        TypedExpr::Block { result, .. } => retype(result, expected),
        TypedExpr::If {
            then_branch,
            else_branch,
            ..
        } => {
            retype(then_branch, expected);
            retype(else_branch, expected);
        }
        TypedExpr::Match { arms, .. } => {
            for arm in arms {
                retype(&mut arm.body, expected);
            }
        }
        _ => {}
    }
    if let Some(type_ref) = value.value_type_mut() {
        *type_ref = expected.clone();
    }
}

/// Gives the value the expected type where `differs` says that the types differ.
fn rebuild(
    value: TypedExpr,
    expected: &TypedType,
    origin: ByteSpan,
    depth: usize,
    differs: fn(&TypedType, &TypedType) -> bool,
) -> TypedExpr {
    let actual = inferred_type_from_expr(&value);
    if !differs(expected, &actual) {
        return value;
    }
    if holds_only_typed_fields(&value) && mentions_every_field(expected, &actual) {
        let mut value = value;
        retype(&mut value, expected);
        return value;
    }
    match (expected, actual) {
        (TypedType::Record { .. }, _) => TypedExpr::Record {
            items: vec![TypedRecordValueItem::Spread { value, origin }],
            type_ref: expected.clone(),
            origin,
        },
        (
            TypedType::Function { parameter, result },
            TypedType::Function {
                parameter: actual_parameter,
                result: actual_result,
            },
        ) => named(value, origin, depth, |function| {
            // The call may not have fixed the expected parameter yet. The one of
            // the function itself is known, and says the same unless it would
            // show a field again.
            let parameter = if shows_new_field(&actual_parameter, parameter) {
                &**parameter
            } else {
                &*actual_parameter
            };
            let name = fresh("argument", origin, depth);
            let argument = rebuild(
                variable(&name, parameter, origin),
                &actual_parameter,
                origin,
                depth + 1,
                differs,
            );
            let call = TypedExpr::Call {
                callee: function.to_owned(),
                arguments: vec![argument],
                callee_signature: None,
                evidence: Vec::new(),
                deferred_evidence_parameters: Vec::new(),
                deferred_evidence_type_constructor_parameters: Vec::new(),
                evidence_argument_index: None,
                trait_dispatch: None,
                type_ref: *actual_result,
                origin,
            };
            TypedExpr::Lambda {
                parameter: TypedParameter::Named {
                    name,
                    type_ref: parameter.clone(),
                    origin,
                },
                body: Box::new(rebuild(call, result, origin, depth + 1, differs)),
                type_ref: expected.clone(),
                origin,
            }
        }),
        (TypedType::Tuple { elements }, TypedType::Tuple { elements: actual }) => {
            if let TypedExpr::Tuple {
                elements: values, ..
            } = value
            {
                return TypedExpr::Tuple {
                    elements: values
                        .into_iter()
                        .zip(elements)
                        .map(|(value, expected)| {
                            rebuild(value, expected, origin, depth + 1, differs)
                        })
                        .collect(),
                    type_ref: expected.clone(),
                    origin,
                };
            }
            let names = (0..actual.len())
                .map(|index| fresh(&format!("element{index}"), origin, depth))
                .collect::<Vec<_>>();
            let pattern = TypedPattern::Tuple {
                elements: names
                    .iter()
                    .zip(&actual)
                    .map(|(name, type_ref)| binding(name, type_ref, origin))
                    .collect(),
                type_ref: TypedType::Tuple {
                    elements: actual.clone(),
                },
                origin,
            };
            let result = TypedExpr::Tuple {
                elements: names
                    .iter()
                    .zip(&actual)
                    .zip(elements)
                    .map(|((name, actual), expected)| {
                        rebuild(
                            variable(name, actual, origin),
                            expected,
                            origin,
                            depth + 1,
                            differs,
                        )
                    })
                    .collect(),
                type_ref: expected.clone(),
                origin,
            };
            bind(pattern, value, result, origin)
        }
        _ => value,
    }
}

/// Gives a function value a name to call it by, and evaluates it once.
fn named(
    value: TypedExpr,
    origin: ByteSpan,
    depth: usize,
    body: impl FnOnce(&str) -> TypedExpr,
) -> TypedExpr {
    let name = fresh("function", origin, depth);
    let pattern = binding(&name, &inferred_type_from_expr(&value), origin);
    let result = body(&name);
    bind(pattern, value, result, origin)
}

fn bind(pattern: TypedPattern, value: TypedExpr, result: TypedExpr, origin: ByteSpan) -> TypedExpr {
    let type_ref = inferred_type_from_expr(&result);
    TypedExpr::Block {
        statements: vec![TypedBlockStatement::Let {
            constraints: Vec::new(),
            constraint_identities: Vec::new(),
            type_parameters: Vec::new(),
            pattern,
            value,
            origin,
        }],
        result: Box::new(result),
        type_ref,
        origin,
    }
}

fn fresh(role: &str, origin: ByteSpan, depth: usize) -> String {
    format!("ssrg_{role}_{}_{}_{depth}", origin.start, origin.end)
}

fn variable(name: &str, type_ref: &TypedType, origin: ByteSpan) -> TypedExpr {
    TypedExpr::Variable {
        name: name.to_owned(),
        callable_signature: None,
        evidence: Vec::new(),
        type_ref: type_ref.clone(),
        origin,
    }
}

fn binding(name: &str, type_ref: &TypedType, origin: ByteSpan) -> TypedPattern {
    TypedPattern::Binding {
        // The name is not in the source, so no resolved symbol stands for it.
        symbol: SymbolId(u32::MAX),
        name: name.to_owned(),
        type_ref: type_ref.clone(),
        origin,
    }
}
