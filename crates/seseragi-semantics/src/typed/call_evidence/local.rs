use crate::{
    SymbolNamespace, TypedCallEvidence, TypedConstraint, TypedInstanceEvidence, TypedType,
};
use seseragi_syntax::SurfaceDecl;
use std::collections::BTreeMap;

use super::super::functions::{infer_type_parameters, substitute_type_parameters};
use super::super::instances::{canonical_instance_head_identity, canonical_type_ref};
use super::super::semantic_types::{
    intrinsic_primitive_identity, semantic_values_are_compatible_without_never, SemanticTypeKey,
};
use super::super::TypedResolution;

pub(super) fn infer_local_functional_instance(
    trait_identity: &str,
    trait_name: &str,
    collection: &TypedType,
    resolution: &TypedResolution<'_>,
    scoped: &[super::ScopedCallEvidence],
) -> Option<(TypedType, TypedInstanceEvidence)> {
    let matches = resolution
        .resolved()
        .declarations
        .iter()
        .filter_map(|declaration| {
            infer_functional_instance_candidate(
                declaration,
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

pub(super) fn infer_local_binary_instance(
    trait_identity: &str,
    trait_name: &str,
    left: &TypedType,
    right: &TypedType,
    resolution: &TypedResolution<'_>,
    scoped: &[super::ScopedCallEvidence],
) -> Option<(TypedType, TypedInstanceEvidence)> {
    let matches = instances_taking(Some(left), resolution)
        .into_iter()
        .filter_map(|declaration| {
            infer_binary_instance_candidate(
                declaration,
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

pub(super) fn infer_local_binary_instance_from_partial(
    trait_identity: &str,
    trait_name: &str,
    expected: &[Option<&TypedType>; 3],
    resolution: &TypedResolution<'_>,
    scoped: &[super::ScopedCallEvidence],
) -> Option<([TypedType; 3], TypedInstanceEvidence)> {
    let matches = instances_taking(expected[0], resolution)
        .into_iter()
        .filter_map(|declaration| {
            infer_binary_instance_candidate_from_partial(
                declaration,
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

/// The declarations to try for an operator whose left side is `left`, in the
/// order of the source. An instance for another type of this module can never
/// match, so a module with many of them does not try them all.
fn instances_taking<'a>(
    left: Option<&TypedType>,
    resolution: &'a TypedResolution<'_>,
) -> Vec<&'a SurfaceDecl> {
    let resolved = resolution.resolved();
    let Some(left) = left.map(|left| super::evidence_value(left, resolution)) else {
        return resolved.declarations.iter().collect();
    };
    match left.key {
        SemanticTypeKey::Adt { owner, .. } | SemanticTypeKey::Struct { owner, .. } => {
            resolved.instances_taking(Some(owner))
        }
        SemanticTypeKey::NamedGeneric { .. }
        | SemanticTypeKey::Tuple(_)
        | SemanticTypeKey::Record(_)
        | SemanticTypeKey::Function { .. }
        | SemanticTypeKey::TypeParameter(_)
        | SemanticTypeKey::SchemeParameter(_) => resolved.instances_taking(None),
        _ if intrinsic_primitive_identity(&left).is_some() => resolved.instances_taking(None),
        _ => resolved.declarations.iter().collect(),
    }
}

fn infer_binary_instance_candidate(
    declaration: &SurfaceDecl,
    trait_identity: &str,
    trait_name: &str,
    left: &TypedType,
    right: &TypedType,
    resolution: &TypedResolution<'_>,
    scoped: &[super::ScopedCallEvidence],
) -> Option<(TypedType, TypedInstanceEvidence)> {
    let SurfaceDecl::Instance {
        type_parameters,
        trait_name_span,
        arguments,
        ..
    } = declaration
    else {
        return None;
    };
    let [left_template, right_template, output_template] = arguments.as_slice() else {
        return None;
    };
    let target = resolution.target(*trait_name_span, SymbolNamespace::Trait)?;
    if resolution.symbol(target)?.canonical.as_deref() != Some(trait_identity) {
        return None;
    }
    let left_template = resolution
        .semantic_value_from_type_ref(left_template)
        .type_ref;
    let right_template = resolution
        .semantic_value_from_type_ref(right_template)
        .type_ref;
    let mut substitutions = BTreeMap::<String, TypedType>::new();
    infer_type_parameters(&left_template, left, type_parameters, &mut substitutions);
    infer_type_parameters(&right_template, right, type_parameters, &mut substitutions);
    for (template, actual) in [(&left_template, left), (&right_template, right)] {
        let expected = substitute_type_parameters(template, &substitutions);
        if !semantic_values_are_compatible_without_never(
            &super::evidence_value(&expected, resolution),
            &super::evidence_value(actual, resolution),
        ) {
            return None;
        }
    }
    let output = substitute_type_parameters(
        &resolution
            .semantic_value_from_type_ref(output_template)
            .type_ref,
        &substitutions,
    );
    let constraint = TypedConstraint {
        name: trait_name.to_owned(),
        arguments: vec![left.clone(), right.clone(), output.clone()],
    };
    match_instance(
        declaration,
        trait_identity,
        &constraint,
        resolution,
        scoped,
        &mut Vec::new(),
    )
    .map(|evidence| (output, evidence))
}

fn infer_binary_instance_candidate_from_partial(
    declaration: &SurfaceDecl,
    trait_identity: &str,
    trait_name: &str,
    expected: &[Option<&TypedType>; 3],
    resolution: &TypedResolution<'_>,
    scoped: &[super::ScopedCallEvidence],
) -> Option<([TypedType; 3], TypedInstanceEvidence)> {
    let SurfaceDecl::Instance {
        type_parameters,
        trait_name_span,
        arguments,
        ..
    } = declaration
    else {
        return None;
    };
    let [left_template, right_template, output_template] = arguments.as_slice() else {
        return None;
    };
    let target = resolution.target(*trait_name_span, SymbolNamespace::Trait)?;
    if resolution.symbol(target)?.canonical.as_deref() != Some(trait_identity) {
        return None;
    }
    let templates = [left_template, right_template, output_template]
        .map(|argument| resolution.semantic_value_from_type_ref(argument).type_ref);
    let mut substitutions = BTreeMap::<String, TypedType>::new();
    for (template, actual) in templates.iter().zip(expected) {
        if let Some(actual) = actual {
            infer_type_parameters(template, actual, type_parameters, &mut substitutions);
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
    let head = templates.map(|template| substitute_type_parameters(&template, &substitutions));
    if head
        .iter()
        .any(|type_ref| super::contains_declared_type_parameter(type_ref, type_parameters))
    {
        return None;
    }
    let constraint = TypedConstraint {
        name: trait_name.to_owned(),
        arguments: head.to_vec(),
    };
    match_instance(
        declaration,
        trait_identity,
        &constraint,
        resolution,
        scoped,
        &mut Vec::new(),
    )
    .map(|evidence| (head, evidence))
}

fn infer_functional_instance_candidate(
    declaration: &SurfaceDecl,
    trait_identity: &str,
    trait_name: &str,
    collection: &TypedType,
    resolution: &TypedResolution<'_>,
    scoped: &[super::ScopedCallEvidence],
) -> Option<(TypedType, TypedInstanceEvidence)> {
    let SurfaceDecl::Instance {
        type_parameters,
        trait_name_span,
        arguments,
        ..
    } = declaration
    else {
        return None;
    };
    let [collection_template, element_template] = arguments.as_slice() else {
        return None;
    };
    let target = resolution.target(*trait_name_span, SymbolNamespace::Trait)?;
    if resolution.symbol(target)?.canonical.as_deref() != Some(trait_identity) {
        return None;
    }
    let (collection_template, aligned_collection) = align_partial_constructors(
        &resolution
            .semantic_value_from_type_ref(collection_template)
            .type_ref,
        collection,
    );
    let mut substitutions = BTreeMap::<String, TypedType>::new();
    infer_type_parameters(
        &collection_template,
        &aligned_collection,
        type_parameters,
        &mut substitutions,
    );
    let expected_collection = substitute_type_parameters(&collection_template, &substitutions);
    if !semantic_values_are_compatible_without_never(
        &super::evidence_value(&expected_collection, resolution),
        &super::evidence_value(&aligned_collection, resolution),
    ) {
        return None;
    }
    let element = substitute_type_parameters(
        &resolution
            .semantic_value_from_type_ref(element_template)
            .type_ref,
        &substitutions,
    );
    let constraint = TypedConstraint {
        name: trait_name.to_owned(),
        arguments: vec![collection.clone(), element.clone()],
    };
    match_instance(
        declaration,
        trait_identity,
        &constraint,
        resolution,
        scoped,
        &mut Vec::new(),
    )
    .map(|evidence| (element, evidence))
}

pub(super) fn select_local_instance_in_context(
    trait_identity: &str,
    constraint: &TypedConstraint,
    resolution: &TypedResolution<'_>,
    scoped: &[super::ScopedCallEvidence],
    stack: &mut Vec<(String, Vec<TypedType>)>,
) -> Option<TypedInstanceEvidence> {
    // Only the type that the constraint is about can derive the implementation.
    let (spelling, canonical) = match constraint.arguments.as_slice() {
        [TypedType::Named { name, .. }] => (Some(name.as_str()), None),
        [TypedType::ExternalNamed { canonical, .. }] => (None, Some(canonical.as_str())),
        _ => (None, None),
    };
    let matches = resolution
        .resolved()
        .implementations_for(spelling, canonical)
        .into_iter()
        .filter_map(|declaration| {
            match_instance(
                declaration,
                trait_identity,
                constraint,
                resolution,
                scoped,
                stack,
            )
            .or_else(|| {
                match_derived_display(
                    declaration,
                    trait_identity,
                    constraint,
                    resolution,
                    scoped,
                    stack,
                )
            })
        })
        .take(2)
        .collect::<Vec<_>>();
    match matches.as_slice() {
        [selected] => Some(selected.clone()),
        _ => None,
    }
}

fn match_derived_display(
    declaration: &SurfaceDecl,
    trait_identity: &str,
    constraint: &TypedConstraint,
    resolution: &TypedResolution<'_>,
    scoped: &[super::ScopedCallEvidence],
    stack: &mut Vec<(String, Vec<TypedType>)>,
) -> Option<TypedInstanceEvidence> {
    if !matches!(
        (trait_identity, constraint.name.as_str()),
        ("std/prelude::Eq", "Eq")
            | ("std/prelude::Ord", "Ord")
            | ("std/prelude::Hash", "Hash")
            | ("std/prelude::Show", "Show")
            | ("std/prelude::Debug", "Debug")
            | ("std/prelude::JsonEncode", "JsonEncode")
            | ("std/prelude::JsonDecode", "JsonDecode")
    ) {
        return None;
    }
    let (name, name_span, type_parameters, deriving) = match declaration {
        SurfaceDecl::Type {
            name,
            name_span,
            type_parameters,
            deriving,
            ..
        }
        | SurfaceDecl::Newtype {
            name,
            name_span,
            type_parameters,
            deriving,
            ..
        }
        | SurfaceDecl::Struct {
            name,
            name_span,
            type_parameters,
            deriving,
            ..
        } => (name, *name_span, type_parameters, deriving),
        _ => return None,
    };
    if !deriving
        .iter()
        .any(|derived| derived == constraint.name.as_str())
    {
        return None;
    }
    let canonical = resolution
        .declaration_symbol(name_span, crate::SymbolKind::Type)?
        .canonical
        .as_deref()?;
    let [actual] = constraint.arguments.as_slice() else {
        return None;
    };
    let arguments = match actual {
        TypedType::Named {
            name: actual,
            arguments,
        } if actual == name
            && !super::super::semantic_types::carries_its_owner(
                resolution.resolved(),
                name,
                canonical,
            ) =>
        {
            arguments
        }
        TypedType::ExternalNamed {
            canonical: actual,
            arguments,
            ..
        } if actual == canonical => arguments,
        _ => return None,
    };
    if arguments.len() != type_parameters.len() {
        return None;
    }
    let substitutions = type_parameters
        .iter()
        .zip(arguments)
        .map(|(parameter, argument)| (parameter.name.clone(), argument.clone()))
        .collect::<BTreeMap<_, _>>();
    let requirements = super::super::instances::derived_display_requirements(
        declaration,
        &constraint.name,
        resolution,
    );
    let evidence_arguments = requirements
        .into_iter()
        .map(|template| {
            let required = TypedConstraint {
                name: template.name,
                arguments: template
                    .arguments
                    .iter()
                    .map(|argument| substitute_type_parameters(argument, &substitutions))
                    .collect(),
            };
            let evidence = super::select_resolved_evidence_with_stack(
                &required,
                &format!("std/prelude::{}", required.name),
                resolution,
                scoped,
                stack,
            )?;
            Some(TypedCallEvidence {
                trait_identity: Some(format!("std/prelude::{}", required.name)),
                constraint: required,
                evidence,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    let canonical_head = if type_parameters.is_empty() {
        canonical.to_owned()
    } else {
        format!(
            "{canonical}<{}>",
            (0..type_parameters.len())
                .map(|index| format!("${index}"))
                .collect::<Vec<_>>()
                .join(",")
        )
    };
    Some(TypedInstanceEvidence::Local {
        identity: format!("{}<{canonical_head}>", constraint.name),
        type_arguments: arguments.clone(),
        evidence_arguments,
    })
}

fn match_instance(
    declaration: &SurfaceDecl,
    trait_identity: &str,
    constraint: &TypedConstraint,
    resolution: &TypedResolution<'_>,
    scoped: &[super::ScopedCallEvidence],
    stack: &mut Vec<(String, Vec<TypedType>)>,
) -> Option<TypedInstanceEvidence> {
    let SurfaceDecl::Instance {
        type_parameters,
        trait_name_span,
        arguments,
        constraints,
        ..
    } = declaration
    else {
        return None;
    };
    if arguments.len() != constraint.arguments.len() {
        return None;
    }
    let target = resolution.target(*trait_name_span, SymbolNamespace::Trait)?;
    let symbol = resolution.symbol(target)?;
    if symbol.canonical.as_deref() != Some(trait_identity) {
        return None;
    }

    // Keep declaration owners when matching a head. A local nominal Array<A>
    // must not match the prelude Array type inferred for a literal.
    let templates = arguments
        .iter()
        .map(|argument| resolution.semantic_value_from_type_ref(argument).type_ref)
        .collect::<Vec<_>>();
    let (matching_templates, matching_arguments): (Vec<_>, Vec<_>) = templates
        .iter()
        .zip(&constraint.arguments)
        .map(|(template, actual)| align_partial_constructors(template, actual))
        .unzip();
    let mut substitutions = BTreeMap::<String, TypedType>::new();
    for (template, actual) in matching_templates.iter().zip(&matching_arguments) {
        infer_type_parameters(template, actual, type_parameters, &mut substitutions);
    }
    let type_arguments = type_parameters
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

    let binders = type_parameters
        .iter()
        .enumerate()
        .map(|(index, parameter)| (parameter.name.as_str(), index))
        .collect::<BTreeMap<_, _>>();
    let canonical_arguments = arguments
        .iter()
        .map(|argument| canonical_type_ref(argument, resolution, &binders))
        .collect::<Option<Vec<_>>>()?;
    let supertraits =
        super::direct_supertrait_constraints(*trait_name_span, &constraint.arguments, resolution);
    let mut evidence_arguments = Vec::new();
    for required in supertraits {
        let evidence = super::select_resolved_evidence_with_stack(
            &required.constraint,
            &required.trait_identity,
            resolution,
            scoped,
            stack,
        )?;
        evidence_arguments.push(TypedCallEvidence {
            trait_identity: Some(required.trait_identity),
            constraint: required.constraint,
            evidence,
        });
    }
    for required in constraints {
        let target = resolution.target(required.name_span, SymbolNamespace::Trait)?;
        let required_trait = resolution.symbol(target)?.canonical.clone()?;
        let constraint = TypedConstraint {
            name: required.name.clone(),
            arguments: required
                .arguments
                .iter()
                .map(|argument| resolution.semantic_value_from_type_ref(argument).type_ref)
                .map(|argument| substitute_type_parameters(&argument, &substitutions))
                .collect(),
        };
        let evidence = super::select_resolved_evidence_with_stack(
            &constraint,
            &required_trait,
            resolution,
            scoped,
            stack,
        )?;
        evidence_arguments.push(TypedCallEvidence {
            trait_identity: Some(required_trait),
            constraint,
            evidence,
        });
    }
    Some(TypedInstanceEvidence::Local {
        identity: canonical_instance_head_identity(trait_identity, &canonical_arguments),
        type_arguments,
        evidence_arguments,
    })
}

/// Writes a partly applied constructor the same way in an instance head and in
/// the type it is matched with: `Either<E, _>` and `Either<E>` name the same
/// constructor, also as an argument of another constructor. A hole in the head
/// always stands for an argument the constructor still takes. One in `actual`
/// may also be a type that is not known yet, so it goes only where the head has
/// no argument or has a hole as well.
pub(super) fn align_partial_constructors(
    template: &TypedType,
    actual: &TypedType,
) -> (TypedType, TypedType) {
    let (mut template, mut actual) = (template.clone(), actual.clone());
    align_partial_constructors_in(&mut template, &mut actual);
    (template, actual)
}

fn align_partial_constructors_in(template: &mut TypedType, actual: &mut TypedType) {
    if may_be_type_parameter(template, actual) {
        return;
    }
    let (Some(template), Some(actual)) = (nominal_arguments(template), nominal_arguments(actual))
    else {
        return;
    };
    let open = |arguments: &[TypedType], index: usize| {
        arguments
            .get(index)
            .is_none_or(|argument| *argument == TypedType::Hole)
    };
    let mut written = template.len().max(actual.len());
    while written > 0 && open(template, written - 1) && open(actual, written - 1) {
        written -= 1;
    }
    template.truncate(written);
    actual.truncate(written);
    for (template, actual) in template.iter_mut().zip(actual) {
        align_partial_constructors_in(template, actual);
    }
}

/// `Either<E, _>` as `Either<E>`, also as an argument of another constructor.
/// Only for a comparison with the head of an instance without type parameters:
/// the kind of the trait parameter tells a constructor from a type whose
/// elements are not known yet, so the two never become the same head.
pub(super) fn without_open_arguments(ty: &TypedType) -> TypedType {
    let mut ty = ty.clone();
    if let Some(arguments) = nominal_arguments(&mut ty) {
        while arguments.last() == Some(&TypedType::Hole) {
            arguments.pop();
        }
        for argument in arguments {
            *argument = without_open_arguments(argument);
        }
    }
    ty
}

/// A bare name other than the one it meets may be a type parameter of the
/// instance. That takes the whole type, with the elements not known yet.
fn may_be_type_parameter(template: &TypedType, actual: &TypedType) -> bool {
    let TypedType::Named { name, arguments } = template else {
        return false;
    };
    arguments.is_empty() && !matches!(actual, TypedType::Named { name: other, .. } if other == name)
}

fn nominal_arguments(ty: &mut TypedType) -> Option<&mut Vec<TypedType>> {
    match ty {
        TypedType::Named { arguments, .. } | TypedType::ExternalNamed { arguments, .. } => {
            Some(arguments)
        }
        _ => None,
    }
}
