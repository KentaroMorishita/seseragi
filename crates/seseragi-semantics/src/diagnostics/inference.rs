//! The pair of constraints behind a type mismatch, for `lint --explain`
//! (spec 12.14). Type checking found the mismatch; nothing is inferred again.

use seseragi_syntax::{ByteSpan, InferenceConflict, InferenceConstraint, InferenceExplanation};

use super::type_labels::TypeScope;
use crate::typed::{
    ExpectedBy, ExplainedTypes, Instantiation, PatternConflict, PureCallIssue, SavedConflict,
};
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
    explained_conflict(expected, actual, std::iter::empty(), scope)
}

/// A conflict whose types may come from the uses of generic names.
pub(super) fn explained_conflict<'a>(
    expected: Side<'a>,
    actual: Side<'a>,
    uses: impl Iterator<Item = &'a Instantiation>,
    scope: &TypeScope,
) -> InferenceExplanation {
    let step = |side, role| Step {
        side,
        inputs: &[],
        role,
    };
    let mut steps = Vec::<Step<'_>>::new();
    for step in uses.flat_map(instantiation_steps) {
        // Both sides can use one name, which has one declaration.
        let repeated = steps
            .iter()
            .any(|other| other.side.span == step.side.span && other.side.rule == step.side.rule);
        if !repeated {
            steps.push(step);
        }
    }
    steps.push(step(expected, Role::Expected));
    steps.push(step(actual, Role::Actual));
    steps.sort_by_key(|step| step.side.span.start);
    // Type variables are named in source order, whichever side comes first.
    let types = steps
        .iter()
        .flat_map(|step| step.inputs.iter().chain(step.side.types))
        .collect::<Vec<_>>();
    let documents = scope.explained_documents(&types);
    let mut labels = documents
        .iter()
        .map(|document| document.render(TypeRenderOptions::default()));
    let position = |role| {
        steps
            .iter()
            .position(|step| step.role == role)
            .expect("a conflict has both sides")
    };
    let (expected, actual) = (position(Role::Expected), position(Role::Actual));
    InferenceExplanation::Conflict(InferenceConflict {
        steps: steps
            .iter()
            .map(|step| InferenceConstraint {
                rule: step.side.rule.clone(),
                span: step.side.span,
                inputs: labels.by_ref().take(step.inputs.len()).collect(),
                type_name: labels
                    .by_ref()
                    .take(step.side.types.len())
                    .collect::<Vec<_>>()
                    .join(" or "),
            })
            .collect(),
        expected,
        actual,
    })
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Role {
    Expected,
    Actual,
    Context,
}

struct Step<'a> {
    side: Side<'a>,
    inputs: &'a [TypedType],
    role: Role,
}

/// Where a generic name got its type, where it is used, and the values that
/// its type parameters stand for there.
fn instantiation_steps(instantiation: &Instantiation) -> Vec<Step<'_>> {
    let step = |rule: String, span, inputs, type_ref| Step {
        side: Side::new(rule, span, type_ref),
        inputs,
        role: Role::Context,
    };
    let name = &instantiation.name;
    let mut steps = Vec::new();
    if let Some(declaration) = instantiation.declaration {
        steps.push(step(
            format!("generalize {name}"),
            declaration,
            &[],
            &instantiation.scheme,
        ));
    }
    steps.push(step(
        format!("instantiate {name}"),
        instantiation.origin,
        std::slice::from_ref(&instantiation.scheme),
        &instantiation.instance,
    ));
    steps.extend(instantiation.fixed_by.iter().map(|value| {
        let rule = value.argument.map_or_else(
            || "value".to_owned(),
            |index| format!("argument {}", index + 1),
        );
        step(rule, value.span, &[], &value.type_ref)
    }));
    steps
}

pub(super) fn saved_conflict(
    origin: Option<&SavedConflict>,
    scope: &TypeScope,
) -> Option<InferenceExplanation> {
    let origin = origin?;
    let (rule, span) = origin.expected.as_ref()?.rule();
    Some(explained_conflict(
        Side::new(rule, span, origin.explained.expected()),
        Side::new(origin.actual.0, origin.actual.1, origin.explained.actual()),
        origin.explained.uses(),
        scope,
    ))
}

pub(super) fn pattern_conflict(
    pattern: ByteSpan,
    origin: &PatternConflict,
    scope: &TypeScope,
) -> Option<InferenceExplanation> {
    let (rule, span) = origin.source.as_ref()?.rule();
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
        PureCallIssue::LambdaParameterTypeMismatch {
            annotation,
            expected_by: Some(source),
            explained,
            ..
        } => {
            let (rule, span) = source.rule();
            (
                Side::new(format!("{rule} parameter"), span, explained.expected()),
                Side::new("annotation", *annotation, explained.actual()),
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
    let explained = match issue {
        PureCallIssue::ArgumentType { explained, .. }
        | PureCallIssue::LambdaBodyTypeMismatch { explained, .. }
        | PureCallIssue::LambdaParameterTypeMismatch { explained, .. } => Some(explained),
        PureCallIssue::LocalBindingTypeMismatch {
            conflict: Some(origin),
            ..
        } => Some(&origin.explained),
        _ => None,
    };
    let uses = explained.into_iter().flat_map(ExplainedTypes::uses);
    Some(explained_conflict(expected, actual, uses, scope))
}
