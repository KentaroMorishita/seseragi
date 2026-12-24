//! One service name that the actions of an Effect need with different types.
//! Their joined environment would hold one value for both (spec 5.4).
use seseragi_syntax::ByteSpan;

use super::semantic_types::{semantic_values_have_same_identity, SemanticValueType};
use super::type_ref::typed_type_contains_hole;
use super::MonadDoIssue;
use crate::{TypedRecordField, TypedType};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ServiceUse {
    pub(crate) type_ref: TypedType,
    pub(crate) origin: ByteSpan,
}

/// The first service that a later action needs with another type.
/// `identify` gives the checked type of a field that an action needs.
pub(super) fn service_type_conflict(
    actions: impl IntoIterator<Item = (ByteSpan, TypedType)>,
    identify: impl Fn(ByteSpan, &TypedRecordField) -> SemanticValueType,
) -> Option<MonadDoIssue> {
    let mut uses: Vec<(String, SemanticValueType, ServiceUse)> = Vec::new();
    for (origin, environment) in actions {
        // The block inside this action has its own error.
        if repeats_a_service(&environment) {
            continue;
        }
        for service in services(&environment) {
            if typed_type_contains_hole(&service.type_ref) {
                continue;
            }
            let semantic = identify(origin, service);
            let current = ServiceUse {
                type_ref: service.type_ref.clone(),
                origin,
            };
            match uses.iter().find(|(name, _, _)| *name == service.name) {
                Some((_, expected, earlier))
                    if earlier.type_ref != current.type_ref
                        && !semantic_values_have_same_identity(expected, &semantic) =>
                {
                    return Some(MonadDoIssue::ServiceTypeConflict {
                        service: service.name.clone(),
                        earlier: earlier.clone(),
                        later: current,
                    });
                }
                Some(_) => {}
                None => uses.push((service.name.clone(), semantic, current)),
            }
        }
    }
    None
}

/// Whether an environment that was joined before has a conflict.
pub(super) fn repeats_a_service(environment: &TypedType) -> bool {
    let services = services(environment);
    services
        .iter()
        .enumerate()
        .any(|(index, service)| services[..index].iter().any(|it| it.name == service.name))
}

fn services(environment: &TypedType) -> Vec<&TypedRecordField> {
    let mut services = Vec::new();
    collect_services(environment, &mut services);
    services
}

fn collect_services<'t>(environment: &'t TypedType, services: &mut Vec<&'t TypedRecordField>) {
    match environment {
        TypedType::Record { fields, .. } => services.extend(fields),
        TypedType::RequirementMerge { operands } => {
            for operand in operands {
                collect_services(operand, services);
            }
        }
        _ => {}
    }
}
