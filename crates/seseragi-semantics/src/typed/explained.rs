//! The two types of a conflict with every type variable kept apart from
//! another one of the same name, for `lint --explain` (spec 12.14).

use super::semantic_types::{SemanticTypeKey, SemanticValueType};
use crate::{TypedRecordField, TypedType};
use seseragi_syntax::TypeParameter;

/// Separates a type variable's name from its identity. No source name has it.
const IDENTITY: char = '\u{1f}';

/// The expected and the actual type of a conflict. The names of their type
/// variables are for comparison only; a reader sees `a`, `b`, `c`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ExplainedTypes(Box<[TypedType; 2]>);

impl ExplainedTypes {
    pub(crate) fn new(expected: &SemanticValueType, actual: &SemanticValueType) -> Self {
        Self(Box::new([
            identified(&expected.type_ref, &expected.key, "expected"),
            identified(&actual.type_ref, &actual.key, "actual"),
        ]))
    }

    /// Marks the callee's type parameters that the call left open. The caller
    /// can have a parameter of the same name, which the checked type alone
    /// cannot tell apart. `declared` is the parameter's type in the callee.
    pub(crate) fn mark_open(&mut self, declared: &TypedType, open: &[TypeParameter]) {
        mark_open(&mut self.0[0], declared, open);
    }

    pub(crate) fn expected(&self) -> &TypedType {
        &self.0[0]
    }

    pub(crate) fn actual(&self) -> &TypedType {
        &self.0[1]
    }
}

/// A type parameter that nothing fixed. It never reads as a parameter of the
/// module that has the same name.
pub(crate) fn unidentified_parameter(name: &str) -> TypedType {
    TypedType::Named {
        name: format!("{name}{IDENTITY}open"),
        arguments: Vec::new(),
    }
}

pub(crate) fn is_identified_variable(name: &str) -> bool {
    name.contains(IDENTITY)
}

fn mark_open(instantiated: &mut TypedType, declared: &TypedType, open: &[TypeParameter]) {
    match (instantiated, declared) {
        (
            TypedType::Named { name, arguments },
            TypedType::Named {
                name: declared_name,
                arguments: declared_arguments,
            },
        ) => {
            if open
                .iter()
                .any(|parameter| parameter.name == *declared_name)
            {
                *name = format!("{declared_name}{IDENTITY}open");
            }
            mark_all(arguments, declared_arguments, open);
        }
        (
            TypedType::ExternalNamed { arguments, .. },
            TypedType::Named {
                arguments: declared,
                ..
            }
            | TypedType::ExternalNamed {
                arguments: declared,
                ..
            },
        )
        | (
            TypedType::Tuple {
                elements: arguments,
            },
            TypedType::Tuple { elements: declared },
        ) => mark_all(arguments, declared, open),
        (
            TypedType::Function { parameter, result },
            TypedType::Function {
                parameter: declared_parameter,
                result: declared_result,
            },
        ) => {
            mark_open(parameter, declared_parameter, open);
            mark_open(result, declared_result, open);
        }
        (
            TypedType::Record { fields, .. },
            TypedType::Record {
                fields: declared, ..
            },
        ) => {
            for field in fields {
                if let Some(declared) = declared.iter().find(|other| other.name == field.name) {
                    mark_open(&mut field.type_ref, &declared.type_ref, open);
                }
            }
        }
        _ => {}
    }
}

fn mark_all(instantiated: &mut [TypedType], declared: &[TypedType], open: &[TypeParameter]) {
    if instantiated.len() == declared.len() {
        for (instantiated, declared) in instantiated.iter_mut().zip(declared) {
            mark_open(instantiated, declared, open);
        }
    }
}

/// `side` keeps apart the open parameters of the two types' own schemes, which
/// only have a name.
fn identified(type_ref: &TypedType, key: &SemanticTypeKey, side: &str) -> TypedType {
    let value = |value: &SemanticValueType| identified(&value.type_ref, &value.key, side);
    let variable = |name: &str, key: &SemanticTypeKey| match key {
        SemanticTypeKey::TypeParameter(symbol) => format!("{name}{IDENTITY}{}", symbol.0),
        SemanticTypeKey::SchemeParameter(_) => format!("{name}{IDENTITY}{side}"),
        _ => name.to_owned(),
    };
    match (type_ref, key) {
        (
            TypedType::Named { name, arguments },
            SemanticTypeKey::Application {
                constructor,
                arguments: keys,
            },
        ) if arguments.len() == keys.len() => TypedType::Named {
            name: variable(name, &constructor.key),
            arguments: keys.iter().map(value).collect(),
        },
        (TypedType::Named { name, arguments }, key) => TypedType::Named {
            name: variable(name, key),
            arguments: identified_arguments(arguments, key, side),
        },
        (
            TypedType::ExternalNamed {
                name,
                canonical,
                arguments,
            },
            key,
        ) => TypedType::ExternalNamed {
            name: name.clone(),
            canonical: canonical.clone(),
            arguments: identified_arguments(arguments, key, side),
        },
        (TypedType::Function { .. }, SemanticTypeKey::Function { parameter, result }) => {
            TypedType::Function {
                parameter: Box::new(value(parameter)),
                result: Box::new(value(result)),
            }
        }
        (TypedType::Tuple { elements }, SemanticTypeKey::Tuple(keys))
            if elements.len() == keys.len() =>
        {
            TypedType::Tuple {
                elements: elements
                    .iter()
                    .zip(keys)
                    .map(|(element, key)| identified(element, key, side))
                    .collect(),
            }
        }
        (TypedType::Record { closed, fields }, SemanticTypeKey::Record(keys)) => {
            TypedType::Record {
                closed: *closed,
                fields: fields
                    .iter()
                    .map(|field| TypedRecordField {
                        type_ref: keys
                            .get(&field.name)
                            .map_or_else(|| field.type_ref.clone(), value),
                        ..field.clone()
                    })
                    .collect(),
            }
        }
        _ => type_ref.clone(),
    }
}

fn identified_arguments(
    arguments: &[TypedType],
    key: &SemanticTypeKey,
    side: &str,
) -> Vec<TypedType> {
    match key {
        SemanticTypeKey::Adt {
            arguments: keys, ..
        }
        | SemanticTypeKey::Struct {
            arguments: keys, ..
        }
        | SemanticTypeKey::ExternalNominal {
            arguments: keys, ..
        }
        | SemanticTypeKey::NamedGeneric {
            arguments: keys, ..
        } if keys.len() == arguments.len() => keys
            .iter()
            .map(|value| identified(&value.type_ref, &value.key, side))
            .collect(),
        _ => arguments.to_vec(),
    }
}
