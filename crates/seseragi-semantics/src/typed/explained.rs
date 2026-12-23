//! The two types of a conflict with every type variable kept apart from
//! another one of the same name, for `lint --explain` (spec 12.14).

use super::semantic_types::{SemanticTypeKey, SemanticValueType};
use crate::{TypedRecordField, TypedType};
use seseragi_syntax::{ByteSpan, TypeParameter};

/// Separates a type variable's name from its identity. No source name has it.
const IDENTITY: char = '\u{1f}';

/// The expected and the actual type of a conflict. The names of their type
/// variables are for comparison only; a reader sees `a`, `b`, `c`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ExplainedTypes(Box<Explained>);

#[derive(Clone, Debug, Eq, PartialEq)]
struct Explained {
    expected: TypedType,
    actual: TypedType,
    instantiation: Option<Instantiation>,
    value: Option<Instantiation>,
}

/// The use of a generic name that gave a conflict one of its types.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Instantiation {
    pub(crate) name: String,
    /// Where the name is used.
    pub(crate) origin: ByteSpan,
    /// Where this module declares it, if its type was generalized there.
    pub(crate) declaration: Option<ByteSpan>,
    pub(crate) scheme: TypedType,
    pub(crate) instance: TypedType,
    /// Other values that a type parameter of the expected type stands for.
    pub(crate) fixed_by: Vec<FixingValue>,
}

/// A value that the use of a generic name takes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct FixingValue {
    /// The position of an argument, or nothing for the value of a field.
    pub(crate) argument: Option<usize>,
    pub(crate) span: ByteSpan,
    pub(crate) type_ref: TypedType,
}

impl FixingValue {
    pub(crate) fn new(argument: Option<usize>, span: ByteSpan, value: &SemanticValueType) -> Self {
        Self {
            argument,
            span,
            type_ref: identified(&value.type_ref, &value.key, "fixing"),
        }
    }
}

impl Instantiation {
    /// A generic value that a conflict has as its actual type.
    pub(crate) fn of_value(
        name: String,
        origin: ByteSpan,
        scheme: &SemanticValueType,
        actual: &SemanticValueType,
    ) -> Self {
        Self {
            name,
            origin,
            declaration: None,
            scheme: identified(&scheme.type_ref, &scheme.key, "value"),
            instance: identified(&actual.type_ref, &actual.key, "actual"),
            fixed_by: Vec::new(),
        }
    }

    /// `open` are the type parameters that the use left open.
    pub(crate) fn new(
        name: String,
        origin: ByteSpan,
        scheme: &SemanticValueType,
        instance: &SemanticValueType,
        open: &[TypeParameter],
    ) -> Self {
        let mut instantiated = identified(&instance.type_ref, &instance.key, "expected");
        mark_open(&mut instantiated, &scheme.type_ref, open);
        Self {
            name,
            origin,
            declaration: None,
            scheme: identified(&scheme.type_ref, &scheme.key, "scheme"),
            instance: instantiated,
            fixed_by: Vec::new(),
        }
    }

    /// Exchanges the first two parameters, for an operator whose method takes
    /// its operands in the other order.
    pub(crate) fn swap_operands(&mut self) {
        swap_parameters(&mut self.scheme);
        swap_parameters(&mut self.instance);
        for argument in self
            .fixed_by
            .iter_mut()
            .filter_map(|value| value.argument.as_mut())
        {
            if *argument < 2 {
                *argument = 1 - *argument;
            }
        }
    }
}

fn swap_parameters(function: &mut TypedType) {
    if let TypedType::Function { parameter, result } = function {
        if let TypedType::Function {
            parameter: second, ..
        } = result.as_mut()
        {
            std::mem::swap(parameter, second);
        }
    }
}

impl ExplainedTypes {
    pub(crate) fn new(expected: &SemanticValueType, actual: &SemanticValueType) -> Self {
        Self(Box::new(Explained {
            expected: identified(&expected.type_ref, &expected.key, "expected"),
            actual: identified(&actual.type_ref, &actual.key, "actual"),
            instantiation: None,
            value: None,
        }))
    }

    /// Marks the callee's type parameters that the call left open. The caller
    /// can have a parameter of the same name, which the checked type alone
    /// cannot tell apart. `declared` is the parameter's type in the callee.
    pub(crate) fn mark_open(&mut self, declared: &TypedType, open: &[TypeParameter]) {
        mark_open(&mut self.0.expected, declared, open);
    }

    pub(crate) fn expected(&self) -> &TypedType {
        &self.0.expected
    }

    pub(crate) fn actual(&self) -> &TypedType {
        &self.0.actual
    }

    /// The use that gave the expected type, then the one that gave the actual
    /// type.
    pub(crate) fn uses(&self) -> impl Iterator<Item = &Instantiation> {
        self.0.instantiation.iter().chain(&self.0.value)
    }

    pub(crate) fn instantiation(&self) -> Option<&Instantiation> {
        self.0.instantiation.as_ref()
    }

    pub(crate) fn set_value(&mut self, value: Instantiation) {
        self.0.value = Some(value);
    }

    pub(crate) fn instantiation_mut(&mut self) -> &mut Option<Instantiation> {
        &mut self.0.instantiation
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
