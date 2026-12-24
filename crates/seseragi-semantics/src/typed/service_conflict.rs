//! One service name that the actions of an Effect need with different types.
//! Their joined environment would hold one value for both (spec 5.4).
use seseragi_syntax::ByteSpan;

use super::semantic_types::{semantic_values_have_same_identity, SemanticValueType};
use super::type_ref::typed_type_contains_hole;
use crate::{TypedRecordField, TypedType};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ServiceUse {
    pub(crate) type_ref: TypedType,
    pub(crate) origin: ByteSpan,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ServiceConflict {
    pub(crate) service: String,
    pub(crate) earlier: ServiceUse,
    pub(crate) later: ServiceUse,
}

/// The first service that a later action needs with another type.
/// `identify` gives the checked type of a field that an action needs. Without
/// an action it gives the type that the field names, since the checked types of
/// an action hold one type for each name.
pub(super) fn service_type_conflict(
    actions: impl IntoIterator<Item = (ByteSpan, TypedType)>,
    identify: impl Fn(Option<ByteSpan>, &TypedRecordField) -> SemanticValueType,
) -> Option<Box<ServiceConflict>> {
    let mut uses: Vec<(String, SemanticValueType, ServiceUse)> = Vec::new();
    for (origin, environment) in actions {
        let services = services(&environment);
        // One type may stay twice in a joined environment, spelled in two
        // ways. Only two types mean that the block inside this action has its
        // own error.
        let has_own_conflict = repeated(&services).any(|(earlier, later)| {
            earlier.type_ref != later.type_ref
                && !semantic_values_have_same_identity(
                    &identify(None, earlier),
                    &identify(None, later),
                )
        });
        if has_own_conflict {
            continue;
        }
        for service in services {
            if typed_type_contains_hole(&service.type_ref) {
                continue;
            }
            let semantic = identify(Some(origin), service);
            let current = ServiceUse {
                type_ref: service.type_ref.clone(),
                origin,
            };
            match uses.iter().find(|(name, _, _)| *name == service.name) {
                Some((_, expected, earlier))
                    if earlier.type_ref != current.type_ref
                        && !semantic_values_have_same_identity(expected, &semantic) =>
                {
                    return Some(Box::new(ServiceConflict {
                        service: service.name.clone(),
                        earlier: earlier.clone(),
                        later: current,
                    }));
                }
                Some(_) => {}
                None => uses.push((service.name.clone(), semantic, current)),
            }
        }
    }
    None
}

/// Whether an environment that was joined before may have a conflict.
pub(super) fn repeats_a_service(environment: &TypedType) -> bool {
    repeated(&services(environment)).next().is_some()
}

/// The pairs of services with one name.
fn repeated<'s, 't>(
    services: &'s [&'t TypedRecordField],
) -> impl Iterator<Item = (&'t TypedRecordField, &'t TypedRecordField)> + 's {
    services.iter().enumerate().flat_map(|(index, later)| {
        services[..index]
            .iter()
            .filter(|earlier| earlier.name == later.name)
            .map(|earlier| (*earlier, *later))
    })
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
