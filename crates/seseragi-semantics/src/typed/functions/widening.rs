//! Widening across the value arguments of one generic call.
//!
//! Every value argument constrains the type parameters of the callee (spec
//! 2.12). Where a parameter stands for the services or the failure of an
//! Effect or a Stream, the arguments need not agree: an Effect that needs
//! fewer services, or that never fails, widens to what another argument needs
//! (spec 5.5, 5.6). The parameter then takes the least type that every
//! argument widens to, whichever argument comes first.

use super::generic::{infer_type_parameters, is_effect_or_stream};
use crate::typed::semantic_types::{
    applied_argument, semantic_values_have_same_identity, SemanticTypeKey, SemanticValueType,
};
use crate::typed::type_functions::normalize_semantic_requirement_merge;
use crate::typed::type_ref::{is_prelude_never, typed_type_contains_hole};
use crate::{TypedRecordField, TypedType};
use seseragi_syntax::TypeParameter;
use std::collections::{BTreeMap, BTreeSet};

/// What the arguments together say about the parameters that widen.
#[derive(Clone, Debug, Default)]
pub(super) struct Widening {
    /// The joined type, where it is not simply what the first argument gives.
    pub(super) joined: BTreeMap<String, SemanticValueType>,
    /// The type from a position that does not widen, such as the `E` of
    /// `Array<Effect<R, E, A>>`, where an earlier argument gives only the
    /// widening minimum.
    pub(super) exact: BTreeMap<String, TypedType>,
    /// Parameters that one more argument can still widen.
    pub(super) open: BTreeSet<String>,
}

/// The part of an Effect or a Stream that a type parameter stands for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Part {
    Services,
    Failure,
    /// `F` of `F<A>`: everything but the success type.
    Constructor,
    /// The whole type.
    Whole,
}

pub(super) fn widen_arguments(
    parameters: &[TypedType],
    type_parameters: &[TypeParameter],
    arguments: &[(usize, SemanticValueType)],
    // Type parameters that the expected type already fixes.
    fixed: &BTreeSet<String>,
    // Type parameters that the expected type leaves partly open.
    undecided: &BTreeSet<String>,
) -> Widening {
    let mut uses = Uses {
        type_parameters,
        widening: BTreeMap::new(),
        exact: BTreeMap::new(),
        mentioned: BTreeSet::new(),
    };
    for (index, argument) in arguments {
        if let Some(parameter) = parameters.get(*index) {
            uses.collect(parameter, argument);
        }
    }
    let mut widening = Widening::default();
    for (name, uses_of_parameter) in &uses.widening {
        let (part, first) = &uses_of_parameter[0];
        if fixed.contains(name) || uses_of_parameter.iter().any(|(other, _)| other != part) {
            continue;
        }
        if uses.mentioned.contains(name) {
            if let Some(exact) = uses.exact.get(name) {
                let is_minimum = |type_ref: &TypedType| match part {
                    Part::Services => is_empty_row(type_ref),
                    Part::Failure => is_prelude_never(type_ref),
                    Part::Constructor | Part::Whole => false,
                };
                if is_minimum(&first.type_ref) && !is_minimum(exact) {
                    widening.exact.insert(name.clone(), exact.clone());
                }
            }
            continue;
        }
        widening.open.insert(name.clone());
        let values = uses_of_parameter
            .iter()
            .map(|(_, value)| value)
            .collect::<Vec<_>>();
        let join = |values: &[&SemanticValueType]| match part {
            Part::Services => join_services(values),
            Part::Failure => join_failures(values),
            Part::Constructor | Part::Whole => join_effects(values),
        };
        let joined = join(&values);
        // Some part of a callee's type does not say which argument it comes
        // from, such as the callback of `flatMap`. The type of the arguments
        // that do join, given for every part, makes the call reject the others.
        let disagrees = joined.is_none();
        let joined = joined.unwrap_or_else(|| {
            values[1..].iter().fold(first.clone(), |joined, value| {
                join(&[&joined, value]).unwrap_or(joined)
            })
        });
        if disagrees || undecided.contains(name) || joined.type_ref != first.type_ref {
            widening.joined.insert(name.clone(), joined);
        }
    }
    widening
}

struct Uses<'a> {
    type_parameters: &'a [TypeParameter],
    widening: BTreeMap<String, Vec<(Part, SemanticValueType)>>,
    exact: BTreeMap<String, TypedType>,
    /// Parameters that an argument uses where nothing widens.
    mentioned: BTreeSet<String>,
}

impl Uses<'_> {
    fn parameter<'t>(&self, template: &'t TypedType) -> Option<(&'t str, &'t [TypedType])> {
        type_parameter(template, self.type_parameters)
    }

    fn widens(&mut self, name: &str, part: Part, value: SemanticValueType) {
        // An open type decides nothing yet.
        if !typed_type_contains_hole(&value.type_ref) {
            self.widening
                .entry(name.to_owned())
                .or_default()
                .push((part, value));
        }
    }

    /// Follows the same positions as the widening defaults of spec 2.12: the
    /// argument itself, tuple elements and function results.
    fn collect(&mut self, template: &TypedType, actual: &SemanticValueType) {
        let is_effect = is_effect_or_stream(&actual.type_ref);
        match (self.parameter(template), template) {
            (Some((name, [])), _) if is_effect => {
                self.widens(name, Part::Whole, actual.clone());
            }
            // A value of the parameter's own type, such as the services that
            // `provide` takes, decides the parameter.
            (Some((name, [])), _) => {
                self.mentioned.insert(name.to_owned());
            }
            (Some((name, [success])), _) if is_effect => {
                self.widens(name, Part::Constructor, constructor_of(actual));
                self.exact(success, &applied_argument(actual, 2).type_ref);
            }
            (None, _) if is_effect && same_constructor(template, &actual.type_ref) => {
                for (index, part) in [(0, Part::Services), (1, Part::Failure)] {
                    let template = &type_arguments(template)[index];
                    let actual = applied_argument(actual, index);
                    match self.parameter(template) {
                        Some((name, [])) => self.widens(name, part, actual),
                        _ => self.exact(template, &actual.type_ref),
                    }
                }
                self.exact(
                    &type_arguments(template)[2],
                    &applied_argument(actual, 2).type_ref,
                );
            }
            (None, TypedType::Tuple { elements }) => {
                let values = tuple_elements(actual);
                if elements.len() == values.len() {
                    for (template, actual) in elements.iter().zip(&values) {
                        self.collect(template, actual);
                    }
                }
            }
            (None, TypedType::Function { parameter, result }) => {
                if let Some((actual_parameter, actual_result)) = actual.function_parts() {
                    self.exact(parameter, &actual_parameter.type_ref);
                    self.collect(result, &actual_result);
                }
            }
            _ => self.exact(template, &actual.type_ref),
        }
    }

    fn exact(&mut self, template: &TypedType, actual: &TypedType) {
        infer_type_parameters(template, actual, self.type_parameters, &mut self.exact);
        self.mention(template);
    }

    fn mention(&mut self, template: &TypedType) {
        match template {
            TypedType::Named { name, arguments } => {
                if self.parameter(template).is_some() {
                    self.mentioned.insert(name.clone());
                }
                arguments.iter().for_each(|child| self.mention(child));
            }
            TypedType::ExternalNamed { arguments, .. } => {
                arguments.iter().for_each(|child| self.mention(child));
            }
            TypedType::Record { fields, .. } => {
                fields
                    .iter()
                    .for_each(|field| self.mention(&field.type_ref));
            }
            TypedType::Tuple { elements } => {
                elements.iter().for_each(|child| self.mention(child));
            }
            TypedType::Function { parameter, result } => {
                self.mention(parameter);
                self.mention(result);
            }
            TypedType::RequirementMerge { operands } => {
                operands.iter().for_each(|child| self.mention(child));
            }
            TypedType::TypeFunction { body, .. } => self.mention(body),
            TypedType::TypeFunctionParameter { .. } | TypedType::Hole => {}
        }
    }
}

/// Which services of an expectation to leave open.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ReopenedServices {
    /// Only `{}`.
    Empty,
    /// Every requirement.
    All,
}

/// Opens the parts of an expected type that came only from the arguments
/// typed so far and that this argument may widen. Expecting `{}` or `Never`
/// would make a call inside the argument reject its own services or failure.
///
/// A callback computes its Effect from its own body, so its services are left
/// open even when the earlier arguments need some. An Effect inside another
/// type, such as `Array<Effect<R, E, A>>`, does not widen: there this argument
/// decides the parameter.
pub(crate) fn reopen_widened_channels(
    template: &TypedType,
    expected: &mut SemanticValueType,
    type_parameters: &[TypeParameter],
    open: &BTreeSet<String>,
    services: ReopenedServices,
) {
    if open.is_empty() {
        return;
    }
    let is_open = |template: &TypedType| {
        type_parameter(template, type_parameters).is_some_and(|(name, _)| open.contains(name))
    };
    let mut parts = [false; 2];
    if is_effect_or_stream(&expected.type_ref) {
        if is_open(template) {
            parts = [true; 2];
        } else if same_constructor(template, &expected.type_ref) {
            let arguments = type_arguments(template);
            parts = [is_open(&arguments[0]), is_open(&arguments[1])];
        }
        for (index, is_open) in parts.into_iter().enumerate() {
            let current = &type_arguments(&expected.type_ref)[index];
            let reopens = match index {
                0 => services == ReopenedServices::All || is_empty_row(current),
                _ => is_prelude_never(current),
            };
            if is_open && reopens {
                open_argument(expected, index);
            }
        }
        return;
    }
    match template {
        TypedType::Function { result, .. } => {
            if let Some((parameter, mut value)) = expected.function_parts() {
                let before = value.clone();
                reopen_widened_channels(
                    result,
                    &mut value,
                    type_parameters,
                    open,
                    ReopenedServices::All,
                );
                if value != before {
                    *expected = SemanticValueType::function(parameter, value);
                }
            }
        }
        TypedType::Tuple { elements } => {
            let mut values = tuple_elements(expected);
            if values.len() != elements.len() {
                return;
            }
            let before = values.clone();
            for (template, value) in elements.iter().zip(&mut values) {
                reopen_widened_channels(template, value, type_parameters, open, services);
            }
            if values != before {
                expected.type_ref = TypedType::Tuple {
                    elements: values.iter().map(|value| value.type_ref.clone()).collect(),
                };
                if matches!(expected.key, SemanticTypeKey::Tuple(_)) {
                    expected.key =
                        SemanticTypeKey::Tuple(values.into_iter().map(|value| value.key).collect());
                }
            }
        }
        TypedType::Record { fields, .. } => {
            let templates = fields
                .iter()
                .map(|field| (field.name.as_str(), &field.type_ref))
                .collect::<BTreeMap<_, _>>();
            reopen_fields(&templates, expected, type_parameters, open);
        }
        TypedType::Named { .. } | TypedType::ExternalNamed { .. } if !is_open(template) => {
            let templates = type_arguments(template);
            if templates.len() != type_arguments(&expected.type_ref).len() {
                return;
            }
            for (index, template) in templates.iter().enumerate() {
                let before = applied_argument(expected, index);
                let mut value = before.clone();
                reopen_widened_channels(
                    template,
                    &mut value,
                    type_parameters,
                    open,
                    ReopenedServices::Empty,
                );
                if value != before {
                    set_argument(expected, index, value);
                }
            }
        }
        _ => {}
    }
}

/// Opens the parameters of an expected callback that the lambda annotates and
/// that so far have only the least type. `annotated` says, for each parameter
/// in order, whether it has an annotation, which then decides it.
pub(crate) fn reopen_annotated_parameters(
    template: &TypedType,
    expected: &mut SemanticValueType,
    type_parameters: &[TypeParameter],
    open: &BTreeSet<String>,
    annotated: &[bool],
) {
    let (
        [is_annotated, rest @ ..],
        TypedType::Function {
            parameter: template,
            result,
        },
    ) = (annotated, template)
    else {
        return;
    };
    let Some((mut parameter, mut value)) = expected.function_parts() else {
        return;
    };
    let before = (parameter.clone(), value.clone());
    let is_least = is_empty_row(&parameter.type_ref) || is_prelude_never(&parameter.type_ref);
    if *is_annotated
        && is_least
        && type_parameter(template, type_parameters).is_some_and(|(name, _)| open.contains(name))
    {
        parameter = SemanticValueType {
            type_ref: TypedType::Hole,
            key: SemanticTypeKey::Other,
        };
    }
    reopen_annotated_parameters(result, &mut value, type_parameters, open, rest);
    if before != (parameter.clone(), value.clone()) {
        *expected = SemanticValueType::function(parameter, value);
    }
}

fn reopen_fields(
    templates: &BTreeMap<&str, &TypedType>,
    expected: &mut SemanticValueType,
    type_parameters: &[TypeParameter],
    open: &BTreeSet<String>,
) {
    let TypedType::Record { fields, .. } = &mut expected.type_ref else {
        return;
    };
    for field in fields {
        let Some(template) = templates.get(field.name.as_str()) else {
            continue;
        };
        let mut keyed = match &mut expected.key {
            SemanticTypeKey::Record(values) => values.get_mut(&field.name),
            _ => None,
        };
        let before = keyed
            .as_deref()
            .cloned()
            .unwrap_or_else(|| SemanticValueType {
                type_ref: field.type_ref.clone(),
                key: SemanticTypeKey::Other,
            });
        let mut value = before.clone();
        reopen_widened_channels(
            template,
            &mut value,
            type_parameters,
            open,
            ReopenedServices::Empty,
        );
        if value != before {
            field.type_ref = value.type_ref.clone();
            if let Some(keyed) = &mut keyed {
                **keyed = value;
            }
        }
    }
}

/// Whether an Effect argument for `template` may need services that the
/// arguments typed so far do not.
pub(crate) fn widens_services(
    template: &TypedType,
    type_parameters: &[TypeParameter],
    open: &BTreeSet<String>,
) -> bool {
    let is_open = |template: &TypedType| {
        type_parameter(template, type_parameters).is_some_and(|(name, _)| open.contains(name))
    };
    is_open(template) || is_effect_or_stream(template) && is_open(&type_arguments(template)[0])
}

/// Whether an Effect or a Stream argument has other services or another failure
/// than the parameter that takes it.
pub(crate) fn widens_into(argument: &TypedType, parameter: &TypedType) -> bool {
    same_constructor(argument, parameter)
        && type_arguments(argument)[..2] != type_arguments(parameter)[..2]
}

fn type_parameter<'t>(
    template: &'t TypedType,
    type_parameters: &[TypeParameter],
) -> Option<(&'t str, &'t [TypedType])> {
    match template {
        TypedType::Named { name, arguments }
            if type_parameters
                .iter()
                .any(|parameter| parameter.name == *name) =>
        {
            Some((name, arguments))
        }
        _ => None,
    }
}

fn type_arguments(type_ref: &TypedType) -> &[TypedType] {
    match type_ref {
        TypedType::Named { arguments, .. } | TypedType::ExternalNamed { arguments, .. } => {
            arguments
        }
        _ => &[],
    }
}

fn is_stream(type_ref: &TypedType) -> bool {
    matches!(type_ref, TypedType::ExternalNamed { canonical, .. }
        if canonical == "std/stream::Stream")
}

/// Whether both are an Effect, or both are a Stream.
fn same_constructor(left: &TypedType, right: &TypedType) -> bool {
    is_effect_or_stream(left) && is_effect_or_stream(right) && is_stream(left) == is_stream(right)
}

/// An Effect or a Stream without its success type.
fn constructor_of(value: &SemanticValueType) -> SemanticValueType {
    let mut constructor = value.clone();
    if let TypedType::Named { arguments, .. } | TypedType::ExternalNamed { arguments, .. } =
        &mut constructor.type_ref
    {
        arguments.truncate(2);
    }
    match &mut constructor.key {
        SemanticTypeKey::NamedGeneric { arguments, .. }
        | SemanticTypeKey::ExternalNominal { arguments, .. } => arguments.truncate(2),
        key => *key = SemanticTypeKey::Other,
    }
    constructor
}

pub(super) fn tuple_elements(value: &SemanticValueType) -> Vec<SemanticValueType> {
    let TypedType::Tuple { elements } = &value.type_ref else {
        return Vec::new();
    };
    let keys = match &value.key {
        SemanticTypeKey::Tuple(keys) if keys.len() == elements.len() => Some(keys),
        _ => None,
    };
    elements
        .iter()
        .enumerate()
        .map(|(index, type_ref)| SemanticValueType {
            type_ref: type_ref.clone(),
            key: keys.map_or(SemanticTypeKey::Other, |keys| keys[index].clone()),
        })
        .collect()
}

fn set_argument(value: &mut SemanticValueType, index: usize, argument: SemanticValueType) {
    if let TypedType::Named { arguments, .. } | TypedType::ExternalNamed { arguments, .. } =
        &mut value.type_ref
    {
        arguments[index] = argument.type_ref.clone();
    }
    if let SemanticTypeKey::NamedGeneric { arguments, .. }
    | SemanticTypeKey::ExternalNominal { arguments, .. }
    | SemanticTypeKey::Adt { arguments, .. }
    | SemanticTypeKey::Struct { arguments, .. } = &mut value.key
    {
        if let Some(slot) = arguments.get_mut(index) {
            *slot = argument;
        }
    }
}

fn open_argument(value: &mut SemanticValueType, index: usize) {
    set_argument(
        value,
        index,
        SemanticValueType {
            type_ref: TypedType::Hole,
            key: SemanticTypeKey::Other,
        },
    );
}

fn is_empty_row(type_ref: &TypedType) -> bool {
    matches!(type_ref, TypedType::Record { closed: true, fields } if fields.is_empty())
}

fn same_type(left: &SemanticValueType, right: &SemanticValueType) -> bool {
    semantic_values_have_same_identity(left, right)
}

/// The one failure that is not `Never`. Two different failures do not join.
fn join_failures(values: &[&SemanticValueType]) -> Option<SemanticValueType> {
    let mut failures = values
        .iter()
        .filter(|value| !is_prelude_never(&value.type_ref));
    let Some(first) = failures.next() else {
        return values.first().map(|value| (*value).clone());
    };
    failures
        .all(|other| same_type(first, other))
        .then(|| (*first).clone())
}

/// The services that any of the requirements names, in the order in which they
/// first appear. One service name with two types does not join.
fn join_services(values: &[&SemanticValueType]) -> Option<SemanticValueType> {
    // One requirement keeps its own spelling: the backends compare it with the
    // argument that it came from.
    let mut needed = values.iter().filter(|value| !is_empty_row(&value.type_ref));
    let Some(first) = needed.next() else {
        return values.first().map(|value| (*value).clone());
    };
    if needed.all(|other| same_type(first, other)) {
        return Some((*first).clone());
    }
    let mut fields = BTreeMap::<String, SemanticValueType>::new();
    let mut order = Vec::<String>::new();
    let mut open = Vec::<SemanticValueType>::new();
    let mut has_keys = true;
    let mut pending = values
        .iter()
        .rev()
        .map(|value| (*value).clone())
        .collect::<Vec<_>>();
    while let Some(row) = pending.pop() {
        match (&row.type_ref, &row.key) {
            (
                TypedType::Record {
                    closed: true,
                    fields: services,
                },
                key,
            ) => {
                let keys = match key {
                    SemanticTypeKey::Record(keys) => Some(keys),
                    _ => None,
                };
                has_keys &= keys.is_some() || services.is_empty();
                for service in services {
                    let value = keys
                        .and_then(|keys| keys.get(&service.name))
                        .cloned()
                        .unwrap_or_else(|| SemanticValueType {
                            type_ref: service.type_ref.clone(),
                            key: SemanticTypeKey::Other,
                        });
                    match fields.get(&service.name) {
                        _ if service.optional => return None,
                        Some(known)
                            if known.type_ref != value.type_ref && !same_type(known, &value) =>
                        {
                            return None;
                        }
                        Some(_) => {}
                        None => {
                            order.push(service.name.clone());
                            fields.insert(service.name.clone(), value);
                        }
                    }
                }
            }
            (_, SemanticTypeKey::RequirementMerge(operands)) => {
                pending.extend(operands.iter().rev().cloned());
            }
            (TypedType::RequirementMerge { operands }, _) => {
                pending.extend(operands.iter().rev().map(|operand| SemanticValueType {
                    type_ref: operand.clone(),
                    key: SemanticTypeKey::Other,
                }));
            }
            (TypedType::Named { .. }, _) => {
                if !open.iter().any(|known| same_type(known, &row)) {
                    open.push(row);
                }
            }
            _ => return None,
        }
    }
    let row = SemanticValueType {
        type_ref: TypedType::Record {
            closed: true,
            fields: order
                .into_iter()
                .map(|name| TypedRecordField {
                    optional: false,
                    type_ref: fields[&name].type_ref.clone(),
                    name,
                })
                .collect(),
        },
        key: if has_keys {
            SemanticTypeKey::Record(fields)
        } else {
            SemanticTypeKey::Other
        },
    };
    if open.is_empty() {
        return Some(row);
    }
    if !is_empty_row(&row.type_ref) {
        open.push(row);
    }
    Some(normalize_semantic_requirement_merge(open))
}

/// Effects, or Streams, that differ only in their services and failure. The
/// success type, which a constructor does not have, does not widen.
fn join_effects(values: &[&SemanticValueType]) -> Option<SemanticValueType> {
    let (first, rest) = values.split_first()?;
    let has_success = type_arguments(&first.type_ref).len() == 3;
    if rest.iter().any(|other| {
        is_stream(&first.type_ref) != is_stream(&other.type_ref)
            || has_success && !same_type(&applied_argument(first, 2), &applied_argument(other, 2))
    }) {
        return None;
    }
    let part = |index: usize| {
        values
            .iter()
            .map(|value| applied_argument(value, index))
            .collect::<Vec<_>>()
    };
    let services = join_services(&part(0).iter().collect::<Vec<_>>())?;
    let failure = join_failures(&part(1).iter().collect::<Vec<_>>())?;
    let mut joined = (*first).clone();
    set_argument(&mut joined, 0, services);
    set_argument(&mut joined, 1, failure);
    Some(joined)
}
