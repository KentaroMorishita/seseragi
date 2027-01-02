use crate::failure::Lowered;
use crate::{source_span, CoreCallEvidence, CoreType, SourceSpan};
use serde::{Deserialize, Serialize};
use seseragi_semantics::{
    TypedConstraint, TypedInstance, TypedInstanceEvidence, TypedInstanceImplementation,
    TypedInstanceMethod, TypedShowPayloadEvidence,
};
use seseragi_syntax::TypeParameter;

use super::expr::{lower_expr, lower_parameter};
use super::types::lower_typed_type;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoreInstance {
    pub identity: String,
    #[serde(rename = "trait")]
    pub trait_name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub type_parameters: Vec<TypeParameter>,
    pub arguments: Vec<CoreType>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub type_identity: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub constraints: Vec<CoreInstanceConstraint>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub supertrait_count: usize,
    pub origin: SourceSpan,
    pub implementation: CoreInstanceImplementation,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoreInstanceConstraint {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trait_identity: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub arguments: Vec<CoreType>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum CoreInstanceImplementation {
    DerivedShow {
        adt_symbol: String,
        payload_evidence: Vec<CoreShowPayloadEvidence>,
    },
    DerivedJson {
        adt_symbol: String,
        payload_evidence: Vec<CoreShowPayloadEvidence>,
        transparent_newtype: bool,
    },
    DerivedStructural {
        adt_symbol: String,
        payload_evidence: Vec<CoreShowPayloadEvidence>,
        transparent_newtype: bool,
    },
    UserDefined {
        methods: Vec<CoreInstanceMethod>,
    },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoreInstanceMethod {
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub type_parameters: Vec<TypeParameter>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub constraints: Vec<CoreInstanceConstraint>,
    pub parameters: Vec<super::CoreParameter>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub return_type: Option<CoreType>,
    pub body: super::CoreExpr,
    pub origin: SourceSpan,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoreShowPayloadEvidence {
    pub variant_symbol: String,
    pub type_identity: String,
    pub evidence: CoreInstanceEvidence,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum CoreInstanceEvidence {
    Local {
        identity: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        type_arguments: Vec<CoreType>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        evidence_arguments: Vec<CoreCallEvidence>,
    },
    Imported {
        identity: String,
        provider_module: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        type_arguments: Vec<CoreType>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        evidence_arguments: Vec<CoreCallEvidence>,
    },
    Standard {
        identity: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        type_arguments: Vec<CoreType>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        evidence_arguments: Vec<CoreCallEvidence>,
    },
    Parameter {
        index: usize,
    },
}

pub(super) fn lower_instances(
    source: &str,
    instances: Vec<TypedInstance>,
) -> Lowered<Vec<CoreInstance>> {
    instances
        .into_iter()
        .map(|instance| lower_instance(source, instance))
        .collect()
}

fn lower_instance(source: &str, instance: TypedInstance) -> Lowered<CoreInstance> {
    let constraint_identities = instance.constraint_identities;
    Ok(CoreInstance {
        identity: instance.identity,
        trait_name: instance.trait_name,
        type_parameters: instance.type_parameters,
        arguments: instance
            .arguments
            .into_iter()
            .map(lower_typed_type)
            .collect(),
        type_identity: instance.type_identity,
        constraints: instance
            .constraints
            .into_iter()
            .enumerate()
            .map(|(index, constraint)| {
                lower_constraint_with_identity(
                    constraint,
                    constraint_identities.get(index).cloned().flatten(),
                )
            })
            .collect(),
        supertrait_count: instance.supertrait_count,
        origin: source_span(source, instance.origin),
        implementation: match instance.implementation {
            TypedInstanceImplementation::DerivedShow {
                adt_symbol,
                payload_evidence,
            } => CoreInstanceImplementation::DerivedShow {
                adt_symbol,
                payload_evidence: payload_evidence
                    .into_iter()
                    .map(lower_show_payload_evidence)
                    .collect(),
            },
            TypedInstanceImplementation::DerivedJson {
                adt_symbol,
                payload_evidence,
                transparent_newtype,
            } => CoreInstanceImplementation::DerivedJson {
                adt_symbol,
                transparent_newtype,
                payload_evidence: payload_evidence
                    .into_iter()
                    .map(lower_show_payload_evidence)
                    .collect(),
            },
            TypedInstanceImplementation::DerivedStructural {
                adt_symbol,
                payload_evidence,
                transparent_newtype,
            } => CoreInstanceImplementation::DerivedStructural {
                adt_symbol,
                transparent_newtype,
                payload_evidence: payload_evidence
                    .into_iter()
                    .map(lower_show_payload_evidence)
                    .collect(),
            },
            TypedInstanceImplementation::UserDefined { methods } => {
                CoreInstanceImplementation::UserDefined {
                    methods: methods
                        .into_iter()
                        .map(|method| lower_method(source, method))
                        .collect::<Lowered<Vec<_>>>()?,
                }
            }
        },
    })
}

fn is_zero(value: &usize) -> bool {
    *value == 0
}

fn lower_method(source: &str, method: TypedInstanceMethod) -> Lowered<CoreInstanceMethod> {
    let constraint_identities = method.scheme.constraint_identities;
    Ok(CoreInstanceMethod {
        name: method.name,
        type_parameters: method.scheme.type_parameters,
        constraints: method
            .scheme
            .constraints
            .into_iter()
            .enumerate()
            .map(|(index, constraint)| {
                lower_constraint_with_identity(
                    constraint,
                    constraint_identities.get(index).cloned().flatten(),
                )
            })
            .collect(),
        parameters: method.parameters.iter().map(lower_parameter).collect(),
        return_type: method
            .return_type
            .map(lower_typed_type)
            .filter(crate::typescript::result_has_optional_record_field),
        body: lower_expr(source, method.body)?,
        origin: source_span(source, method.origin),
    })
}

fn lower_show_payload_evidence(evidence: TypedShowPayloadEvidence) -> CoreShowPayloadEvidence {
    CoreShowPayloadEvidence {
        variant_symbol: evidence.variant_symbol,
        type_identity: evidence.type_identity,
        evidence: lower_instance_evidence(evidence.evidence),
    }
}

pub(super) fn lower_instance_evidence(evidence: TypedInstanceEvidence) -> CoreInstanceEvidence {
    match evidence {
        TypedInstanceEvidence::Local {
            identity,
            type_arguments,
            evidence_arguments,
        } => CoreInstanceEvidence::Local {
            identity,
            type_arguments: type_arguments.into_iter().map(lower_typed_type).collect(),
            evidence_arguments: evidence_arguments
                .into_iter()
                .map(|evidence| CoreCallEvidence {
                    constraint: lower_constraint_with_identity(
                        evidence.constraint,
                        evidence.trait_identity,
                    ),
                    evidence: lower_instance_evidence(evidence.evidence),
                })
                .collect(),
        },
        TypedInstanceEvidence::Imported {
            identity,
            provider_module,
            type_arguments,
            evidence_arguments,
        } => CoreInstanceEvidence::Imported {
            identity,
            provider_module,
            type_arguments: type_arguments.into_iter().map(lower_typed_type).collect(),
            evidence_arguments: evidence_arguments
                .into_iter()
                .map(|evidence| CoreCallEvidence {
                    constraint: lower_constraint_with_identity(
                        evidence.constraint,
                        evidence.trait_identity,
                    ),
                    evidence: lower_instance_evidence(evidence.evidence),
                })
                .collect(),
        },
        TypedInstanceEvidence::Standard {
            identity,
            type_arguments,
            evidence_arguments,
        } => CoreInstanceEvidence::Standard {
            identity,
            type_arguments: type_arguments.into_iter().map(lower_typed_type).collect(),
            evidence_arguments: evidence_arguments
                .into_iter()
                .map(|evidence| CoreCallEvidence {
                    constraint: lower_constraint_with_identity(
                        evidence.constraint,
                        evidence.trait_identity,
                    ),
                    evidence: lower_instance_evidence(evidence.evidence),
                })
                .collect(),
        },
        TypedInstanceEvidence::Parameter { index } => CoreInstanceEvidence::Parameter { index },
    }
}

pub(super) fn lower_constraint_with_identity(
    constraint: TypedConstraint,
    trait_identity: Option<String>,
) -> CoreInstanceConstraint {
    CoreInstanceConstraint {
        name: constraint.name,
        trait_identity,
        arguments: constraint
            .arguments
            .into_iter()
            .map(lower_typed_type)
            .collect(),
    }
}

#[cfg(test)]
mod tests;
