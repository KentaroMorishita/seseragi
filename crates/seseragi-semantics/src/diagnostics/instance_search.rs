//! The search behind a missing instance, for `lint --explain` (spec 12.14).

use std::collections::BTreeSet;

use seseragi_syntax::{
    ByteSpan, Diagnostic, InferenceExplanation, InstanceCandidate, InstanceSearch,
};

use super::type_labels::TypeScope;
use crate::typed::{
    rejected_instances, InstanceOrigin, RejectedInstance, Rejection, TypedResolution,
};
use crate::{TypeRenderOptions, TypedConstraint, TypedType};

/// `Show` alone has dozens of standard instances.
const SHOWN_CANDIDATES: usize = 12;

pub(super) fn explain_missing_instances(
    diagnostics: &mut [Diagnostic],
    scope: &TypeScope,
    resolution: &TypedResolution<'_>,
) {
    for diagnostic in diagnostics {
        let Some((constraint, scoped)) = scope.undetermined.missing_instance(diagnostic) else {
            continue;
        };
        let Some(mut rejected) = rejected_instances(&constraint, &scoped, resolution) else {
            continue;
        };
        // The nearest candidates come first. The sort keeps the search order.
        rejected.sort_by_key(|candidate| match candidate.rejection {
            Rejection::Requirement(_) => 0,
            Rejection::Argument {
                others_fit: true, ..
            } => 1,
            Rejection::Argument { .. } => 2,
        });
        let mut seen = BTreeSet::new();
        let mut candidates = rejected
            .iter()
            .map(|candidate| {
                let explained = explained_candidate(&constraint, candidate, scope);
                (is_unrelated(candidate), explained)
            })
            .filter(|(_, candidate)| {
                candidate.declared.is_some() || seen.insert(candidate.instance.clone())
            })
            .collect::<Vec<_>>();
        let found = candidates.len();
        if found > SHOWN_CANDIDATES {
            candidates.retain(|(unrelated, _)| !unrelated);
            candidates.truncate(SHOWN_CANDIDATES);
        }
        let candidates = candidates
            .into_iter()
            .map(|(_, candidate)| candidate)
            .collect::<Vec<_>>();
        let omitted = found - candidates.len();
        let selecting = crate::prelude::selecting_arguments(&constraint).len();
        let arguments = labels(&constraint.arguments.iter().collect::<Vec<_>>(), scope);
        diagnostic.inference_conflict =
            Some(InferenceExplanation::MissingInstance(InstanceSearch {
                span: ByteSpan {
                    start: diagnostic.primary.start,
                    end: diagnostic.primary.end,
                },
                constraint: applied(&constraint.name, &arguments),
                arguments: arguments[..selecting].to_vec(),
                candidates,
                omitted,
            }));
    }
}

/// A standard instance for other types says nothing about the constraint.
fn is_unrelated(candidate: &RejectedInstance) -> bool {
    matches!(candidate.origin, InstanceOrigin::Standard)
        && matches!(
            candidate.rejection,
            Rejection::Argument {
                others_fit: false,
                ..
            }
        )
}

fn explained_candidate(
    constraint: &TypedConstraint,
    candidate: &RejectedInstance,
    scope: &TypeScope,
) -> InstanceCandidate {
    // The constraint comes first, so its type variables keep their letters in
    // every candidate.
    let mut types = constraint.arguments.iter().collect::<Vec<_>>();
    types.extend(&candidate.head.arguments);
    match &candidate.rejection {
        Rejection::Argument {
            expected, actual, ..
        } => types.extend([expected, actual]),
        Rejection::Requirement(required) => types.extend(&required.arguments),
    }
    let mut labels = labels(&types, scope).split_off(constraint.arguments.len());
    let rest = labels.split_off(candidate.head.arguments.len());
    let rejection = match &candidate.rejection {
        Rejection::Argument { index, .. } => format!(
            "argument {} must be {}, got {}",
            index + 1,
            rest[0],
            rest[1]
        ),
        Rejection::Requirement(required) => {
            format!(
                "requires {}, which has no instance",
                applied(&required.name, &rest)
            )
        }
    };
    let head = applied(&candidate.head.name, &labels);
    InstanceCandidate {
        instance: match candidate.origin {
            InstanceOrigin::Where => format!("where {head}"),
            _ => head,
        },
        declared: match candidate.origin {
            InstanceOrigin::Module(span) => Some(span),
            _ => None,
        },
        rejection,
    }
}

fn labels(types: &[&TypedType], scope: &TypeScope) -> Vec<String> {
    scope
        .explained_documents(types)
        .iter()
        .map(|document| document.render(TypeRenderOptions::default()))
        .collect()
}

fn applied(name: &str, arguments: &[String]) -> String {
    format!("{name}<{}>", arguments.join(", "))
}
