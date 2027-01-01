use crate::{TypedCallEvidence, TypedConstraint, TypedInstanceEvidence, TypedType};
use seseragi_syntax::InterfaceType;
use std::{cell::OnceCell, collections::BTreeMap};

use super::super::TypedResolution;
use super::super::{
    functions::{infer_type_parameters, substitute_type_parameters},
    semantic_types::{
        semantic_values_are_compatible_without_never, SemanticTypeKey, SemanticValueType,
    },
};

pub(super) fn infer_imported_functional_instance(
    trait_identity: &str,
    trait_name: &str,
    collection: &TypedType,
    resolution: &TypedResolution<'_>,
    scoped: &[super::ScopedCallEvidence],
) -> Option<(TypedType, TypedInstanceEvidence)> {
    let matches = resolution
        .resolved()
        .dependency_instances
        .iter()
        .filter_map(|instance| {
            infer_functional_instance_candidate(
                instance,
                trait_identity,
                trait_name,
                collection,
                resolution,
                scoped,
            )
        })
        .take(2)
        .collect::<Vec<_>>();
    let [selected] = matches.as_slice() else {
        return None;
    };
    Some(selected.clone())
}

pub(super) fn infer_imported_binary_instance(
    trait_identity: &str,
    trait_name: &str,
    left: &TypedType,
    right: &TypedType,
    resolution: &TypedResolution<'_>,
    scoped: &[super::ScopedCallEvidence],
) -> Option<(TypedType, TypedInstanceEvidence)> {
    let matches = resolution
        .resolved()
        .dependency_instances
        .iter()
        .filter_map(|instance| {
            infer_binary_instance_candidate(
                instance,
                trait_identity,
                trait_name,
                left,
                right,
                resolution,
                scoped,
            )
        })
        .take(2)
        .collect::<Vec<_>>();
    let [selected] = matches.as_slice() else {
        return None;
    };
    Some(selected.clone())
}

pub(super) fn infer_imported_binary_instance_from_partial(
    trait_identity: &str,
    trait_name: &str,
    expected: &[Option<&TypedType>; 3],
    resolution: &TypedResolution<'_>,
    scoped: &[super::ScopedCallEvidence],
) -> Option<([TypedType; 3], TypedInstanceEvidence)> {
    let matches = resolution
        .resolved()
        .dependency_instances
        .iter()
        .filter_map(|instance| {
            infer_binary_instance_candidate_from_partial(
                instance,
                trait_identity,
                trait_name,
                expected,
                resolution,
                scoped,
            )
        })
        .take(2)
        .collect::<Vec<_>>();
    let [selected] = matches.as_slice() else {
        return None;
    };
    Some(selected.clone())
}

fn infer_binary_instance_candidate(
    instance: &crate::ResolvedDependencyInstance,
    trait_identity: &str,
    trait_name: &str,
    left: &TypedType,
    right: &TypedType,
    resolution: &TypedResolution<'_>,
    scoped: &[super::ScopedCallEvidence],
) -> Option<(TypedType, TypedInstanceEvidence)> {
    if !same_canonical_trait(instance.trait_identity(), trait_identity) {
        return None;
    }
    let InterfaceType::Apply { arguments, .. } = &instance.head else {
        return None;
    };
    let [left_template, right_template, output_template] = arguments.as_slice() else {
        return None;
    };
    let templates = [left_template, right_template, output_template]
        .into_iter()
        .map(|template| {
            resolution
                .semantic_value_from_imported_type(
                    template.clone(),
                    instance.provider_module(),
                    &instance.type_parameters,
                )
                .map(|value| value.type_ref)
        })
        .collect::<Option<Vec<_>>>()?;
    let mut substitutions = BTreeMap::<String, TypedType>::new();
    infer_type_parameters(
        &templates[0],
        left,
        &instance.type_parameters,
        &mut substitutions,
    );
    infer_type_parameters(
        &templates[1],
        right,
        &instance.type_parameters,
        &mut substitutions,
    );
    for (template, actual) in [(&templates[0], left), (&templates[1], right)] {
        let expected = substitute_type_parameters(template, &substitutions);
        if !semantic_values_are_compatible_without_never(
            &super::evidence_value(&expected, resolution),
            &super::evidence_value(actual, resolution),
        ) {
            return None;
        }
    }
    let output = substitute_type_parameters(&templates[2], &substitutions);
    let constraint = TypedConstraint {
        name: trait_name.to_owned(),
        arguments: vec![left.clone(), right.clone(), output.clone()],
    };
    match_imported_instance(
        instance,
        trait_identity,
        &constraint,
        &OnceCell::new(),
        resolution,
        scoped,
        &mut Vec::new(),
    )
    .map(|evidence| (output, evidence))
}

fn infer_binary_instance_candidate_from_partial(
    instance: &crate::ResolvedDependencyInstance,
    trait_identity: &str,
    trait_name: &str,
    expected: &[Option<&TypedType>; 3],
    resolution: &TypedResolution<'_>,
    scoped: &[super::ScopedCallEvidence],
) -> Option<([TypedType; 3], TypedInstanceEvidence)> {
    if !same_canonical_trait(instance.trait_identity(), trait_identity) {
        return None;
    }
    let InterfaceType::Apply { arguments, .. } = &instance.head else {
        return None;
    };
    let [left_template, right_template, output_template] = arguments.as_slice() else {
        return None;
    };
    let templates = [left_template, right_template, output_template]
        .into_iter()
        .map(|template| {
            resolution
                .semantic_value_from_imported_type(
                    template.clone(),
                    instance.provider_module(),
                    &instance.type_parameters,
                )
                .map(|value| value.type_ref)
        })
        .collect::<Option<Vec<_>>>()?;
    let mut substitutions = BTreeMap::<String, TypedType>::new();
    for (template, actual) in templates.iter().zip(expected) {
        if let Some(actual) = actual {
            infer_type_parameters(
                template,
                actual,
                &instance.type_parameters,
                &mut substitutions,
            );
        }
    }
    for (template, actual) in templates.iter().zip(expected) {
        let Some(actual) = actual else {
            continue;
        };
        let candidate = substitute_type_parameters(template, &substitutions);
        if !semantic_values_are_compatible_without_never(
            &super::evidence_value(&candidate, resolution),
            &super::evidence_value(actual, resolution),
        ) {
            return None;
        }
    }
    let head = templates
        .iter()
        .map(|template| substitute_type_parameters(template, &substitutions))
        .collect::<Vec<_>>();
    if head.iter().any(|type_ref| {
        super::contains_declared_type_parameter(type_ref, &instance.type_parameters)
    }) {
        return None;
    }
    let head: [TypedType; 3] = head.try_into().ok()?;
    let constraint = TypedConstraint {
        name: trait_name.to_owned(),
        arguments: head.to_vec(),
    };
    match_imported_instance(
        instance,
        trait_identity,
        &constraint,
        &OnceCell::new(),
        resolution,
        scoped,
        &mut Vec::new(),
    )
    .map(|evidence| (head, evidence))
}

fn infer_functional_instance_candidate(
    instance: &crate::ResolvedDependencyInstance,
    trait_identity: &str,
    trait_name: &str,
    collection: &TypedType,
    resolution: &TypedResolution<'_>,
    scoped: &[super::ScopedCallEvidence],
) -> Option<(TypedType, TypedInstanceEvidence)> {
    if !same_canonical_trait(instance.trait_identity(), trait_identity) {
        return None;
    }
    let InterfaceType::Apply { arguments, .. } = &instance.head else {
        return None;
    };
    let [collection_template, element_template] = arguments.as_slice() else {
        return None;
    };
    let collection_template = resolution.semantic_value_from_imported_type(
        collection_template.clone(),
        instance.provider_module(),
        &instance.type_parameters,
    )?;
    let (collection_template, aligned_collection) =
        super::local::align_partial_constructors(&collection_template.type_ref, collection);
    let mut substitutions = BTreeMap::<String, TypedType>::new();
    infer_type_parameters(
        &collection_template,
        &aligned_collection,
        &instance.type_parameters,
        &mut substitutions,
    );
    let expected_collection = substitute_type_parameters(&collection_template, &substitutions);
    if !semantic_values_are_compatible_without_never(
        &super::evidence_value(&expected_collection, resolution),
        &super::evidence_value(&aligned_collection, resolution),
    ) {
        return None;
    }
    let element_template = resolution.semantic_value_from_imported_type(
        element_template.clone(),
        instance.provider_module(),
        &instance.type_parameters,
    )?;
    let element = substitute_type_parameters(&element_template.type_ref, &substitutions);
    let constraint = TypedConstraint {
        name: trait_name.to_owned(),
        arguments: vec![collection.clone(), element.clone()],
    };
    match_imported_instance(
        instance,
        trait_identity,
        &constraint,
        &OnceCell::new(),
        resolution,
        scoped,
        &mut Vec::new(),
    )
    .map(|evidence| (element, evidence))
}

pub(super) fn select_imported_instance_in_context(
    trait_identity: &str,
    constraint: &TypedConstraint,
    resolution: &TypedResolution<'_>,
    scoped: &[super::ScopedCallEvidence],
    stack: &mut Vec<(String, Vec<TypedType>)>,
) -> Option<TypedInstanceEvidence> {
    let mut matches = Vec::new();
    let identities = OnceCell::new();
    for instance in &resolution.resolved().dependency_instances {
        if let Some(evidence) = match_imported_instance(
            instance,
            trait_identity,
            constraint,
            &identities,
            resolution,
            scoped,
            stack,
        ) {
            matches.push(evidence);
            if matches.len() == 2 {
                break;
            }
        }
    }
    let [selected] = matches.as_slice() else {
        return None;
    };
    Some(selected.clone())
}

/// `identities` keeps the identities of the arguments of `constraint` for the
/// next instance that it is matched with.
fn match_imported_instance(
    instance: &crate::ResolvedDependencyInstance,
    trait_identity: &str,
    constraint: &TypedConstraint,
    identities: &OnceCell<Option<Vec<String>>>,
    resolution: &TypedResolution<'_>,
    scoped: &[super::ScopedCallEvidence],
    stack: &mut Vec<(String, Vec<TypedType>)>,
) -> Option<TypedInstanceEvidence> {
    if !same_canonical_trait(instance.trait_identity(), trait_identity) {
        return None;
    }
    let (type_arguments, substitutions) = if instance.type_parameters.is_empty() {
        let identities = identities
            .get_or_init(|| {
                constraint
                    .arguments
                    .iter()
                    .map(|argument| {
                        canonical_typed_type(
                            &super::local::without_open_arguments(argument),
                            resolution,
                        )
                    })
                    .collect()
            })
            .as_deref()?;
        if !crate::instance_identity::same_instance_head(
            (instance.trait_identity(), &instance.argument_identities),
            (trait_identity, identities),
        ) {
            return None;
        }
        (Vec::new(), BTreeMap::new())
    } else {
        let InterfaceType::Apply { arguments, .. } = &instance.head else {
            return None;
        };
        if arguments.len() != constraint.arguments.len() {
            return None;
        }
        let templates = arguments
            .iter()
            .cloned()
            .map(|argument| {
                resolution
                    .semantic_value_from_imported_type(
                        argument,
                        instance.provider_module(),
                        &instance.type_parameters,
                    )
                    .map(|value| value.type_ref)
            })
            .collect::<Option<Vec<_>>>()?;
        let (matching_templates, matching_arguments): (Vec<_>, Vec<_>) = templates
            .iter()
            .zip(&constraint.arguments)
            .map(|(template, actual)| super::local::align_partial_constructors(template, actual))
            .unzip();
        let mut substitutions = BTreeMap::<String, TypedType>::new();
        for (template, actual) in matching_templates.iter().zip(&matching_arguments) {
            infer_type_parameters(
                template,
                actual,
                &instance.type_parameters,
                &mut substitutions,
            );
        }
        let type_arguments = instance
            .type_parameters
            .iter()
            .map(|parameter| substitutions.get(&parameter.name).cloned())
            .collect::<Option<Vec<_>>>()?;
        let matches = matching_templates
            .iter()
            .map(|template| substitute_type_parameters(template, &substitutions))
            .zip(&matching_arguments)
            .all(|(expected, actual)| {
                semantic_values_are_compatible_without_never(
                    &super::evidence_value(&expected, resolution),
                    &super::evidence_value(actual, resolution),
                )
            });
        if !matches {
            return None;
        }
        (type_arguments, substitutions)
    };

    let evidence_arguments = instance
        .constraints
        .iter()
        .map(|required| {
            let constraint = TypedConstraint {
                name: required.name.clone(),
                arguments: required
                    .arguments
                    .iter()
                    .cloned()
                    .map(|argument| {
                        resolution
                            .semantic_value_from_imported_type(
                                argument,
                                instance.provider_module(),
                                &instance.type_parameters,
                            )
                            .map(|value| {
                                substitute_type_parameters(&value.type_ref, &substitutions)
                            })
                    })
                    .collect::<Option<Vec<_>>>()?,
            };
            let evidence = select_required_evidence(
                required.trait_identity.as_deref(),
                &constraint,
                resolution,
                scoped,
                stack,
            )?;
            Some(TypedCallEvidence {
                trait_identity: required.trait_identity.clone(),
                constraint,
                evidence,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(TypedInstanceEvidence::Imported {
        identity: instance.identity().to_owned(),
        provider_module: instance.provider_module().to_owned(),
        type_arguments,
        evidence_arguments,
    })
}

pub(super) fn same_canonical_trait(left: &str, right: &str) -> bool {
    crate::instance_identity::same_trait_identity(left, right)
}

fn select_required_evidence(
    trait_identity: Option<&str>,
    constraint: &TypedConstraint,
    resolution: &TypedResolution<'_>,
    scoped: &[super::ScopedCallEvidence],
    stack: &mut Vec<(String, Vec<TypedType>)>,
) -> Option<TypedInstanceEvidence> {
    if let Some(trait_identity) = trait_identity {
        return super::select_resolved_evidence_with_stack(
            constraint,
            trait_identity,
            resolution,
            scoped,
            stack,
        );
    }
    super::select_standard_instance(trait_identity, constraint)
}

fn canonical_typed_type(type_ref: &TypedType, resolution: &TypedResolution<'_>) -> Option<String> {
    let value = resolution.semantic_value_from_typed_type(type_ref);
    canonical_semantic_value(&value, resolution)
}

fn canonical_semantic_value(
    value: &SemanticValueType,
    resolution: &TypedResolution<'_>,
) -> Option<String> {
    match &value.key {
        SemanticTypeKey::Adt { owner, arguments }
        | SemanticTypeKey::Struct { owner, arguments } => {
            let symbol = resolution.symbol(*owner)?;
            let constructor = symbol
                .canonical
                .clone()
                .unwrap_or_else(|| symbol.spelling.clone());
            canonical_application(constructor, arguments, resolution)
        }
        SemanticTypeKey::ExternalNominal {
            canonical,
            arguments,
        } => canonical_application(canonical.clone(), arguments, resolution),
        SemanticTypeKey::NamedGeneric { name, arguments } => {
            canonical_application(canonical_constructor(name), arguments, resolution)
        }
        SemanticTypeKey::Tuple(elements) => {
            let TypedType::Tuple { elements: types } = &value.type_ref else {
                return None;
            };
            if elements.len() != types.len() {
                return None;
            }
            Some(format!(
                "({})",
                types
                    .iter()
                    .zip(elements)
                    .map(|(type_ref, key)| {
                        canonical_semantic_value(
                            &SemanticValueType {
                                type_ref: type_ref.clone(),
                                key: key.clone(),
                            },
                            resolution,
                        )
                    })
                    .collect::<Option<Vec<_>>>()?
                    .join(",")
            ))
        }
        SemanticTypeKey::Record(values) => {
            let TypedType::Record { closed, fields } = &value.type_ref else {
                return None;
            };
            let mut fields = fields
                .iter()
                .map(|field| {
                    Some(format!(
                        "{}{}:{}",
                        field.name,
                        if field.optional { "?" } else { "" },
                        canonical_semantic_value(values.get(&field.name)?, resolution)?
                    ))
                })
                .collect::<Option<Vec<_>>>()?;
            fields.sort();
            Some(format!(
                "{}{{{}}}",
                if *closed { "" } else { "open" },
                fields.join(",")
            ))
        }
        SemanticTypeKey::Function { parameter, result } => Some(format!(
            "({}->{})",
            canonical_semantic_value(parameter, resolution)?,
            canonical_semantic_value(result, resolution)?,
        )),
        SemanticTypeKey::Other
        | SemanticTypeKey::TypeFunction { .. }
        | SemanticTypeKey::RequirementMerge(_) => canonical_other_type(&value.type_ref, resolution),
        SemanticTypeKey::Invalid
        | SemanticTypeKey::TypeParameter(_)
        | SemanticTypeKey::Application { .. }
        | SemanticTypeKey::SchemeParameter(_) => None,
    }
}

fn canonical_application(
    constructor: String,
    arguments: &[SemanticValueType],
    resolution: &TypedResolution<'_>,
) -> Option<String> {
    if arguments.is_empty() {
        return Some(constructor);
    }
    Some(format!(
        "{constructor}<{}>",
        arguments
            .iter()
            .map(|argument| canonical_semantic_value(argument, resolution))
            .collect::<Option<Vec<_>>>()?
            .join(",")
    ))
}

fn canonical_other_type(type_ref: &TypedType, resolution: &TypedResolution<'_>) -> Option<String> {
    match type_ref {
        TypedType::TypeFunction {
            parameter_kinds,
            body,
        } => Some(format!(
            "lambda[{}]({})",
            parameter_kinds
                .iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(","),
            canonical_typed_type(body, resolution)?,
        )),
        TypedType::TypeFunctionParameter { depth, index } => Some(format!("@{depth}:{index}")),
        TypedType::Named { name, arguments } => canonical_named(name, arguments, resolution),
        TypedType::ExternalNamed {
            canonical,
            arguments,
            ..
        } => canonical_named(canonical, arguments, resolution),
        TypedType::Hole => None,
        TypedType::Tuple { elements } => Some(format!(
            "({})",
            elements
                .iter()
                .map(|element| canonical_typed_type(element, resolution))
                .collect::<Option<Vec<_>>>()?
                .join(",")
        )),
        TypedType::Function { parameter, result } => Some(format!(
            "({}->{})",
            canonical_typed_type(parameter, resolution)?,
            canonical_typed_type(result, resolution)?
        )),
        TypedType::Record { closed, fields } => {
            let mut fields = fields
                .iter()
                .map(|field| {
                    Some(format!(
                        "{}{}:{}",
                        field.name,
                        if field.optional { "?" } else { "" },
                        canonical_typed_type(&field.type_ref, resolution)?
                    ))
                })
                .collect::<Option<Vec<_>>>()?;
            fields.sort();
            Some(format!(
                "{}{{{}}}",
                if *closed { "" } else { "open" },
                fields.join(",")
            ))
        }
        TypedType::RequirementMerge { operands } => Some(
            operands
                .iter()
                .map(|operand| canonical_typed_type(operand, resolution))
                .collect::<Option<Vec<_>>>()?
                .join("&"),
        ),
    }
}

/// The name of a type constructor as an instance head records it. A type of
/// the prelude, such as `Int` or `Array`, is named with its module.
fn canonical_constructor(constructor: &str) -> String {
    if crate::prelude::is_standalone_symbol(crate::SymbolNamespace::Type, constructor)
        || crate::prelude::sum_type_for_symbol(crate::SymbolNamespace::Type, constructor).is_some()
    {
        format!("std/prelude::{constructor}")
    } else {
        constructor.to_owned()
    }
}

fn canonical_named(
    constructor: &str,
    arguments: &[TypedType],
    resolution: &TypedResolution<'_>,
) -> Option<String> {
    let constructor = canonical_constructor(constructor);
    if arguments.is_empty() {
        return Some(constructor);
    }
    Some(format!(
        "{constructor}<{}>",
        arguments
            .iter()
            .map(|argument| canonical_typed_type(argument, resolution))
            .collect::<Option<Vec<_>>>()?
            .join(",")
    ))
}
