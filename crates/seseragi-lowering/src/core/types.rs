use serde::{Deserialize, Serialize};
use seseragi_semantics::{TypedRecordField, TypedType};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum CoreType {
    TypeFunction {
        parameter_kinds: Vec<u32>,
        body: Box<CoreType>,
    },
    TypeFunctionParameter {
        depth: u32,
        index: u32,
    },
    Named {
        name: String,
        arguments: Vec<CoreType>,
    },
    ExternalNamed {
        name: String,
        canonical: String,
        arguments: Vec<CoreType>,
    },
    Hole,
    Record {
        closed: bool,
        fields: Vec<CoreRecordField>,
    },
    Tuple {
        elements: Vec<CoreType>,
    },
    Function {
        parameter: Box<CoreType>,
        result: Box<CoreType>,
    },
    RequirementMerge {
        operands: Vec<CoreType>,
    },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoreRecordField {
    pub name: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub optional: bool,
    #[serde(rename = "type")]
    pub type_ref: CoreType,
}

impl CoreType {
    /// The services, the failure and the success type of an Effect or a Stream.
    pub(crate) fn effect_or_stream_arguments(&self) -> Option<&[CoreType; 3]> {
        match self {
            Self::Named { name, arguments } if name == "Effect" => {
                arguments.as_slice().try_into().ok()
            }
            Self::ExternalNamed {
                canonical,
                arguments,
                ..
            } if matches!(
                canonical.as_str(),
                "std/prelude::Effect" | "std/stream::Stream"
            ) =>
            {
                arguments.as_slice().try_into().ok()
            }
            _ => None,
        }
    }

    /// Whether the type names `name` as a type without arguments, as a
    /// type parameter is written.
    pub(crate) fn mentions_type_parameter(&self, name: &str) -> bool {
        match self {
            Self::Named {
                name: named,
                arguments,
            } => {
                (arguments.is_empty() && named == name)
                    || arguments
                        .iter()
                        .any(|argument| argument.mentions_type_parameter(name))
            }
            Self::ExternalNamed { arguments, .. } => arguments
                .iter()
                .any(|argument| argument.mentions_type_parameter(name)),
            Self::TypeFunction { body, .. } => body.mentions_type_parameter(name),
            Self::Record { fields, .. } => fields
                .iter()
                .any(|field| field.type_ref.mentions_type_parameter(name)),
            Self::Tuple { elements } => elements
                .iter()
                .any(|element| element.mentions_type_parameter(name)),
            Self::Function { parameter, result } => {
                parameter.mentions_type_parameter(name) || result.mentions_type_parameter(name)
            }
            Self::RequirementMerge { operands } => operands
                .iter()
                .any(|operand| operand.mentions_type_parameter(name)),
            Self::TypeFunctionParameter { .. } | Self::Hole => false,
        }
    }

    /// The type with each named parameter read as an unknown type.
    pub(crate) fn erase_type_parameters(&self, names: &[&str]) -> Self {
        let erase = |value: &Self| value.erase_type_parameters(names);
        match self {
            Self::Named { name, arguments }
                if arguments.is_empty() && names.contains(&name.as_str()) =>
            {
                Self::Hole
            }
            Self::Named { name, arguments } => Self::Named {
                name: name.clone(),
                arguments: arguments.iter().map(erase).collect(),
            },
            Self::ExternalNamed {
                name,
                canonical,
                arguments,
            } => Self::ExternalNamed {
                name: name.clone(),
                canonical: canonical.clone(),
                arguments: arguments.iter().map(erase).collect(),
            },
            Self::TypeFunction {
                parameter_kinds,
                body,
            } => Self::TypeFunction {
                parameter_kinds: parameter_kinds.clone(),
                body: Box::new(erase(body)),
            },
            Self::Record { closed, fields } => Self::Record {
                closed: *closed,
                fields: fields
                    .iter()
                    .map(|field| CoreRecordField {
                        name: field.name.clone(),
                        optional: field.optional,
                        type_ref: erase(&field.type_ref),
                    })
                    .collect(),
            },
            Self::Tuple { elements } => Self::Tuple {
                elements: elements.iter().map(erase).collect(),
            },
            Self::Function { parameter, result } => Self::Function {
                parameter: Box::new(erase(parameter)),
                result: Box::new(erase(result)),
            },
            Self::RequirementMerge { operands } => Self::RequirementMerge {
                operands: operands.iter().map(erase).collect(),
            },
            Self::TypeFunctionParameter { .. } | Self::Hole => self.clone(),
        }
    }

    pub fn contains_type_function(&self) -> bool {
        match self {
            Self::TypeFunction { .. } | Self::TypeFunctionParameter { .. } => true,
            Self::Named { arguments, .. } | Self::ExternalNamed { arguments, .. } => {
                arguments.iter().any(Self::contains_type_function)
            }
            Self::Record { fields, .. } => fields
                .iter()
                .any(|field| field.type_ref.contains_type_function()),
            Self::Tuple { elements } => elements.iter().any(Self::contains_type_function),
            Self::Function { parameter, result } => {
                parameter.contains_type_function() || result.contains_type_function()
            }
            Self::RequirementMerge { operands } => {
                operands.iter().any(Self::contains_type_function)
            }
            Self::Hole => false,
        }
    }

    /// A private witness key for a proved structural body. String lengths keep
    /// canonical names unambiguous without treating a debug/display spelling
    /// as identity or adding a serialization dependency to lowering.
    pub(crate) fn type_function_key(&self) -> Option<String> {
        fn encode(value: &CoreType) -> Option<String> {
            Some(match value {
                CoreType::TypeFunction {
                    parameter_kinds,
                    body,
                } => format!(
                    "L[{}]({})",
                    parameter_kinds
                        .iter()
                        .map(u32::to_string)
                        .collect::<Vec<_>>()
                        .join(","),
                    encode(body)?,
                ),
                CoreType::TypeFunctionParameter { depth, index } => format!("P{depth}:{index};"),
                CoreType::ExternalNamed {
                    canonical,
                    arguments,
                    ..
                } => format!(
                    "N{}:{canonical}[{}]",
                    canonical.len(),
                    arguments
                        .iter()
                        .map(encode)
                        .collect::<Option<Vec<_>>>()?
                        .join(","),
                ),
                CoreType::Tuple { elements } => format!(
                    "T[{}]",
                    elements
                        .iter()
                        .map(encode)
                        .collect::<Option<Vec<_>>>()?
                        .join(",")
                ),
                CoreType::Record { closed, fields } => format!(
                    "R{}[{}]",
                    u8::from(*closed),
                    fields
                        .iter()
                        .map(|field| Some(format!(
                            "{}:{}:{}({})",
                            field.name.len(),
                            field.name,
                            u8::from(field.optional),
                            encode(&field.type_ref)?,
                        )))
                        .collect::<Option<Vec<_>>>()?
                        .join(","),
                ),
                CoreType::Function { parameter, result } => {
                    format!("F({})({})", encode(parameter)?, encode(result)?)
                }
                CoreType::RequirementMerge { operands } => format!(
                    "M[{}]",
                    operands
                        .iter()
                        .map(encode)
                        .collect::<Option<Vec<_>>>()?
                        .join(",")
                ),
                CoreType::Named { .. } | CoreType::Hole => return None,
            })
        }
        encode(&self.normalized_type_function()?)
    }

    /// Validate lexical slot scopes and discard display-only nominal names.
    /// Canonical leaves remain structured; this never resolves a type name.
    pub fn normalized_type_function(&self) -> Option<Self> {
        if !matches!(self, Self::TypeFunction { .. }) {
            return None;
        }
        fn normalized(value: &CoreType, scopes: &[Vec<u32>]) -> Option<CoreType> {
            Some(match value {
                CoreType::TypeFunction {
                    parameter_kinds,
                    body,
                } => {
                    if parameter_kinds.is_empty() || parameter_kinds.iter().any(|kind| *kind != 0) {
                        return None;
                    }
                    let mut scopes = scopes.to_vec();
                    scopes.push(parameter_kinds.clone());
                    CoreType::TypeFunction {
                        parameter_kinds: parameter_kinds.clone(),
                        body: Box::new(normalized(body, &scopes)?),
                    }
                }
                CoreType::TypeFunctionParameter { depth, index } => {
                    if scopes
                        .iter()
                        .rev()
                        .nth(*depth as usize)?
                        .get(*index as usize)?
                        != &0
                    {
                        return None;
                    }
                    value.clone()
                }
                CoreType::ExternalNamed {
                    canonical,
                    arguments,
                    ..
                } => CoreType::ExternalNamed {
                    name: canonical.clone(),
                    canonical: canonical.clone(),
                    arguments: arguments
                        .iter()
                        .map(|argument| normalized(argument, scopes))
                        .collect::<Option<_>>()?,
                },
                CoreType::Record { closed, fields } => CoreType::Record {
                    closed: *closed,
                    fields: fields
                        .iter()
                        .map(|field| {
                            Some(CoreRecordField {
                                name: field.name.clone(),
                                optional: field.optional,
                                type_ref: normalized(&field.type_ref, scopes)?,
                            })
                        })
                        .collect::<Option<_>>()?,
                },
                CoreType::Tuple { elements } => CoreType::Tuple {
                    elements: elements
                        .iter()
                        .map(|element| normalized(element, scopes))
                        .collect::<Option<_>>()?,
                },
                CoreType::Function { parameter, result } => CoreType::Function {
                    parameter: Box::new(normalized(parameter, scopes)?),
                    result: Box::new(normalized(result, scopes)?),
                },
                CoreType::RequirementMerge { operands } => CoreType::RequirementMerge {
                    operands: operands
                        .iter()
                        .map(|operand| normalized(operand, scopes))
                        .collect::<Option<_>>()?,
                },
                // Runtime/inference holes and unqualified/free names provide
                // no proof for this closed type-function representation.
                CoreType::Named { .. } | CoreType::Hole => return None,
            })
        }
        normalized(self, &[])
    }
}

impl seseragi_syntax::type_functions::TypeFunctionTerm for CoreType {
    fn type_function(&self) -> Option<(&[u32], &Self)> {
        match self {
            Self::TypeFunction {
                parameter_kinds,
                body,
            } => Some((parameter_kinds, body)),
            _ => None,
        }
    }
    fn type_function_parameter(&self) -> Option<(u32, u32)> {
        match self {
            Self::TypeFunctionParameter { depth, index } => Some((*depth, *index)),
            _ => None,
        }
    }
    fn from_type_function(parameter_kinds: Vec<u32>, body: Self) -> Self {
        Self::TypeFunction {
            parameter_kinds,
            body: Box::new(body),
        }
    }
    fn from_type_function_parameter(depth: u32, index: u32) -> Self {
        Self::TypeFunctionParameter { depth, index }
    }
    fn is_type_hole(&self) -> bool {
        matches!(self, Self::Hole)
    }
    fn map_type_children(&self, map: &mut dyn FnMut(&Self) -> Option<Self>) -> Option<Self> {
        Some(match self {
            Self::Named { name, arguments } => Self::Named {
                name: name.clone(),
                arguments: arguments.iter().map(map).collect::<Option<_>>()?,
            },
            Self::ExternalNamed {
                name,
                canonical,
                arguments,
            } => Self::ExternalNamed {
                name: name.clone(),
                canonical: canonical.clone(),
                arguments: arguments.iter().map(map).collect::<Option<_>>()?,
            },
            Self::Record { closed, fields } => Self::Record {
                closed: *closed,
                fields: fields
                    .iter()
                    .map(|field| {
                        Some(CoreRecordField {
                            name: field.name.clone(),
                            optional: field.optional,
                            type_ref: map(&field.type_ref)?,
                        })
                    })
                    .collect::<Option<_>>()?,
            },
            Self::Tuple { elements } => Self::Tuple {
                elements: elements.iter().map(map).collect::<Option<_>>()?,
            },
            Self::Function { parameter, result } => Self::Function {
                parameter: Box::new(map(parameter)?),
                result: Box::new(map(result)?),
            },
            Self::RequirementMerge { operands } => Self::RequirementMerge {
                operands: operands.iter().map(map).collect::<Option<_>>()?,
            },
            leaf => leaf.clone(),
        })
    }
}

pub(crate) fn lower_typed_type(type_ref: TypedType) -> CoreType {
    match type_ref {
        TypedType::TypeFunction {
            parameter_kinds,
            body,
        } => CoreType::TypeFunction {
            parameter_kinds,
            body: Box::new(lower_typed_type(*body)),
        },
        TypedType::TypeFunctionParameter { depth, index } => {
            CoreType::TypeFunctionParameter { depth, index }
        }
        TypedType::Named { name, arguments } => CoreType::Named {
            name,
            arguments: arguments.into_iter().map(lower_typed_type).collect(),
        },
        TypedType::ExternalNamed {
            name,
            canonical,
            arguments,
        } => CoreType::ExternalNamed {
            name,
            canonical,
            arguments: arguments.into_iter().map(lower_typed_type).collect(),
        },
        TypedType::Hole => CoreType::Hole,
        TypedType::Record { closed, fields } => CoreType::Record {
            closed,
            fields: fields.into_iter().map(lower_record_field).collect(),
        },
        TypedType::Tuple { elements } => CoreType::Tuple {
            elements: elements.into_iter().map(lower_typed_type).collect(),
        },
        TypedType::Function { parameter, result } => CoreType::Function {
            parameter: Box::new(lower_typed_type(*parameter)),
            result: Box::new(lower_typed_type(*result)),
        },
        TypedType::RequirementMerge { operands } => CoreType::RequirementMerge {
            operands: operands.into_iter().map(lower_typed_type).collect(),
        },
    }
}

fn lower_record_field(field: TypedRecordField) -> CoreRecordField {
    CoreRecordField {
        name: field.name,
        optional: field.optional,
        type_ref: lower_typed_type(field.type_ref),
    }
}

fn is_false(value: &bool) -> bool {
    !*value
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn type_function_proofs_preserve_scope_and_canonical_owner() {
        let function = |body| CoreType::TypeFunction {
            parameter_kinds: vec![0],
            body: Box::new(body),
        };
        let canonical = CoreType::ExternalNamed {
            name: "LocalDisplay".into(),
            canonical: "provider/model::Pair".into(),
            arguments: vec![CoreType::TypeFunctionParameter { depth: 0, index: 0 }],
        };
        let key = function(canonical.clone()).type_function_key().unwrap();
        let mut renamed = canonical.clone();
        let CoreType::ExternalNamed { name, .. } = &mut renamed else {
            unreachable!()
        };
        *name = "RenamedInConsumer".into();
        assert_eq!(function(renamed.clone()).type_function_key().unwrap(), key);
        let CoreType::ExternalNamed {
            canonical: other_owner,
            ..
        } = &mut renamed
        else {
            unreachable!()
        };
        *other_owner = "other/provider::Pair".into();
        assert_ne!(function(renamed).type_function_key().unwrap(), key);
        let normalized = function(canonical).normalized_type_function().unwrap();
        assert!(normalized.contains_type_function());
        let CoreType::TypeFunction { body, .. } = normalized else {
            unreachable!()
        };
        let CoreType::ExternalNamed {
            name, canonical, ..
        } = *body
        else {
            unreachable!()
        };
        assert_eq!(name, canonical);
        assert_eq!(canonical, "provider/model::Pair");
        for unproved in [
            CoreType::TypeFunctionParameter { depth: 1, index: 0 },
            CoreType::TypeFunctionParameter { depth: 0, index: 1 },
            CoreType::Hole,
            CoreType::Named {
                name: "Pair".into(),
                arguments: vec![],
            },
        ] {
            assert_eq!(function(unproved).normalized_type_function(), None);
        }
        assert_eq!(
            CoreType::TypeFunction {
                parameter_kinds: vec![1],
                body: Box::new(CoreType::TypeFunctionParameter { depth: 0, index: 0 })
            }
            .normalized_type_function(),
            None
        );
    }

    #[test]
    fn preserves_nested_named_type_arguments() {
        let type_ref = lower_typed_type(TypedType::Named {
            name: "Maybe".to_owned(),
            arguments: vec![TypedType::Named {
                name: "String".to_owned(),
                arguments: Vec::new(),
            }],
        });

        assert_eq!(
            type_ref,
            CoreType::Named {
                name: "Maybe".to_owned(),
                arguments: vec![CoreType::Named {
                    name: "String".to_owned(),
                    arguments: Vec::new(),
                }],
            }
        );
    }
}
