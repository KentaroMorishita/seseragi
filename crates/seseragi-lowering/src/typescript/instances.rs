use crate::typescript::types::TypeScriptTypeContext;
use std::collections::BTreeMap;

use crate::{
    CoreAdt, CoreInstance, CoreInstanceImplementation, CoreInstanceMethod, CoreStruct, SourceSpan,
};
use serde::{Deserialize, Serialize};
use seseragi_syntax::TypeParameter;

use super::names::{local_name, safe_identifier};
use super::runtime::{
    collect_expr_runtime_imports, collect_expr_runtime_requirements,
    collect_type_runtime_requirement,
};
use super::types::{lower_core_parameter_to_typescript, type_ref_from_core_type};
use super::{
    expr::{lower_core_expr_to_typescript, typescript_expr_contains_await},
    push_import_unique, push_unique, TypeScriptExpr, TypeScriptImport, TypeScriptParameter,
    TypeScriptType, TypeScriptTypeImport,
};

mod evidence;

use crate::failure::{missing_derived_evidence, Lowered};

use evidence::resolve_show_dictionary;

const SHOW_DICTIONARY_FEATURE: &str = "core.show.dictionary";
const SHOW_DICTIONARY_TYPE_LOCAL: &str = "_ssrg_show_Show";
const DEBUG_DICTIONARY_FEATURE: &str = "core.debug.dictionary";
const DEBUG_DICTIONARY_TYPE_LOCAL: &str = "_ssrg_debug_Debug";
const BOUNDED_SHOW_FEATURE: &str = "core.show.bounded";
const BOUNDED_SHOW_LOCAL: &str = "_ssrg_show_boundedShow";
const BOUNDED_DEBUG_FEATURE: &str = "core.debug.bounded";
const BOUNDED_DEBUG_LOCAL: &str = "_ssrg_debug_boundedDebug";
const JSON_ENCODE_DICTIONARY_FEATURE: &str = "json.encode-dictionary-type";
const JSON_ENCODE_DICTIONARY_LOCAL: &str = "_ssrg_json_JsonEncode";
const JSON_DECODE_DICTIONARY_FEATURE: &str = "json.decode-dictionary-type";
const JSON_DECODE_DICTIONARY_LOCAL: &str = "_ssrg_json_JsonDecode";

pub(crate) fn evidence_parameter_name(index: usize) -> String {
    format!("__ssrg$evidence${index}")
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypeScriptInstance {
    pub identity: String,
    #[serde(rename = "trait")]
    pub trait_name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub type_parameters: Vec<TypeParameter>,
    pub arguments: Vec<TypeScriptType>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub type_identity: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub constraints: Vec<TypeScriptInstanceConstraint>,
    #[serde(default, skip_serializing_if = "super::is_zero")]
    pub supertrait_count: usize,
    pub origin: SourceSpan,
    pub dictionary_export: String,
    pub implementation: TypeScriptInstanceImplementation,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypeScriptInstanceConstraint {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trait_identity: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub arguments: Vec<TypeScriptType>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum TypeScriptInstanceImplementation {
    DerivedShow {
        adt_name: String,
        variants: Vec<TypeScriptDerivedShowVariant>,
    },
    DerivedStructShow {
        struct_name: String,
        fields: Vec<TypeScriptDerivedShowField>,
    },
    DerivedJson {
        adt_name: String,
        variants: Vec<TypeScriptDerivedShowVariant>,
        #[serde(default, skip_serializing_if = "super::is_false")]
        transparent_newtype: bool,
    },
    DerivedStructJson {
        struct_name: String,
        fields: Vec<TypeScriptDerivedShowField>,
    },
    DerivedStructural {
        adt_name: String,
        variants: Vec<TypeScriptDerivedShowVariant>,
        #[serde(default, skip_serializing_if = "super::is_false")]
        transparent_newtype: bool,
    },
    DerivedStructStructural {
        struct_name: String,
        fields: Vec<TypeScriptDerivedShowField>,
    },
    UserDefined {
        methods: Vec<TypeScriptInstanceMethod>,
    },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypeScriptInstanceMethod {
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub type_parameters: Vec<TypeParameter>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub constraints: Vec<TypeScriptInstanceConstraint>,
    #[serde(default, skip_serializing_if = "super::is_false")]
    pub is_async: bool,
    pub parameters: Vec<TypeScriptParameter>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub return_type: Option<TypeScriptType>,
    pub body: TypeScriptExpr,
    pub origin: SourceSpan,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypeScriptDerivedShowVariant {
    pub name: String,
    pub tag: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payload: Option<TypeScriptDerivedShowPayload>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypeScriptDerivedShowPayload {
    #[serde(rename = "type")]
    pub type_ref: TypeScriptType,
    pub dictionary: TypeScriptShowDictionaryReference,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypeScriptDerivedShowField {
    pub name: String,
    #[serde(rename = "type")]
    pub type_ref: TypeScriptType,
    pub dictionary: TypeScriptShowDictionaryReference,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum TypeScriptShowDictionaryReference {
    Runtime {
        identity: String,
        feature: String,
        local: String,
    },
    Local {
        identity: String,
        dictionary_export: String,
    },
    Imported {
        identity: String,
        provider_module: String,
        local: String,
    },
    Expression {
        expression: Box<TypeScriptExpr>,
    },
}

pub(super) fn lower_core_instances_to_typescript(
    instances: &[CoreInstance],
    adts: &[CoreAdt],
    structs: &[CoreStruct],
    imported_instance_names: &BTreeMap<(String, String), String>,
    imported_value_names: &BTreeMap<String, String>,
    imported_type_names: &TypeScriptTypeContext,
    runtime_requirements: &mut Vec<String>,
    imports: &mut Vec<TypeScriptImport>,
    type_imports: &mut Vec<TypeScriptTypeImport>,
) -> Lowered<Vec<TypeScriptInstance>> {
    if instances.is_empty() {
        return Ok(Vec::new());
    }

    if instances.iter().any(|instance| {
        instance.trait_name == "Show"
            && matches!(
                instance.implementation,
                CoreInstanceImplementation::DerivedShow { .. }
            )
    }) {
        push_unique(runtime_requirements, SHOW_DICTIONARY_FEATURE);
        push_unique(runtime_requirements, BOUNDED_SHOW_FEATURE);
        push_import_unique(
            imports,
            TypeScriptImport {
                feature: BOUNDED_SHOW_FEATURE.to_owned(),
                local: BOUNDED_SHOW_LOCAL.to_owned(),
            },
        );
        push_type_import_unique(
            type_imports,
            TypeScriptTypeImport {
                feature: SHOW_DICTIONARY_FEATURE.to_owned(),
                local: SHOW_DICTIONARY_TYPE_LOCAL.to_owned(),
            },
        );
    }
    if instances.iter().any(|instance| {
        instance.trait_name == "JsonEncode"
            && matches!(
                instance.implementation,
                CoreInstanceImplementation::DerivedJson { .. }
            )
    }) {
        push_unique(runtime_requirements, JSON_ENCODE_DICTIONARY_FEATURE);
        push_type_import_unique(
            type_imports,
            TypeScriptTypeImport {
                feature: JSON_ENCODE_DICTIONARY_FEATURE.to_owned(),
                local: JSON_ENCODE_DICTIONARY_LOCAL.to_owned(),
            },
        );
    }
    if instances.iter().any(|instance| {
        instance.trait_name == "JsonDecode"
            && matches!(
                instance.implementation,
                CoreInstanceImplementation::DerivedJson { .. }
            )
    }) {
        push_unique(runtime_requirements, JSON_DECODE_DICTIONARY_FEATURE);
        push_type_import_unique(
            type_imports,
            TypeScriptTypeImport {
                feature: JSON_DECODE_DICTIONARY_FEATURE.to_owned(),
                local: JSON_DECODE_DICTIONARY_LOCAL.to_owned(),
            },
        );
    }
    if instances.iter().any(|instance| {
        instance.trait_name == "Debug"
            && matches!(
                instance.implementation,
                CoreInstanceImplementation::DerivedShow { .. }
            )
    }) {
        push_unique(runtime_requirements, DEBUG_DICTIONARY_FEATURE);
        push_unique(runtime_requirements, BOUNDED_DEBUG_FEATURE);
        push_import_unique(
            imports,
            TypeScriptImport {
                feature: BOUNDED_DEBUG_FEATURE.to_owned(),
                local: BOUNDED_DEBUG_LOCAL.to_owned(),
            },
        );
        push_type_import_unique(
            type_imports,
            TypeScriptTypeImport {
                feature: DEBUG_DICTIONARY_FEATURE.to_owned(),
                local: DEBUG_DICTIONARY_TYPE_LOCAL.to_owned(),
            },
        );
    }
    let dictionary_exports = instances
        .iter()
        .enumerate()
        .map(|(index, instance)| {
            (
                instance.identity.as_str(),
                dictionary_export_name(&instance.trait_name, index),
            )
        })
        .collect::<BTreeMap<_, _>>();
    let context = InstanceLoweringContext {
        adts,
        structs,
        dictionary_exports: &dictionary_exports,
        imported_instance_names,
        imported_value_names,
        imported_type_names,
    };

    instances
        .iter()
        .enumerate()
        .map(|(index, instance)| {
            lower_instance(index, instance, &context, runtime_requirements, imports)
                .map_err(|error| error.at(&instance.origin))
        })
        .collect()
}

#[derive(Clone, Copy)]
struct InstanceLoweringContext<'a> {
    adts: &'a [CoreAdt],
    structs: &'a [CoreStruct],
    dictionary_exports: &'a BTreeMap<&'a str, String>,
    imported_instance_names: &'a BTreeMap<(String, String), String>,
    imported_value_names: &'a BTreeMap<String, String>,
    imported_type_names: &'a TypeScriptTypeContext,
}

fn lower_instance(
    index: usize,
    instance: &CoreInstance,
    context: &InstanceLoweringContext<'_>,
    runtime_requirements: &mut Vec<String>,
    imports: &mut Vec<TypeScriptImport>,
) -> Lowered<TypeScriptInstance> {
    let scoped_types = context
        .imported_type_names
        .with_parameters(&instance.type_parameters)
        .with_origin(&instance.origin);
    let context = &InstanceLoweringContext {
        imported_type_names: &scoped_types,
        ..*context
    };
    let implementation = match &instance.implementation {
        CoreInstanceImplementation::DerivedShow {
            adt_symbol,
            payload_evidence,
        } => {
            if let Some(adt) = context.adts.iter().find(|adt| adt.symbol == *adt_symbol) {
                let variants = adt
                    .variants
                    .iter()
                    .map(|variant| {
                        Ok(TypeScriptDerivedShowVariant {
                            name: local_name(&variant.symbol),
                            tag: variant.name.clone(),
                            payload: variant
                                .payload
                                .as_ref()
                                .map(|payload| {
                                    let evidence = payload_evidence
                                        .iter()
                                        .find(|evidence| evidence.variant_symbol == variant.symbol)
                                        .ok_or_else(|| {
                                            missing_derived_evidence(
                                        "selected DerivedShow payload must retain typed evidence",
                                    )
                                        })?;
                                    Ok(TypeScriptDerivedShowPayload {
                                        type_ref: type_ref_from_core_type(
                                            payload,
                                            context.imported_type_names,
                                        )?,
                                        dictionary: resolve_show_dictionary(
                                            &evidence.evidence,
                                            context.dictionary_exports,
                                            context.imported_instance_names,
                                            context.imported_value_names,
                                            context.imported_type_names,
                                            runtime_requirements,
                                            imports,
                                        )?,
                                    })
                                })
                                .transpose()?,
                        })
                    })
                    .collect::<Lowered<_>>()?;
                TypeScriptInstanceImplementation::DerivedShow {
                    adt_name: local_name(&adt.symbol),
                    variants,
                }
            } else {
                let structure = context
                    .structs
                    .iter()
                    .find(|structure| structure.symbol == *adt_symbol)
                    .ok_or_else(|| {
                        missing_derived_evidence(
                            "selected DerivedShow instance must reference a lowered nominal type",
                        )
                    })?;
                let fields = structure
                    .fields
                    .iter()
                    .map(|field| {
                        let evidence = payload_evidence
                            .iter()
                            .find(|evidence| evidence.variant_symbol == field.name)
                            .ok_or_else(|| {
                                missing_derived_evidence(
                                    "selected DerivedShow field must retain typed evidence",
                                )
                            })?;
                        Ok(TypeScriptDerivedShowField {
                            name: field.name.clone(),
                            type_ref: type_ref_from_core_type(
                                &field.type_ref,
                                context.imported_type_names,
                            )?,
                            dictionary: resolve_show_dictionary(
                                &evidence.evidence,
                                context.dictionary_exports,
                                context.imported_instance_names,
                                context.imported_value_names,
                                context.imported_type_names,
                                runtime_requirements,
                                imports,
                            )?,
                        })
                    })
                    .collect::<Lowered<_>>()?;
                TypeScriptInstanceImplementation::DerivedStructShow {
                    struct_name: local_name(&structure.symbol),
                    fields,
                }
            }
        }
        CoreInstanceImplementation::DerivedJson {
            adt_symbol,
            payload_evidence,
            transparent_newtype,
        } => lower_derived_value_instance(
            instance,
            adt_symbol,
            payload_evidence,
            *transparent_newtype,
            context,
            runtime_requirements,
            imports,
        )?,
        CoreInstanceImplementation::DerivedStructural {
            adt_symbol,
            payload_evidence,
            transparent_newtype,
        } => lower_derived_value_instance(
            instance,
            adt_symbol,
            payload_evidence,
            *transparent_newtype,
            context,
            runtime_requirements,
            imports,
        )?,
        CoreInstanceImplementation::UserDefined { methods } => {
            TypeScriptInstanceImplementation::UserDefined {
                methods: methods
                    .iter()
                    .map(|method| {
                        lower_method(instance, method, context, runtime_requirements, imports)
                    })
                    .collect::<Lowered<_>>()?,
            }
        }
    };

    Ok(TypeScriptInstance {
        identity: instance.identity.clone(),
        trait_name: instance.trait_name.clone(),
        type_parameters: instance.type_parameters.clone(),
        arguments: instance
            .arguments
            .iter()
            .map(|argument| type_ref_from_core_type(argument, context.imported_type_names))
            .collect::<Lowered<Vec<_>>>()?,
        type_identity: instance.type_identity.clone(),
        constraints: instance
            .constraints
            .iter()
            .map(|constraint| {
                Ok(TypeScriptInstanceConstraint {
                    name: constraint.name.clone(),
                    trait_identity: constraint.trait_identity.clone(),
                    arguments: constraint
                        .arguments
                        .iter()
                        .map(|argument| {
                            type_ref_from_core_type(argument, context.imported_type_names)
                        })
                        .collect::<Lowered<Vec<_>>>()?,
                })
            })
            .collect::<Lowered<Vec<_>>>()?,
        supertrait_count: instance.supertrait_count,
        origin: instance.origin.clone(),
        dictionary_export: dictionary_export_name(&instance.trait_name, index),
        implementation,
    })
}

fn lower_derived_value_instance(
    instance: &CoreInstance,
    adt_symbol: &str,
    payload_evidence: &[crate::CoreShowPayloadEvidence],
    transparent_newtype: bool,
    context: &InstanceLoweringContext<'_>,
    runtime_requirements: &mut Vec<String>,
    imports: &mut Vec<TypeScriptImport>,
) -> Lowered<TypeScriptInstanceImplementation> {
    let is_json = matches!(
        instance.implementation,
        CoreInstanceImplementation::DerivedJson { .. }
    );
    if let Some(adt) = context.adts.iter().find(|adt| adt.symbol == adt_symbol) {
        let variants = adt
            .variants
            .iter()
            .map(|variant| {
                Ok(TypeScriptDerivedShowVariant {
                    name: local_name(&variant.symbol),
                    tag: variant.name.clone(),
                    payload: variant
                        .payload
                        .as_ref()
                        .map(|payload| {
                            let evidence = payload_evidence
                                .iter()
                                .find(|evidence| evidence.variant_symbol == variant.symbol)
                                .ok_or_else(|| {
                                    missing_derived_evidence(
                                        "selected derived payload must retain typed evidence",
                                    )
                                })?;
                            Ok(TypeScriptDerivedShowPayload {
                                type_ref: type_ref_from_core_type(
                                    payload,
                                    context.imported_type_names,
                                )?,
                                dictionary: resolve_show_dictionary(
                                    &evidence.evidence,
                                    context.dictionary_exports,
                                    context.imported_instance_names,
                                    context.imported_value_names,
                                    context.imported_type_names,
                                    runtime_requirements,
                                    imports,
                                )?,
                            })
                        })
                        .transpose()?,
                })
            })
            .collect::<Lowered<_>>()?;
        if is_json {
            push_derived_json_helper(
                &instance.trait_name,
                if transparent_newtype {
                    "newtype"
                } else {
                    "adt"
                },
                runtime_requirements,
                imports,
            )?;
        }
        Ok(if is_json {
            TypeScriptInstanceImplementation::DerivedJson {
                adt_name: local_name(&adt.symbol),
                variants,
                transparent_newtype,
            }
        } else {
            TypeScriptInstanceImplementation::DerivedStructural {
                adt_name: local_name(&adt.symbol),
                variants,
                transparent_newtype,
            }
        })
    } else {
        let structure = context
            .structs
            .iter()
            .find(|structure| structure.symbol == adt_symbol)
            .ok_or_else(|| {
                missing_derived_evidence(
                    "selected derived instance must reference a lowered nominal type",
                )
            })?;
        let fields = structure
            .fields
            .iter()
            .map(|field| {
                let evidence = payload_evidence
                    .iter()
                    .find(|evidence| evidence.variant_symbol == field.name)
                    .ok_or_else(|| {
                        missing_derived_evidence(
                            "selected derived field must retain typed evidence",
                        )
                    })?;
                Ok(TypeScriptDerivedShowField {
                    name: field.name.clone(),
                    type_ref: type_ref_from_core_type(
                        &field.type_ref,
                        context.imported_type_names,
                    )?,
                    dictionary: resolve_show_dictionary(
                        &evidence.evidence,
                        context.dictionary_exports,
                        context.imported_instance_names,
                        context.imported_value_names,
                        context.imported_type_names,
                        runtime_requirements,
                        imports,
                    )?,
                })
            })
            .collect::<Lowered<_>>()?;
        if is_json {
            push_derived_json_helper(
                &instance.trait_name,
                "struct",
                runtime_requirements,
                imports,
            )?;
        }
        Ok(if is_json {
            TypeScriptInstanceImplementation::DerivedStructJson {
                struct_name: local_name(&structure.symbol),
                fields,
            }
        } else {
            TypeScriptInstanceImplementation::DerivedStructStructural {
                struct_name: local_name(&structure.symbol),
                fields,
            }
        })
    }
}

fn push_derived_json_helper(
    trait_name: &str,
    shape: &str,
    runtime_requirements: &mut Vec<String>,
    imports: &mut Vec<TypeScriptImport>,
) -> Lowered<()> {
    let direction = match trait_name {
        "JsonEncode" => "encode",
        "JsonDecode" => "decode",
        _ => {
            return Err(missing_derived_evidence(
                "JSON helper requested for non-JSON trait",
            ))
        }
    };
    let feature = format!("json.derived-{shape}.{direction}");
    let local = format!("_ssrg_json_derived{shape}_{direction}");
    push_unique(runtime_requirements, &feature);
    push_import_unique(imports, TypeScriptImport { feature, local });
    Ok(())
}

/// An operator in an `impl` becomes an instance that covers the same source as
/// its one method. Its source name is the operator, not the trait method.
fn method_source_name<'a>(instance: &CoreInstance, method: &'a CoreInstanceMethod) -> &'a str {
    (instance.origin == method.origin)
        .then(|| seseragi_syntax::impl_operator_spelling(&instance.trait_name, &method.name))
        .flatten()
        .unwrap_or(&method.name)
}

fn lower_method(
    instance: &CoreInstance,
    method: &CoreInstanceMethod,
    context: &InstanceLoweringContext<'_>,
    runtime_requirements: &mut Vec<String>,
    imports: &mut Vec<TypeScriptImport>,
) -> Lowered<TypeScriptInstanceMethod> {
    let scoped_types = context
        .imported_type_names
        .with_parameters(&method.type_parameters)
        .with_origin(&method.origin)
        .in_function(method_source_name(instance, method));
    let type_constructor_parameters = method
        .type_parameters
        .iter()
        .filter(|parameter| parameter.is_constructor())
        .map(|parameter| parameter.name.clone())
        .collect::<Vec<_>>();
    for parameter in &method.parameters {
        collect_type_runtime_requirement(&parameter.type_ref, runtime_requirements);
    }
    collect_expr_runtime_requirements(&method.body, runtime_requirements);
    collect_expr_runtime_imports(&method.body, imports);
    let body = lower_core_expr_to_typescript(
        method.body.clone(),
        context.imported_value_names,
        &scoped_types,
    )?;
    let is_async = typescript_expr_contains_await(&body);
    let return_type = if !is_async && type_constructor_parameters.is_empty() {
        method
            .return_type
            .as_ref()
            .filter(|ty| {
                collect_type_runtime_requirement(ty, runtime_requirements);
                crate::typescript::result_has_optional_record_field(ty)
            })
            .map(|ty| type_ref_from_core_type(ty, &scoped_types))
            .transpose()?
    } else {
        None
    };
    Ok(TypeScriptInstanceMethod {
        name: method.name.clone(),
        type_parameters: method.type_parameters.clone(),
        constraints: method
            .constraints
            .iter()
            .map(|constraint| {
                Ok(TypeScriptInstanceConstraint {
                    name: constraint.name.clone(),
                    trait_identity: constraint.trait_identity.clone(),
                    arguments: constraint
                        .arguments
                        .iter()
                        .map(|argument| type_ref_from_core_type(argument, &scoped_types))
                        .collect::<Lowered<Vec<_>>>()?,
                })
            })
            .collect::<Lowered<Vec<_>>>()?,
        is_async,
        parameters: method
            .parameters
            .iter()
            .cloned()
            .map(|parameter| {
                lower_core_parameter_to_typescript(
                    parameter,
                    &scoped_types,
                    &type_constructor_parameters,
                )
            })
            .collect::<Lowered<Vec<_>>>()?,
        return_type,
        body,
        origin: method.origin.clone(),
    })
}

pub(super) fn dictionary_export_name(trait_name: &str, index: usize) -> String {
    format!("__ssrg$instance${}${index}", safe_identifier(trait_name))
}

pub(super) fn local_instance_expression_key(identity: &str) -> String {
    format!("@seseragi-instance::{identity}")
}

fn push_type_import_unique(imports: &mut Vec<TypeScriptTypeImport>, import: TypeScriptTypeImport) {
    if !imports
        .iter()
        .any(|existing| existing.feature == import.feature && existing.local == import.local)
    {
        imports.push(import);
    }
}

#[cfg(test)]
mod tests;
