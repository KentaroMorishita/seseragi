use crate::{TypedConstraint, TypedRecordField, TypedType};
use seseragi_syntax::TypeParameter;
use std::collections::{BTreeMap, BTreeSet};

use super::widening::{tuple_elements, widen_arguments};
use super::{application_result_type_from, TopLevelPureFunction};
use crate::typed::semantic_types::{
    applied_argument, instantiate_callable_indexed_with_display_types,
    intrinsic_primitive_identity, substitute_remaining_scheme_parameters, SemanticTypeKey,
    SemanticValueType,
};
use crate::typed::type_ref::typed_type_contains_hole;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct InstantiatedApplication {
    pub(crate) parameters: Vec<SemanticValueType>,
    pub(crate) result: SemanticValueType,
    pub(crate) constraints: Vec<TypedConstraint>,
    pub(crate) evidence_constraints: Vec<TypedConstraint>,
    pub(crate) constraint_identities: Vec<Option<String>>,
    pub(crate) resolved_type_parameters: BTreeSet<String>,
    /// Parameters that one more argument can still widen (spec 5.5, 5.6).
    pub(crate) widening_type_parameters: BTreeSet<String>,
    /// Canonical projection of the existing owner-checked inference bindings.
    pub(crate) instantiated_type_arguments: BTreeMap<String, TypedType>,
}

/// Fills the parts of the first type that nothing has fixed yet from the
/// second one.
pub(crate) type FillOpen<'a> =
    &'a dyn Fn(&SemanticValueType, &SemanticValueType) -> SemanticValueType;

pub(crate) fn instantiated_application(
    signature: &TopLevelPureFunction,
    expected_application: Option<&SemanticValueType>,
    application_argument_count: usize,
    arguments: &[SemanticValueType],
    evidence_type: &impl Fn(&SemanticValueType) -> TypedType,
    prelude_never: &TypedType,
    fill_open: FillOpen<'_>,
) -> InstantiatedApplication {
    let indexed_arguments = arguments.iter().cloned().enumerate().collect::<Vec<_>>();
    instantiated_application_indexed(
        signature,
        expected_application,
        application_argument_count,
        &indexed_arguments,
        evidence_type,
        prelude_never,
        fill_open,
    )
}

pub(crate) fn instantiated_application_indexed(
    signature: &TopLevelPureFunction,
    expected_application: Option<&SemanticValueType>,
    application_argument_count: usize,
    arguments: &[(usize, SemanticValueType)],
    evidence_type: &impl Fn(&SemanticValueType) -> TypedType,
    // The Prelude Never in the calling module's encoding (see
    // `resolution::prelude_never_type`); a defaulted failure takes it.
    prelude_never: &TypedType,
    fill_open: FillOpen<'_>,
) -> InstantiatedApplication {
    // A generic result may become callable only after its source arguments
    // have been inferred. The context describes the result of the *whole*
    // application, not that intermediate callable.
    let expected_application =
        expected_application.filter(|_| application_argument_count <= signature.parameters.len());
    let arguments = &readable_signal_arguments(signature, arguments);
    let mut substitutions = BTreeMap::new();
    if let Some(expected_application) = expected_application {
        let remaining = application_result_type_from(
            &signature.parameters,
            signature.result.clone(),
            application_argument_count.min(signature.parameters.len()),
        );
        infer_type_parameters(
            &remaining,
            &expected_application.type_ref,
            &signature.type_parameters,
            &mut substitutions,
        );
    }
    let (undecided, fixed): (BTreeSet<_>, BTreeSet<_>) = substitutions
        .keys()
        .cloned()
        .partition(|name| typed_type_contains_hole(&substitutions[name]));
    let mut widening = widen_arguments(
        &signature.parameters,
        &signature.type_parameters,
        arguments,
        &fixed,
        &undecided,
    );
    for (name, filled) in fill_open_arguments(signature, arguments, fill_open) {
        if !substitutions.contains_key(&name) && !widening.exact.contains_key(&name) {
            widening.joined.entry(name).or_insert(filled);
        }
    }
    for (index, argument) in arguments {
        if let Some(parameter) = signature.parameters.get(*index) {
            infer_type_parameters(
                parameter,
                &argument.type_ref,
                &signature.type_parameters,
                &mut substitutions,
            );
        }
    }
    substitutions.extend(widening.exact.clone());
    substitutions.extend(
        widening
            .joined
            .iter()
            .map(|(name, joined)| (name.clone(), joined.type_ref.clone())),
    );
    let semantic_parameters = signature
        .parameters
        .iter()
        .cloned()
        .zip(signature.semantic_parameters.iter().cloned())
        .map(|(type_ref, key)| SemanticValueType { type_ref, key })
        .collect::<Vec<_>>();
    let expected_result = expected_application.and_then(|expected| {
        expected_final_result(
            expected,
            signature
                .parameters
                .len()
                .saturating_sub(application_argument_count),
        )
    });
    // Expected source parameters also carry checked binder/owner identities.
    // Inferring from their display types alone can turn a caller's Unit binder
    // into the anonymous Prelude Unit when a callable value is hydrated.
    let mut semantic_arguments = arguments.to_vec();
    let mut expected_remaining = expected_application.cloned();
    for index in application_argument_count..signature.parameters.len() {
        let Some((parameter, result)) = expected_remaining.and_then(|value| value.function_parts())
        else {
            break;
        };
        semantic_arguments.push((index, parameter));
        expected_remaining = Some(result);
    }
    let semantic = instantiate_callable_indexed_with_display_types(
        &semantic_parameters,
        expected_result.as_ref(),
        &semantic_arguments,
        &SemanticValueType {
            type_ref: signature.result.clone(),
            key: signature.semantic_result.clone(),
        },
        Some(&substitutions),
        &widening.joined,
        arguments.len(),
    );
    // The semantic pass can infer through a renamed imported nominal even
    // when the ordinary display types differ (Foreign<A> versus Box<Int>).
    // Project its owner-checked variable bindings before rebuilding display
    // types. Otherwise hydration below would overwrite an inferred child with
    // the still-unresolved source A.
    for (template, inferred) in &semantic.parameter_bindings {
        infer_type_parameters(
            template,
            &inferred.type_ref,
            &signature.type_parameters,
            &mut substitutions,
        );
    }
    // Every value argument is known, so nothing later can fix a parameter
    // that is still open. Spec 2.12 gives it its widening minimum, if any.
    let defaults = if (0..signature.parameters.len())
        .all(|index| arguments.iter().any(|(argument, _)| *argument == index))
    {
        widening_minimum_defaults(signature, &substitutions, prelude_never)
    } else {
        BTreeMap::new()
    };
    substitutions.extend(defaults.clone());
    let semantic_parameters = semantic
        .parameters
        .iter()
        .map(|parameter| substitute_remaining_scheme_parameters(parameter, &substitutions))
        .collect::<Vec<_>>();
    let semantic_result = substitute_remaining_scheme_parameters(&semantic.result, &substitutions);
    let parameter_types = signature
        .parameters
        .iter()
        .map(|parameter| substitute_type_parameters(parameter, &substitutions))
        .collect::<Vec<_>>();
    let result_type = substitute_type_parameters(&signature.result, &substitutions);
    // Parameters/results keep their ordinary display types. Instance matching
    // needs the already inferred identity: looking a primitive's display name
    // up again can capture an unrelated local nominal type with the same name.
    let mut evidence_bindings = BTreeMap::new();
    for (index, argument) in arguments {
        if let Some(parameter) = signature.parameters.get(*index) {
            infer_type_parameters(
                parameter,
                &evidence_type(argument),
                &signature.type_parameters,
                &mut evidence_bindings,
            );
        }
    }
    // What one argument alone gives is too narrow for a widened parameter.
    evidence_bindings.retain(|name, _| {
        !widening.joined.contains_key(name) && !widening.exact.contains_key(name)
    });
    for (template, inferred) in &semantic.parameter_bindings {
        infer_type_parameters(
            template,
            &evidence_type(inferred),
            &signature.type_parameters,
            &mut evidence_bindings,
        );
    }
    let mut evidence_substitutions = substitutions.clone();
    for (name, inferred) in evidence_bindings {
        // The expected result can select the read-only Signal constructor
        // before a MutableSignal argument is checked. Its dictionary must use
        // that selected constructor, while ordinary evidence substitutions
        // still retain canonical identities of primitive and fixed-prefix
        // arguments. Only the verified standard coercion permits this choice.
        let selected_read_only_constructor = signature
            .type_parameters
            .iter()
            .any(|parameter| parameter.name == name && parameter.arity > 0)
            && substitutions.get(&name).is_some_and(|selected| {
                crate::standard::standard_type_coercion(selected, &inferred)
            });
        if !selected_read_only_constructor {
            evidence_substitutions.insert(name, inferred);
        }
    }
    let evidence_constraints = signature
        .constraints
        .iter()
        .map(|constraint| TypedConstraint {
            name: constraint.name.clone(),
            arguments: constraint
                .arguments
                .iter()
                .map(|argument| substitute_type_parameters(argument, &evidence_substitutions))
                .collect(),
        })
        .collect();
    let constraints = signature
        .constraints
        .iter()
        .map(|constraint| TypedConstraint {
            name: constraint.name.clone(),
            arguments: constraint
                .arguments
                .iter()
                .map(|argument| substitute_type_parameters(argument, &substitutions))
                .collect(),
        })
        .collect();
    let mut instantiated_type_arguments = BTreeMap::new();
    for (template, inferred) in &semantic.parameter_bindings {
        infer_type_parameters(
            template,
            &evidence_type(inferred),
            &signature.type_parameters,
            &mut instantiated_type_arguments,
        );
    }
    for (name, default) in defaults {
        instantiated_type_arguments.entry(name).or_insert(default);
    }
    let mut application = InstantiatedApplication {
        instantiated_type_arguments,
        parameters: parameter_types
            .into_iter()
            .zip(semantic_parameters)
            .map(|(type_ref, semantic)| SemanticValueType {
                type_ref,
                key: semantic.key,
            })
            .collect(),
        result: SemanticValueType {
            type_ref: result_type,
            key: semantic_result.key,
        },
        constraints,
        evidence_constraints,
        constraint_identities: signature.constraint_identities.clone(),
        resolved_type_parameters: substitutions.keys().cloned().collect(),
        widening_type_parameters: widening.open,
    };
    while application.parameters.len() < application_argument_count {
        let Some((parameter, result)) = application.result.function_parts() else {
            break;
        };
        application.parameters.push(parameter);
        application.result = result;
    }
    application
}

/// Reads a MutableSignal given for `F<A>` as the Signal it also is when `F`
/// must be a Functor or an Applicative (spec 5.13): only Signal is one. The
/// coercion of the argument itself is checked as for any other parameter.
fn readable_signal_arguments(
    signature: &TopLevelPureFunction,
    arguments: &[(usize, SemanticValueType)],
) -> Vec<(usize, SemanticValueType)> {
    let mapped = |parameter: &TypedType| {
        let TypedType::Named { name, arguments } = parameter else {
            return false;
        };
        !arguments.is_empty()
            && signature
                .constraints
                .iter()
                .zip(&signature.constraint_identities)
                .any(|(constraint, identity)| {
                    matches!(
                        identity.as_deref(),
                        Some("std/prelude::Functor" | "std/prelude::Applicative")
                    ) && matches!(
                        constraint.arguments.as_slice(),
                        [TypedType::Named { name: constrained, .. }] if constrained == name
                    )
                })
    };
    let readable = |argument: &SemanticValueType| {
        let type_ref = crate::standard::readable_signal(&argument.type_ref)?;
        let TypedType::ExternalNamed { canonical, .. } = &type_ref else {
            return None;
        };
        let SemanticTypeKey::ExternalNominal { arguments, .. } = &argument.key else {
            return None;
        };
        let key = SemanticTypeKey::ExternalNominal {
            canonical: canonical.clone(),
            arguments: arguments.clone(),
        };
        Some(SemanticValueType { type_ref, key })
    };
    arguments
        .iter()
        .map(|(index, argument)| {
            let readable = signature
                .parameters
                .get(*index)
                .filter(|parameter| mapped(parameter))
                .and_then(|_| readable(argument));
            (*index, readable.unwrap_or_else(|| argument.clone()))
        })
        .collect()
}

/// The least type a type-parameter position widens from, or `None` when the
/// position does not widen. Only the services (`{}`) and the failure
/// (`Never`) of an Effect or a Stream widen (spec 5.5, 5.6).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum WideningMinimum {
    EmptyRequirement,
    Never,
}

impl WideningMinimum {
    fn type_ref(self, prelude_never: &TypedType) -> TypedType {
        match self {
            Self::EmptyRequirement => TypedType::Record {
                fields: Vec::new(),
                closed: true,
            },
            Self::Never => prelude_never.clone(),
        }
    }
}

/// Picks a default for each type parameter left open by the arguments and
/// the expected type. A parameter gets one only when every occurrence in the
/// signature is a position with the same widening minimum; any other open
/// parameter stays open, and the call is ambiguous.
fn widening_minimum_defaults(
    signature: &TopLevelPureFunction,
    substitutions: &BTreeMap<String, TypedType>,
    prelude_never: &TypedType,
) -> BTreeMap<String, TypedType> {
    let mut positions = BTreeMap::<String, Vec<Option<WideningMinimum>>>::new();
    for type_ref in signature
        .parameters
        .iter()
        .chain(std::iter::once(&signature.result))
    {
        collect_parameter_positions(type_ref, None, false, &mut positions);
    }
    // An instance is selected by its exact arguments, so a constraint
    // argument never widens.
    for argument in signature
        .constraints
        .iter()
        .flat_map(|constraint| &constraint.arguments)
    {
        collect_parameter_positions(argument, None, true, &mut positions);
    }
    signature
        .type_parameters
        .iter()
        .filter(|parameter| parameter.arity == 0 && !substitutions.contains_key(&parameter.name))
        .filter_map(|parameter| {
            let occurrences = positions.get(&parameter.name)?;
            let first = (*occurrences.first()?)?;
            occurrences
                .iter()
                .all(|occurrence| *occurrence == Some(first))
                .then(|| (parameter.name.clone(), first.type_ref(prelude_never)))
        })
        .collect()
}

/// The type parameters that the result has only as a requirement or a failure
/// that widens, and that no constraint needs, with their minimums.
pub(crate) fn result_widening_minimums(
    signature: &TopLevelPureFunction,
    prelude_never: &TypedType,
) -> BTreeMap<String, TypedType> {
    let result = TopLevelPureFunction {
        parameters: Vec::new(),
        ..signature.clone()
    };
    widening_minimum_defaults(&result, &BTreeMap::new(), prelude_never)
}

/// Records where each type parameter occurs. Only a top-level Effect or
/// Stream, or one reached through tuple elements and function results, gives
/// its `R` and `E` a widening minimum; under any other constructor, a record
/// field or a function parameter (`barrier`), a value of the defaulted type
/// could not widen later, so every occurrence there has no minimum.
fn collect_parameter_positions(
    type_ref: &TypedType,
    position: Option<WideningMinimum>,
    barrier: bool,
    positions: &mut BTreeMap<String, Vec<Option<WideningMinimum>>>,
) {
    let mut child = |type_ref: &TypedType, position: Option<WideningMinimum>, barrier: bool| {
        collect_parameter_positions(type_ref, position, barrier, positions)
    };
    match type_ref {
        TypedType::Named { name, arguments } if arguments.is_empty() => {
            positions.entry(name.clone()).or_default().push(position);
        }
        TypedType::Named { arguments, .. } | TypedType::ExternalNamed { arguments, .. } => {
            let widens = !barrier && is_effect_or_stream(type_ref);
            for (index, argument) in arguments.iter().enumerate() {
                let position = match index {
                    0 if widens => Some(WideningMinimum::EmptyRequirement),
                    1 if widens => Some(WideningMinimum::Never),
                    _ => None,
                };
                child(argument, position, true);
            }
        }
        // `R & { service: S }` needs at least what `R` needs, so `R` keeps
        // the requirement position of the merge.
        TypedType::RequirementMerge { operands } => {
            for operand in operands {
                child(
                    operand,
                    position.filter(|position| *position == WideningMinimum::EmptyRequirement),
                    barrier,
                );
            }
        }
        TypedType::TypeFunction { body, .. } => child(body, None, true),
        TypedType::Record { fields, .. } => {
            for field in fields {
                child(&field.type_ref, None, true);
            }
        }
        TypedType::Tuple { elements } => {
            for element in elements {
                child(element, None, barrier);
            }
        }
        TypedType::Function { parameter, result } => {
            child(parameter, None, true);
            child(result, None, barrier);
        }
        TypedType::TypeFunctionParameter { .. } | TypedType::Hole => {}
    }
}

pub(crate) fn is_effect_or_stream(type_ref: &TypedType) -> bool {
    match type_ref {
        TypedType::Named { name, arguments } => name == "Effect" && arguments.len() == 3,
        TypedType::ExternalNamed {
            canonical,
            arguments,
            ..
        } => {
            matches!(
                canonical.as_str(),
                "std/prelude::Effect" | "std/stream::Stream"
            ) && arguments.len() == 3
        }
        _ => false,
    }
}

pub(crate) fn evidence_type(value: &SemanticValueType) -> TypedType {
    match (&value.type_ref, &value.key) {
        (TypedType::Named { name, .. }, _)
            if intrinsic_primitive_identity(value)
                .is_some_and(|canonical| canonical != "std/prelude::Never") =>
        {
            TypedType::ExternalNamed {
                name: name.clone(),
                canonical: format!("std/prelude::{name}"),
                arguments: Vec::new(),
            }
        }
        (
            TypedType::Named {
                name,
                arguments: actual_arguments,
            },
            SemanticTypeKey::NamedGeneric {
                name: inferred,
                arguments,
            },
        ) if matches!(name.as_str(), "Array" | "List")
            && inferred == name
            && actual_arguments.len() == 1
            && arguments.len() == 1 =>
        {
            // This identity comes from the inferred collection, not a lexical
            // relookup of an instance head or a same-named type parameter.
            let canonical = if name == "Array" {
                "std/prelude::Array"
            } else {
                "std/prelude::List"
            };
            TypedType::ExternalNamed {
                name: name.clone(),
                canonical: canonical.into(),
                arguments: evidence_arguments(actual_arguments, arguments),
            }
        }
        (
            TypedType::Named {
                name,
                arguments: actual_arguments,
            },
            SemanticTypeKey::Adt { arguments, .. }
            | SemanticTypeKey::Struct { arguments, .. }
            | SemanticTypeKey::NamedGeneric { arguments, .. },
        ) => TypedType::Named {
            name: name.clone(),
            arguments: evidence_arguments(actual_arguments, arguments),
        },
        (
            TypedType::ExternalNamed {
                name,
                canonical,
                arguments: actual_arguments,
            },
            SemanticTypeKey::Adt { arguments, .. }
            | SemanticTypeKey::Struct { arguments, .. }
            | SemanticTypeKey::ExternalNominal { arguments, .. },
        ) => TypedType::ExternalNamed {
            name: name.clone(),
            canonical: canonical.clone(),
            arguments: evidence_arguments(actual_arguments, arguments),
        },
        (TypedType::Tuple { elements }, SemanticTypeKey::Tuple(keys))
            if elements.len() == keys.len() =>
        {
            TypedType::Tuple {
                elements: elements
                    .iter()
                    .zip(keys)
                    .map(|(type_ref, key)| {
                        evidence_type(&SemanticValueType {
                            type_ref: type_ref.clone(),
                            key: key.clone(),
                        })
                    })
                    .collect(),
            }
        }
        (TypedType::Record { closed, fields }, SemanticTypeKey::Record(values)) => {
            TypedType::Record {
                closed: *closed,
                fields: fields
                    .iter()
                    .map(|field| TypedRecordField {
                        name: field.name.clone(),
                        optional: field.optional,
                        type_ref: values
                            .get(&field.name)
                            .filter(|value| value.type_ref == field.type_ref)
                            .map(evidence_type)
                            .unwrap_or_else(|| field.type_ref.clone()),
                    })
                    .collect(),
            }
        }
        _ => value.type_ref.clone(),
    }
}

fn evidence_arguments(actual: &[TypedType], inferred: &[SemanticValueType]) -> Vec<TypedType> {
    if actual.len() != inferred.len() {
        return actual.to_vec();
    }
    actual
        .iter()
        .zip(inferred)
        .map(|(actual, inferred)| {
            if actual == &inferred.type_ref {
                evidence_type(inferred)
            } else {
                actual.clone()
            }
        })
        .collect()
}

fn expected_final_result(
    expected_application: &SemanticValueType,
    remaining_parameters: usize,
) -> Option<SemanticValueType> {
    let mut value = expected_application.clone();
    for _ in 0..remaining_parameters {
        value = value.function_parts()?.1;
    }
    Some(value)
}

pub(crate) fn instantiated_application_result_type(
    application: &InstantiatedApplication,
    argument_count: usize,
) -> TypedType {
    application_result_type_from(
        &application
            .parameters
            .iter()
            .map(|parameter| parameter.type_ref.clone())
            .collect::<Vec<_>>(),
        application.result.type_ref.clone(),
        argument_count,
    )
}

/// The type of each type parameter whose first value leaves a part open that
/// another value fixes: `Either<Int, String>` for `A` in `same (Left 1) (Right
/// "a")` with `same<A> x: A -> y: A -> A`.
fn fill_open_arguments(
    signature: &TopLevelPureFunction,
    arguments: &[(usize, SemanticValueType)],
    fill_open: FillOpen<'_>,
) -> BTreeMap<String, SemanticValueType> {
    let mut values = BTreeMap::new();
    for (index, argument) in arguments {
        if let Some(parameter) = signature.parameters.get(*index) {
            collect_parameter_values(parameter, argument, &signature.type_parameters, &mut values);
        }
    }
    values
        .into_iter()
        .filter_map(|(name, values)| {
            let (first, others) = values.split_first()?;
            let filled = others
                .iter()
                .fold(first.clone(), |filled, other| fill_open(&filled, other));
            (filled != *first && !typed_type_contains_hole(&filled.type_ref))
                .then_some((name, filled))
        })
        .collect()
}

/// Collects the parts of `actual` that stand where `template` has a type
/// parameter, in the order in which they are written.
fn collect_parameter_values(
    template: &TypedType,
    actual: &SemanticValueType,
    type_parameters: &[TypeParameter],
    values: &mut BTreeMap<String, Vec<SemanticValueType>>,
) {
    match template {
        TypedType::Named { name, arguments }
            if arguments.is_empty()
                && type_parameters
                    .iter()
                    .any(|parameter| parameter.arity == 0 && parameter.name == *name) =>
        {
            values.entry(name.clone()).or_default().push(actual.clone());
        }
        TypedType::Named { arguments, .. } | TypedType::ExternalNamed { arguments, .. } => {
            let actual_arguments = match &actual.type_ref {
                TypedType::Named { arguments, .. } | TypedType::ExternalNamed { arguments, .. } => {
                    arguments.len()
                }
                _ => return,
            };
            if actual_arguments != arguments.len() {
                return;
            }
            for (index, argument) in arguments.iter().enumerate() {
                collect_parameter_values(
                    argument,
                    &applied_argument(actual, index),
                    type_parameters,
                    values,
                );
            }
        }
        TypedType::Tuple { elements } => {
            let actual = tuple_elements(actual);
            if actual.len() == elements.len() {
                for (element, actual) in elements.iter().zip(&actual) {
                    collect_parameter_values(element, actual, type_parameters, values);
                }
            }
        }
        _ => {}
    }
}

pub(crate) fn infer_type_parameters(
    parameter: &TypedType,
    argument: &TypedType,
    type_parameters: &[TypeParameter],
    substitutions: &mut BTreeMap<String, TypedType>,
) {
    if let TypedType::Named { name, arguments } = parameter {
        if arguments.is_empty()
            && type_parameters
                .iter()
                .any(|parameter| parameter.arity == 0 && parameter.name == *name)
        {
            if !typed_type_contains_hole(argument) {
                match substitutions.entry(name.clone()) {
                    std::collections::btree_map::Entry::Vacant(entry) => {
                        entry.insert(argument.clone());
                    }
                    std::collections::btree_map::Entry::Occupied(mut entry)
                        if contains_type_parameter(entry.get(), type_parameters)
                            && !contains_type_parameter(argument, type_parameters) =>
                    {
                        entry.insert(argument.clone());
                    }
                    std::collections::btree_map::Entry::Occupied(_) => {}
                }
            }
            return;
        }

        if let Some(constructor_parameter) = type_parameters
            .iter()
            .find(|type_parameter| type_parameter.arity > 0 && type_parameter.name == *name)
        {
            // A higher-kinded parameter may occur unapplied inside another
            // nominal type (Wrapper<M, A>), not only as M<A>. Its argument is
            // already kind-checked at the nominal boundary; preserve the whole
            // constructor, including any fixed arguments of a partial head.
            if arguments.is_empty()
                && matches!(
                    argument,
                    TypedType::Named { .. }
                        | TypedType::ExternalNamed { .. }
                        | TypedType::TypeFunction { .. }
                )
            {
                substitutions
                    .entry(name.clone())
                    .and_modify(|existing| {
                        if typed_type_contains_hole(existing) {
                            *existing = argument.clone();
                        }
                    })
                    .or_insert_with(|| argument.clone());
            }
            if arguments.len() == constructor_parameter.arity as usize {
                if let Some((constructor, applied_arguments)) =
                    split_constructor_application(argument, arguments.len())
                {
                    substitutions
                        .entry(name.clone())
                        .and_modify(|existing| {
                            if typed_type_contains_hole(existing) {
                                *existing = constructor.clone();
                            }
                        })
                        .or_insert(constructor);
                    for (parameter, argument) in arguments.iter().zip(applied_arguments) {
                        infer_type_parameters(parameter, argument, type_parameters, substitutions);
                    }
                }
            }
            return;
        }
    }

    if let Some((parameter_arguments, argument_arguments)) =
        crate::standard::standard_type_coercion_arguments(parameter, argument)
    {
        for (parameter, argument) in parameter_arguments.iter().zip(argument_arguments) {
            infer_type_parameters(parameter, argument, type_parameters, substitutions);
        }
        return;
    }

    match (parameter, argument) {
        (
            TypedType::Named {
                name: parameter_name,
                arguments: parameter_arguments,
            },
            TypedType::Named {
                name: argument_name,
                arguments: argument_arguments,
            },
        ) if parameter_name == argument_name
            && parameter_arguments.len() == argument_arguments.len() =>
        {
            for (parameter, argument) in parameter_arguments.iter().zip(argument_arguments) {
                infer_type_parameters(parameter, argument, type_parameters, substitutions);
            }
        }
        (
            TypedType::ExternalNamed {
                canonical: parameter_canonical,
                arguments: parameter_arguments,
                ..
            },
            TypedType::ExternalNamed {
                canonical: argument_canonical,
                arguments: argument_arguments,
                ..
            },
        ) if parameter_canonical == argument_canonical
            && parameter_arguments.len() == argument_arguments.len() =>
        {
            for (parameter, argument) in parameter_arguments.iter().zip(argument_arguments) {
                infer_type_parameters(parameter, argument, type_parameters, substitutions);
            }
        }
        (
            TypedType::ExternalNamed {
                name: external_name,
                canonical,
                arguments: parameter_arguments,
            },
            TypedType::Named {
                name: named_name,
                arguments: argument_arguments,
            },
        )
        | (
            TypedType::Named {
                name: named_name,
                arguments: parameter_arguments,
            },
            TypedType::ExternalNamed {
                name: external_name,
                canonical,
                arguments: argument_arguments,
            },
        ) if (external_name == named_name
            || *canonical == format!("std/prelude::{named_name}"))
            && parameter_arguments.len() == argument_arguments.len() =>
        {
            // In-scope aliases and canonical prelude spellings can differ.
            // Infer arguments here; semantic compatibility still verifies the owner.
            for (parameter, argument) in parameter_arguments.iter().zip(argument_arguments) {
                infer_type_parameters(parameter, argument, type_parameters, substitutions);
            }
        }
        (
            TypedType::Record {
                fields: parameter_fields,
                ..
            },
            TypedType::Record {
                fields: argument_fields,
                ..
            },
        ) => {
            // Record application uses structural width compatibility. Infer
            // through every supplied matching field, including a concrete
            // field supplied for an optional parameter field, instead of
            // requiring identical record shapes.
            for parameter in parameter_fields {
                if let Some(argument) = argument_fields
                    .iter()
                    .find(|argument| argument.name == parameter.name)
                {
                    infer_type_parameters(
                        &parameter.type_ref,
                        &argument.type_ref,
                        type_parameters,
                        substitutions,
                    );
                }
            }
        }
        (
            TypedType::Tuple {
                elements: parameter_elements,
            },
            TypedType::Tuple {
                elements: argument_elements,
            },
        ) if parameter_elements.len() == argument_elements.len() => {
            for (parameter, argument) in parameter_elements.iter().zip(argument_elements) {
                infer_type_parameters(parameter, argument, type_parameters, substitutions);
            }
        }
        (
            TypedType::Function {
                parameter: parameter_parameter,
                result: parameter_result,
            },
            TypedType::Function {
                parameter: argument_parameter,
                result: argument_result,
            },
        ) => {
            infer_type_parameters(
                parameter_parameter,
                argument_parameter,
                type_parameters,
                substitutions,
            );
            infer_type_parameters(
                parameter_result,
                argument_result,
                type_parameters,
                substitutions,
            );
        }
        _ => {}
    }
}

/// Splits `argument` into the constructor that a higher-kinded parameter
/// applied to `application_arity` arguments stands for, and those arguments:
/// `Effect<{}, String, Int>` against `F<A>` gives `Effect<{}, String>` and
/// `[Int]`.
///
/// A hole in the fixed part is a type not known yet, as the failure in an
/// expected `Effect<{}, _, Int>`. A hole in a partial constructor is a slot
/// that applying it fills, so such a constructor is kept as a type function
/// instead: applied to `Unit` it gives `Effect<{}, _, Unit>`, not
/// `Effect<{}, Unit>`.
pub(crate) fn split_constructor_application(
    argument: &TypedType,
    application_arity: usize,
) -> Option<(TypedType, &[TypedType])> {
    let (name, canonical, arguments) = match argument {
        TypedType::Named { name, arguments } => (name, None, arguments),
        TypedType::ExternalNamed {
            name,
            canonical,
            arguments,
        } => (name, Some(canonical), arguments),
        _ => return None,
    };
    let prefix_len = arguments.len().checked_sub(application_arity)?;
    let (prefix, applied) = arguments.split_at(prefix_len);
    let constructor = |arguments: Vec<TypedType>| match canonical {
        Some(canonical) => TypedType::ExternalNamed {
            name: name.clone(),
            canonical: canonical.clone(),
            arguments,
        },
        None => TypedType::Named {
            name: name.clone(),
            arguments,
        },
    };
    if application_arity > 0
        && prefix
            .iter()
            .any(|argument| matches!(argument, TypedType::Hole))
    {
        let parameters = (0..application_arity as u32)
            .map(|index| TypedType::TypeFunctionParameter { depth: 0, index });
        return Some((
            TypedType::TypeFunction {
                parameter_kinds: vec![0; application_arity],
                body: Box::new(constructor(
                    prefix.iter().cloned().chain(parameters).collect(),
                )),
            },
            applied,
        ));
    }
    Some((constructor(prefix.to_vec()), applied))
}

fn contains_type_parameter(type_ref: &TypedType, parameters: &[TypeParameter]) -> bool {
    match type_ref {
        TypedType::TypeFunction { body, .. } => contains_type_parameter(body, parameters),
        TypedType::TypeFunctionParameter { .. } => false,
        TypedType::Named { name, arguments } => {
            parameters.iter().any(|parameter| parameter.name == *name)
                || arguments
                    .iter()
                    .any(|argument| contains_type_parameter(argument, parameters))
        }
        TypedType::ExternalNamed { arguments, .. } => arguments
            .iter()
            .any(|argument| contains_type_parameter(argument, parameters)),
        TypedType::Record { fields, .. } => fields
            .iter()
            .any(|field| contains_type_parameter(&field.type_ref, parameters)),
        TypedType::Tuple { elements } => elements
            .iter()
            .any(|element| contains_type_parameter(element, parameters)),
        TypedType::Function { parameter, result } => {
            contains_type_parameter(parameter, parameters)
                || contains_type_parameter(result, parameters)
        }
        TypedType::RequirementMerge { operands } => operands
            .iter()
            .any(|operand| contains_type_parameter(operand, parameters)),
        TypedType::Hole => true,
    }
}

pub(crate) fn substitute_type_parameters(
    type_ref: &TypedType,
    substitutions: &BTreeMap<String, TypedType>,
) -> TypedType {
    match type_ref {
        TypedType::TypeFunction {
            parameter_kinds,
            body,
        } => TypedType::TypeFunction {
            parameter_kinds: parameter_kinds.clone(),
            body: Box::new(substitute_type_parameters(body, substitutions)),
        },
        TypedType::TypeFunctionParameter { .. } => type_ref.clone(),
        TypedType::Named { name, arguments } if arguments.is_empty() => substitutions
            .get(name)
            .cloned()
            .unwrap_or_else(|| type_ref.clone()),
        TypedType::Named { name, arguments } => {
            let arguments = arguments
                .iter()
                .map(|argument| substitute_type_parameters(argument, substitutions))
                .collect::<Vec<_>>();
            match substitutions.get(name) {
                Some(constructor @ TypedType::TypeFunction { .. }) => {
                    crate::typed::type_functions::apply(constructor, arguments)
                        .unwrap_or(TypedType::Hole)
                }
                Some(TypedType::Named {
                    name: constructor,
                    arguments: existing,
                }) => {
                    let applied =
                        crate::typed::semantic_types::fill_constructor_holes(existing, arguments);
                    TypedType::Named {
                        name: constructor.clone(),
                        arguments: applied,
                    }
                }
                Some(TypedType::ExternalNamed {
                    name: constructor,
                    canonical,
                    arguments: existing,
                }) => {
                    let applied =
                        crate::typed::semantic_types::fill_constructor_holes(existing, arguments);
                    TypedType::ExternalNamed {
                        name: constructor.clone(),
                        canonical: canonical.clone(),
                        arguments: applied,
                    }
                }
                _ => TypedType::Named {
                    name: name.clone(),
                    arguments,
                },
            }
        }
        TypedType::ExternalNamed {
            name,
            canonical,
            arguments,
        } => TypedType::ExternalNamed {
            name: name.clone(),
            canonical: canonical.clone(),
            arguments: arguments
                .iter()
                .map(|argument| substitute_type_parameters(argument, substitutions))
                .collect(),
        },
        TypedType::Hole => TypedType::Hole,
        TypedType::Record { closed, fields } => TypedType::Record {
            closed: *closed,
            fields: fields
                .iter()
                .map(|field| TypedRecordField {
                    name: field.name.clone(),
                    optional: field.optional,
                    type_ref: substitute_type_parameters(&field.type_ref, substitutions),
                })
                .collect(),
        },
        TypedType::Tuple { elements } => TypedType::Tuple {
            elements: elements
                .iter()
                .map(|element| substitute_type_parameters(element, substitutions))
                .collect(),
        },
        TypedType::Function { parameter, result } => TypedType::Function {
            parameter: Box::new(substitute_type_parameters(parameter, substitutions)),
            result: Box::new(substitute_type_parameters(result, substitutions)),
        },
        TypedType::RequirementMerge { operands } => {
            crate::typed::type_ref::normalize_requirement_merge(
                operands
                    .iter()
                    .map(|operand| substitute_type_parameters(operand, substitutions))
                    .collect(),
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::typed::semantic_types::instantiate_callable_indexed;

    fn named_never() -> TypedType {
        named("Never", Vec::new())
    }

    fn named(name: &str, arguments: Vec<TypedType>) -> TypedType {
        TypedType::Named {
            name: name.to_owned(),
            arguments,
        }
    }

    fn external(name: &str, canonical: &str, arguments: Vec<TypedType>) -> TypedType {
        TypedType::ExternalNamed {
            name: name.to_owned(),
            canonical: canonical.to_owned(),
            arguments,
        }
    }

    #[test]
    fn projects_only_owner_checked_generic_bindings_into_display_and_evidence() {
        use crate::SymbolId;
        let int = named("Int", vec![]);
        let parameter = named("A", vec![]);
        let child = SemanticValueType {
            type_ref: parameter.clone(),
            key: SemanticTypeKey::TypeParameter(SymbolId(7)),
        };
        let signature = TopLevelPureFunction {
            symbol: "keep".into(),
            trait_identity: None,
            trait_method: None,
            type_parameters: vec![TypeParameter::value("A"), TypeParameter::value("B")],
            parameters: vec![named("Foreign", vec![parameter.clone()])],
            semantic_parameters: vec![SemanticTypeKey::Adt {
                owner: SymbolId(1),
                arguments: vec![child],
            }],
            result: named("B", vec![]),
            semantic_result: SemanticTypeKey::TypeParameter(SymbolId(8)),
            constraints: vec![TypedConstraint {
                name: "Show".into(),
                arguments: vec![parameter.clone()],
            }],
            constraint_identities: vec![Some("std/prelude::Show".into())],
        };
        let empty = instantiated_application(
            &signature,
            None,
            0,
            &[],
            &evidence_type,
            &named_never(),
            &|value, _| value.clone(),
        );
        assert!(empty.resolved_type_parameters.is_empty());
        let unchanged = SemanticValueType {
            type_ref: signature.result.clone(),
            key: signature.semantic_result.clone(),
        };
        let semantic = instantiate_callable_indexed(&[], Some(&unchanged), &[], &unchanged);
        assert!(semantic.parameter_bindings.is_empty());
        let uninstantiated = SemanticValueType {
            type_ref: signature.result.clone(),
            key: SemanticTypeKey::SchemeParameter("B".into()),
        };
        let semantic = instantiate_callable_indexed(&[], Some(&uninstantiated), &[], &unchanged);
        assert!(semantic.parameter_bindings.is_empty());
        let empty = instantiated_application(
            &signature,
            Some(&unchanged),
            0,
            &[],
            &evidence_type,
            &named_never(),
            &|value, _| value.clone(),
        );
        assert!(empty.resolved_type_parameters.is_empty());
        for owner in [SymbolId(1), SymbolId(2)] {
            let actual = SemanticValueType {
                type_ref: external("Box", "fixture/model::Box", vec![int.clone()]),
                key: SemanticTypeKey::Adt {
                    owner,
                    arguments: vec![SemanticValueType {
                        type_ref: int.clone(),
                        key: SemanticTypeKey::Other,
                    }],
                },
            };
            let application = instantiated_application(
                &signature,
                None,
                1,
                &[actual.clone()],
                &evidence_type,
                &named_never(),
                &|value, _| value.clone(),
            );
            if owner == SymbolId(1) {
                assert_eq!(
                    application.parameters[0].type_ref,
                    named("Foreign", vec![int.clone()])
                );
                assert_eq!(application.constraints[0].arguments, vec![int.clone()]);
                assert_eq!(
                    application.evidence_constraints[0].arguments,
                    vec![external("Int", "std/prelude::Int", vec![])]
                );
                assert_eq!(
                    application.resolved_type_parameters,
                    BTreeSet::from(["A".into()])
                );
                assert_eq!(application.result.type_ref, named("B", vec![]));
                assert!(
                    crate::typed::semantic_types::semantic_values_are_compatible(
                        &application.parameters[0],
                        &actual
                    )
                );
            } else {
                assert!(application.resolved_type_parameters.is_empty());
                assert_eq!(
                    application.parameters[0].type_ref,
                    named("Foreign", vec![parameter.clone()])
                );
                assert!(
                    !crate::typed::semantic_types::semantic_values_are_compatible(
                        &application.parameters[0],
                        &actual
                    )
                );
            }
        }
    }

    #[test]
    fn normalizes_requirement_merge_after_generic_substitution() {
        let merged = TypedType::RequirementMerge {
            operands: vec![
                named("R", Vec::new()),
                TypedType::Record {
                    closed: true,
                    fields: vec![TypedRecordField {
                        name: "clock".to_owned(),
                        optional: false,
                        type_ref: named("Clock", Vec::new()),
                    }],
                },
            ],
        };
        let substitutions = BTreeMap::from([(
            "R".to_owned(),
            TypedType::Record {
                closed: true,
                fields: vec![TypedRecordField {
                    name: "console".to_owned(),
                    optional: false,
                    type_ref: named("Console", Vec::new()),
                }],
            },
        )]);

        assert_eq!(
            substitute_type_parameters(&merged, &substitutions),
            TypedType::Record {
                closed: true,
                fields: vec![
                    TypedRecordField {
                        name: "clock".to_owned(),
                        optional: false,
                        type_ref: named("Clock", Vec::new()),
                    },
                    TypedRecordField {
                        name: "console".to_owned(),
                        optional: false,
                        type_ref: named("Console", Vec::new()),
                    },
                ],
            }
        );
    }

    #[test]
    fn requirement_merge_normalization_is_commutative_associative_and_has_empty_identity() {
        let field = |name: &str, type_name: &str| TypedRecordField {
            name: name.to_owned(),
            optional: false,
            type_ref: named(type_name, Vec::new()),
        };
        let record = |fields| TypedType::Record {
            closed: true,
            fields,
        };
        let left = crate::typed::type_ref::normalize_requirement_merge(vec![
            record(vec![field("beta", "String")]),
            record(vec![field("alpha", "Int")]),
            record(Vec::new()),
        ]);
        let right = crate::typed::type_ref::normalize_requirement_merge(vec![
            record(Vec::new()),
            TypedType::RequirementMerge {
                operands: vec![
                    record(vec![field("alpha", "Int")]),
                    record(vec![field("beta", "String")]),
                ],
            },
        ]);

        assert_eq!(left, right);
        assert_eq!(
            left,
            record(vec![field("alpha", "Int"), field("beta", "String")])
        );
    }

    #[test]
    fn requirement_merge_keeps_a_named_clock_apart_from_its_provider() {
        let record = |type_ref| TypedType::Record {
            closed: true,
            fields: vec![TypedRecordField {
                name: "clock".to_owned(),
                optional: false,
                type_ref,
            }],
        };
        let parameter = record(named("Clock", Vec::new()));
        let provider = record(external("Clock", "std/clock::Clock", Vec::new()));
        let alias = record(external("RealClock", "std/clock::Clock", Vec::new()));
        assert_eq!(
            crate::typed::type_ref::normalize_requirement_merge(vec![parameter, provider.clone()]),
            TypedType::Record {
                closed: true,
                fields: vec![
                    TypedRecordField {
                        name: "clock".to_owned(),
                        optional: false,
                        type_ref: named("Clock", Vec::new()),
                    },
                    TypedRecordField {
                        name: "clock".to_owned(),
                        optional: false,
                        type_ref: external("Clock", "std/clock::Clock", Vec::new()),
                    },
                ],
            }
        );
        assert_eq!(
            crate::typed::type_ref::normalize_requirement_merge(vec![provider.clone(), alias]),
            provider
        );
    }

    #[test]
    fn infers_through_standard_read_only_signal_coercion() {
        let mut substitutions = BTreeMap::new();
        let parameters = vec![TypeParameter {
            name: "A".to_owned(),
            arity: 0,
        }];

        infer_type_parameters(
            &external("Signal", "std/signal::Signal", vec![named("A", Vec::new())]),
            &external(
                "MutableSignal",
                "std/signal::MutableSignal",
                vec![named("Int", Vec::new())],
            ),
            &parameters,
            &mut substitutions,
        );

        assert_eq!(substitutions.get("A"), Some(&named("Int", Vec::new())));
    }

    #[test]
    fn infers_a_partially_applied_constructor_from_its_fixed_prefix() {
        let mut substitutions = BTreeMap::new();
        let parameters = vec![
            TypeParameter {
                name: "M".to_owned(),
                arity: 1,
            },
            TypeParameter {
                name: "A".to_owned(),
                arity: 0,
            },
        ];

        infer_type_parameters(
            &named("M", vec![named("A", Vec::new())]),
            &named(
                "Either",
                vec![named("String", Vec::new()), named("Int", Vec::new())],
            ),
            &parameters,
            &mut substitutions,
        );

        assert_eq!(
            substitutions.get("M"),
            Some(&named("Either", vec![named("String", Vec::new())]))
        );
        assert_eq!(substitutions.get("A"), Some(&named("Int", Vec::new())));
    }

    #[test]
    fn reapplies_an_inferred_constructor_after_its_fixed_prefix() {
        let substitutions = BTreeMap::from([(
            "M".to_owned(),
            named("Either", vec![named("String", Vec::new())]),
        )]);

        assert_eq!(
            substitute_type_parameters(&named("M", vec![named("A", Vec::new())]), &substitutions,),
            named(
                "Either",
                vec![named("String", Vec::new()), named("A", Vec::new())],
            )
        );
    }

    #[test]
    fn infers_a_constructor_from_the_expected_partial_function_type() {
        let signature = TopLevelPureFunction {
            symbol: "map".to_owned(),
            trait_identity: Some("fixture::Functor".to_owned()),
            trait_method: Some("map".to_owned()),
            type_parameters: vec![
                TypeParameter {
                    name: "F".to_owned(),
                    arity: 1,
                },
                TypeParameter {
                    name: "A".to_owned(),
                    arity: 0,
                },
                TypeParameter {
                    name: "B".to_owned(),
                    arity: 0,
                },
            ],
            constraints: vec![TypedConstraint {
                name: "Functor".to_owned(),
                arguments: vec![named("F", Vec::new())],
            }],
            constraint_identities: vec![Some("fixture::Functor".to_owned())],
            parameters: vec![
                TypedType::Function {
                    parameter: Box::new(named("A", Vec::new())),
                    result: Box::new(named("B", Vec::new())),
                },
                named("F", vec![named("A", Vec::new())]),
            ],
            semantic_parameters: vec![
                crate::typed::semantic_types::SemanticTypeKey::Other,
                crate::typed::semantic_types::SemanticTypeKey::Other,
            ],
            result: named("F", vec![named("B", Vec::new())]),
            semantic_result: crate::typed::semantic_types::SemanticTypeKey::Other,
        };
        let int = named("Int", Vec::new());
        let maybe_int = named("Maybe", vec![int.clone()]);
        let expected = SemanticValueType {
            type_ref: TypedType::Function {
                parameter: Box::new(maybe_int.clone()),
                result: Box::new(maybe_int.clone()),
            },
            key: crate::typed::semantic_types::SemanticTypeKey::Other,
        };
        let increment = SemanticValueType {
            type_ref: TypedType::Function {
                parameter: Box::new(int.clone()),
                result: Box::new(int),
            },
            key: crate::typed::semantic_types::SemanticTypeKey::Other,
        };

        let application = instantiated_application(
            &signature,
            Some(&expected),
            1,
            &[increment],
            &evidence_type,
            &named_never(),
            &|value, _| value.clone(),
        );

        assert_eq!(application.parameters[1].type_ref, maybe_int.clone());
        assert_eq!(application.result.type_ref, maybe_int);
        assert_eq!(
            application.constraints[0].arguments,
            vec![named("Maybe", Vec::new())]
        );
    }
}
