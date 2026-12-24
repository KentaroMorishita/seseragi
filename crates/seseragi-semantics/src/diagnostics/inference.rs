//! The pair of constraints behind a type mismatch, for `lint --explain`
//! (spec 12.14). Type checking found the mismatch; nothing is inferred again.

use seseragi_syntax::{ByteSpan, InferenceConflict, InferenceConstraint, InferenceExplanation};

use super::type_labels::TypeScope;
use crate::typed::{ExpectedBy, PatternConflict, PureCallIssue, SavedConflict};
use crate::{TypeRenderOptions, TypedType};

/// One side of a conflict. More than one type means that any of them fits.
pub(super) struct Side<'a> {
    pub(super) rule: String,
    pub(super) span: ByteSpan,
    pub(super) types: &'a [TypedType],
}

impl<'a> Side<'a> {
    pub(super) fn new(rule: impl Into<String>, span: ByteSpan, type_ref: &'a TypedType) -> Self {
        Self {
            rule: rule.into(),
            span,
            types: std::slice::from_ref(type_ref),
        }
    }
}

pub(super) fn conflict(
    expected: Side<'_>,
    actual: Side<'_>,
    scope: &TypeScope,
) -> InferenceExplanation {
    // Type variables are named in source order, whichever side comes first.
    let actual_first = actual.span.start < expected.span.start;
    let mut types = expected.types.iter().collect::<Vec<_>>();
    if actual_first {
        types.splice(0..0, actual.types);
    } else {
        types.extend(actual.types);
    }
    let mut labels = scope
        .explained_documents(&types)
        .iter()
        .map(|document| document.render(TypeRenderOptions::default()))
        .collect::<Vec<_>>();
    let first = if actual_first { &actual } else { &expected };
    let second_labels = labels.split_off(first.types.len());
    let (expected_labels, actual_labels) = if actual_first {
        (second_labels, labels)
    } else {
        (labels, second_labels)
    };
    let constraint = |side: Side<'_>, labels: Vec<String>| InferenceConstraint {
        rule: side.rule,
        span: side.span,
        type_name: labels.join(" or "),
    };
    InferenceExplanation::Conflict(InferenceConflict {
        expected: constraint(expected, expected_labels),
        actual: constraint(actual, actual_labels),
    })
}

pub(super) fn saved_conflict(
    origin: Option<&SavedConflict>,
    scope: &TypeScope,
) -> Option<InferenceExplanation> {
    let origin = origin?;
    let (rule, span) = origin.expected.as_ref()?;
    Some(conflict(
        Side::new(rule.as_str(), *span, origin.explained.expected()),
        Side::new(origin.actual.0, origin.actual.1, origin.explained.actual()),
        scope,
    ))
}

pub(super) fn pattern_conflict(
    pattern: ByteSpan,
    origin: &PatternConflict,
    scope: &TypeScope,
) -> Option<InferenceExplanation> {
    let (rule, span) = origin.source?.rule();
    let rule = if origin.nested {
        format!("{rule} part")
    } else {
        rule
    };
    Some(conflict(
        Side::new(rule, span, origin.explained.expected()),
        Side::new("pattern", pattern, origin.explained.actual()),
        scope,
    ))
}

pub(super) fn call_conflict(
    issue: &PureCallIssue,
    scope: &TypeScope,
) -> Option<InferenceExplanation> {
    let (expected, actual) = match issue {
        PureCallIssue::ArgumentType {
            argument,
            index,
            expected_by,
            explained,
            ..
        } => {
            let (rule, span, actual_rule) = match expected_by {
                ExpectedBy::Callee(span) => (
                    format!("parameter {}", index + 1),
                    *span,
                    format!("argument {}", index + 1),
                ),
                ExpectedBy::Operator(span) => ("operator".to_owned(), *span, "operand".to_owned()),
                ExpectedBy::Operand(span) => ("operand".to_owned(), *span, "operand".to_owned()),
                ExpectedBy::OperandElement(span) => {
                    ("operand element".to_owned(), *span, "operand".to_owned())
                }
                ExpectedBy::OperandContainer(span) => {
                    ("operand container".to_owned(), *span, "operand".to_owned())
                }
            };
            (
                Side::new(rule, span, explained.expected()),
                Side::new(actual_rule, *argument, explained.actual()),
            )
        }
        PureCallIssue::UnaryOperandType {
            operator_span,
            operand,
            expected,
            actual,
            ..
        } => (
            Side {
                rule: "operator".to_owned(),
                span: *operator_span,
                types: expected,
            },
            Side::new("operand", *operand, actual),
        ),
        PureCallIssue::LocalBindingTypeMismatch {
            conflict: Some(origin),
            ..
        } => (
            Side::new("annotation", origin.annotation, origin.explained.expected()),
            Side::new(origin.rule, origin.value, origin.explained.actual()),
        ),
        PureCallIssue::LambdaBodyTypeMismatch {
            body,
            expected_by: Some(source),
            explained,
            ..
        } => {
            // The source gives the type of the whole function.
            let (rule, span) = source.rule();
            (
                Side::new(format!("{rule} result"), span, explained.expected()),
                Side::new("body", *body, explained.actual()),
            )
        }
        PureCallIssue::LocalFunctionBodyTypeMismatch {
            annotation,
            body,
            explained,
            ..
        } => (
            Side::new("annotation", *annotation, explained.expected()),
            Side::new("body", *body, explained.actual()),
        ),
        _ => return None,
    };
    Some(conflict(expected, actual, scope))
}
