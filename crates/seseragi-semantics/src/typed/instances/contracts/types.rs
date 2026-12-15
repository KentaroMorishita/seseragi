use crate::{ExternalTraitBinding, ExternalTypeBinding, ResolvedModule, SymbolId};
use seseragi_syntax::{InterfaceMethod, SurfaceMethod, TypeParameter, TypeRef};
use std::collections::BTreeMap;

mod aliases;
mod coherence;
mod interface;
mod model;
mod operator;
mod resolution;

pub(super) use operator::{imported_operator_method_matches, local_operator_method_matches};

pub(crate) use coherence::{dependency_head, local_head, CoherenceHead, HeadRelation};
use model::{ContractMethod, ContractType};
use resolution::{contract_constraint, contract_type, declaration_type_parameters, method_binders};

/// Reuse the exact source application's owner/scoped-slot proof for semantic
/// projection. An unapplied alias-wide boolean loses its supplied arguments.
pub(crate) fn alias_constructor_omitted_suffix(
    resolved: &ResolvedModule,
    application: &TypeRef,
) -> Option<usize> {
    let raw = contract_type(resolved, application, &BTreeMap::new(), &BTreeMap::new())?;
    let normalized = aliases::normalize_type(resolved, raw, &mut Default::default())?;
    aliases::omitted_constructor_suffix(resolved, &normalized)
}

/// Transport the same checked constructor body used for registration and
/// method contracts. This must not reconstruct a lambda from a display name.
pub(crate) fn alias_constructor_type_function(
    resolved: &ResolvedModule,
    application: &TypeRef,
) -> Option<crate::TypedType> {
    let raw = contract_type(resolved, application, &BTreeMap::new(), &BTreeMap::new())?;
    let normalized = aliases::normalize_type(resolved, raw, &mut Default::default())?;
    if !matches!(normalized, ContractType::TypeFunction { .. }) {
        return None;
    }
    fn convert(resolved: &ResolvedModule, value: ContractType) -> Option<crate::TypedType> {
        use crate::{TypedRecordField, TypedType};
        use model::TypeIdentity;
        Some(match value {
            ContractType::TypeFunction {
                parameter_kinds,
                body,
            } => TypedType::TypeFunction {
                parameter_kinds,
                body: Box::new(convert(resolved, *body)?),
            },
            ContractType::TypeFunctionParameter { depth, index } => {
                TypedType::TypeFunctionParameter { depth, index }
            }
            ContractType::Named(TypeIdentity::Canonical(canonical)) => {
                let name = resolved
                    .symbols
                    .iter()
                    .find(|symbol| {
                        symbol.namespace == crate::SymbolNamespace::Type
                            && symbol.canonical.as_deref() == Some(&canonical)
                    })
                    .map(|symbol| symbol.spelling.clone())
                    .unwrap_or_else(|| canonical.clone());
                TypedType::ExternalNamed {
                    name,
                    canonical,
                    arguments: vec![],
                }
            }
            ContractType::Apply {
                constructor,
                arguments,
            } => {
                let constructor = convert(resolved, *constructor)?;
                crate::typed::type_functions::apply(
                    &constructor,
                    arguments
                        .into_iter()
                        .map(|argument| convert(resolved, argument))
                        .collect::<Option<_>>()?,
                )?
            }
            ContractType::Function { parameter, result } => TypedType::Function {
                parameter: Box::new(convert(resolved, *parameter)?),
                result: Box::new(convert(resolved, *result)?),
            },
            ContractType::Tuple(elements) => TypedType::Tuple {
                elements: elements
                    .into_iter()
                    .map(|element| convert(resolved, element))
                    .collect::<Option<_>>()?,
            },
            ContractType::Record { closed, fields } => TypedType::Record {
                closed,
                fields: fields
                    .into_iter()
                    .map(|(name, optional, field)| {
                        Some(TypedRecordField {
                            name,
                            optional,
                            type_ref: convert(resolved, field)?,
                        })
                    })
                    .collect::<Option<_>>()?,
            },
            ContractType::RequirementMerge(operands) => TypedType::RequirementMerge {
                operands: operands
                    .into_iter()
                    .map(|operand| convert(resolved, operand))
                    .collect::<Option<_>>()?,
            },
            // No private proof slot, free declaration binder, hole or
            // unresolved identity leaves the finite closed-function producer.
            _ => return None,
        })
    }
    convert(resolved, normalized)
}

pub(in crate::typed::instances) fn unrepresented_alias_head(
    resolved: &ResolvedModule,
    type_ref: &TypeRef,
) -> bool {
    let Some(raw) = contract_type(resolved, type_ref, &BTreeMap::new(), &BTreeMap::new()) else {
        // Name resolution reports an unknown type separately.
        return false;
    };
    aliases::normalize_type(resolved, raw, &mut Default::default()).is_none()
}

/// Instance registration and selected evidence must use the same expanded
/// identity as method contracts. Alias substitution keeps resolved symbol
/// owners and binders, including imported representation bindings.
pub(in crate::typed::instances) fn canonical_type_identity(
    resolved: &ResolvedModule,
    type_ref: &TypeRef,
    binders: &BTreeMap<&str, usize>,
) -> Option<String> {
    let type_ref = contract_type(resolved, type_ref, &BTreeMap::new(), &BTreeMap::new())?;
    let type_ref = aliases::normalize_type(resolved, type_ref, &mut Default::default())?;
    render_identity(resolved, &type_ref, binders)
}

pub(in crate::typed::instances) fn has_unrepresented_parameters(
    resolved: &ResolvedModule,
    origin: seseragi_syntax::ByteSpan,
    parameters: &[TypeParameter],
    arguments: &[TypeRef],
) -> bool {
    fn contains(type_ref: &ContractType, id: SymbolId) -> bool {
        match type_ref {
            ContractType::TypeFunction { body, .. } => contains(body, id),
            ContractType::Parameter(actual) => *actual == id,
            ContractType::Apply {
                constructor,
                arguments,
            } => {
                contains(constructor, id) || arguments.iter().any(|argument| contains(argument, id))
            }
            ContractType::Function { parameter, result } => {
                contains(parameter, id) || contains(result, id)
            }
            ContractType::Tuple(elements) | ContractType::RequirementMerge(elements) => {
                elements.iter().any(|element| contains(element, id))
            }
            ContractType::Record { fields, .. } => {
                fields.iter().any(|(_, _, field)| contains(field, id))
            }
            _ => false,
        }
    }
    let Some(parameters) = declaration_type_parameters(resolved, origin, parameters) else {
        return false;
    };
    let types = arguments
        .iter()
        .filter_map(|argument| {
            let type_ref = contract_type(resolved, argument, &BTreeMap::new(), &BTreeMap::new())?;
            aliases::normalize_type(resolved, type_ref, &mut Default::default())
        })
        .collect::<Vec<_>>();
    parameters
        .iter()
        .any(|parameter| !types.iter().any(|type_ref| contains(type_ref, *parameter)))
}

fn render_identity(
    resolved: &ResolvedModule,
    type_ref: &ContractType,
    binders: &BTreeMap<&str, usize>,
) -> Option<String> {
    use model::TypeIdentity;
    Some(match type_ref {
        ContractType::TypeFunction {
            parameter_kinds,
            body,
        } => format!(
            "lambda[{}]({})",
            parameter_kinds
                .iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(","),
            render_identity(resolved, body, binders)?,
        ),
        ContractType::TypeFunctionParameter { depth, index } => format!("@{depth}:{index}"),
        ContractType::Binder(index) => format!("${index}"),
        ContractType::Parameter(id) => {
            let symbol = resolved.symbols.iter().find(|symbol| symbol.id == *id)?;
            format!("${}", binders.get(symbol.spelling.as_str())?)
        }
        ContractType::Named(TypeIdentity::Canonical(identity)) => identity.clone(),
        ContractType::Named(TypeIdentity::Symbol(id)) => resolved
            .symbols
            .iter()
            .find(|symbol| symbol.id == *id)?
            .spelling
            .clone(),
        ContractType::Apply {
            constructor,
            arguments,
        } => format!(
            "{}<{}>",
            render_identity(resolved, constructor, binders)?,
            arguments
                .iter()
                .map(|argument| render_identity(resolved, argument, binders))
                .collect::<Option<Vec<_>>>()?
                .join(",")
        ),
        ContractType::Function { parameter, result } => format!(
            "({}->{})",
            render_identity(resolved, parameter, binders)?,
            render_identity(resolved, result, binders)?
        ),
        ContractType::Tuple(elements) => format!(
            "({})",
            elements
                .iter()
                .map(|element| render_identity(resolved, element, binders))
                .collect::<Option<Vec<_>>>()?
                .join(",")
        ),
        ContractType::Record { closed, fields } => format!(
            "{}{{{}}}",
            if *closed { "" } else { "open" },
            fields
                .iter()
                .map(|(name, optional, type_ref)| Some(format!(
                    "{name}{}:{}",
                    if *optional { "?" } else { "" },
                    render_identity(resolved, type_ref, binders)?
                )))
                .collect::<Option<Vec<_>>>()?
                .join(",")
        ),
        ContractType::Hole => "_".to_owned(),
        ContractType::AliasSlot { .. } => return None,
        ContractType::RequirementMerge(operands) => operands
            .iter()
            .map(|operand| render_identity(resolved, operand, binders))
            .collect::<Option<Vec<_>>>()?
            .join("&"),
    })
}

pub(super) struct ImportedMethodContext<'a> {
    pub(super) trait_parameters: &'a [TypeParameter],
    pub(super) bindings: &'a [ExternalTypeBinding],
    pub(super) trait_bindings: &'a [ExternalTraitBinding],
    pub(super) trait_name: &'a str,
    pub(super) trait_canonical: &'a str,
}

/// How a method is compared with its trait contract.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Comparison {
    /// Both signatures are written correctly, so they must be the same.
    Exact,
    /// A type in one of them is already reported and is a hole here, so only
    /// the types around the holes are compared.
    AroundHoles,
}

impl Comparison {
    fn matches(self, expected: Option<ContractMethod>, actual: Option<ContractMethod>) -> bool {
        match (self, expected, actual) {
            (Self::Exact, Some(expected), Some(actual)) => {
                without_open_arguments(expected) == without_open_arguments(actual)
            }
            (Self::AroundHoles, Some(expected), Some(actual)) => {
                agree_around_holes(&expected.type_ref, &actual.type_ref)
                    && expected.constraints.len() == actual.constraints.len()
                    && expected.constraints.iter().all(|expected| {
                        actual.constraints.iter().any(|actual| {
                            expected.trait_identity == actual.trait_identity
                                && all_agree_around_holes(&expected.arguments, &actual.arguments)
                        })
                    })
            }
            // An unproved alias contract is not permission to skip signature
            // checking, unless the reported type is what left it unproved.
            (comparison, _, _) => comparison == Self::AroundHoles,
        }
    }
}

/// `Either<E, _>` and `Either<E>` are the same constructor, so a signature may
/// use either one where its contract uses the other. `where` constraints are
/// compared as a set: an implementation may list them in another order than
/// its trait.
fn without_open_arguments(method: ContractMethod) -> ContractMethod {
    let mut method = open_arguments_dropped(method);
    method.constraints.sort();
    method
}

/// `method` with every trailing `_` argument dropped, its constraints kept in
/// their written order.
fn open_arguments_dropped(mut method: ContractMethod) -> ContractMethod {
    drop_open_arguments(&mut method.type_ref);
    for constraint in &mut method.constraints {
        constraint
            .arguments
            .iter_mut()
            .for_each(drop_open_arguments);
    }
    method
}

fn drop_open_arguments(type_ref: &mut ContractType) {
    match type_ref {
        ContractType::Apply {
            constructor,
            arguments,
        } => {
            drop_open_arguments(constructor);
            arguments.iter_mut().for_each(drop_open_arguments);
            while arguments.last() == Some(&ContractType::Hole) {
                arguments.pop();
            }
            if arguments.is_empty() {
                *type_ref = (**constructor).clone();
            }
        }
        ContractType::TypeFunction { body, .. } => drop_open_arguments(body),
        ContractType::Function { parameter, result } => {
            drop_open_arguments(parameter);
            drop_open_arguments(result);
        }
        ContractType::Record { fields, .. } => fields
            .iter_mut()
            .for_each(|(_, _, field)| drop_open_arguments(field)),
        ContractType::Tuple(elements) | ContractType::RequirementMerge(elements) => {
            elements.iter_mut().for_each(drop_open_arguments)
        }
        ContractType::TypeFunctionParameter { .. }
        | ContractType::Binder(_)
        | ContractType::Parameter(_)
        | ContractType::AliasSlot { .. }
        | ContractType::Named(_)
        | ContractType::Hole => {}
    }
}

fn all_agree_around_holes(expected: &[ContractType], actual: &[ContractType]) -> bool {
    expected.len() == actual.len()
        && expected
            .iter()
            .zip(actual)
            .all(|(expected, actual)| agree_around_holes(expected, actual))
}

fn agree_around_holes(expected: &ContractType, actual: &ContractType) -> bool {
    match (expected, actual) {
        (ContractType::Hole, _) | (_, ContractType::Hole) => true,
        (
            ContractType::TypeFunction {
                parameter_kinds: expected_kinds,
                body: expected,
            },
            ContractType::TypeFunction {
                parameter_kinds: actual_kinds,
                body: actual,
            },
        ) => expected_kinds == actual_kinds && agree_around_holes(expected, actual),
        (
            ContractType::Apply {
                constructor: expected_constructor,
                arguments: expected,
            },
            ContractType::Apply {
                constructor: actual_constructor,
                arguments: actual,
            },
        ) => {
            agree_around_holes(expected_constructor, actual_constructor)
                && all_agree_around_holes(expected, actual)
        }
        (
            ContractType::Function {
                parameter: expected_parameter,
                result: expected_result,
            },
            ContractType::Function {
                parameter: actual_parameter,
                result: actual_result,
            },
        ) => {
            agree_around_holes(expected_parameter, actual_parameter)
                && agree_around_holes(expected_result, actual_result)
        }
        (
            ContractType::Record {
                closed: expected_closed,
                fields: expected,
            },
            ContractType::Record {
                closed: actual_closed,
                fields: actual,
            },
        ) => {
            expected_closed == actual_closed
                && expected.len() == actual.len()
                && expected.iter().zip(actual).all(|(expected, actual)| {
                    expected.0 == actual.0
                        && expected.1 == actual.1
                        && agree_around_holes(&expected.2, &actual.2)
                })
        }
        (ContractType::Tuple(expected), ContractType::Tuple(actual))
        | (ContractType::RequirementMerge(expected), ContractType::RequirementMerge(actual)) => {
            all_agree_around_holes(expected, actual)
        }
        _ => expected == actual,
    }
}

/// A trait method and its implementation, both written over the instance's
/// types and the method's own binders, with aliases expanded.
/// None when the trait and the instance, or the two methods, have different
/// numbers of type parameters.
pub(super) struct MethodContracts(Option<(Option<ContractMethod>, Option<ContractMethod>)>);

impl MethodContracts {
    pub(super) fn matches(self, comparison: Comparison) -> bool {
        self.0
            .is_some_and(|(expected, actual)| comparison.matches(expected, actual))
    }

    /// For each `where` constraint of the trait method, in its order, the
    /// position of the same constraint in the implementation's `where`. None
    /// when they cannot be paired one to one.
    pub(super) fn constraint_order(self) -> Option<Vec<usize>> {
        let (Some(expected), Some(actual)) = self.0? else {
            return None;
        };
        let (expected, actual) = (
            open_arguments_dropped(expected),
            open_arguments_dropped(actual),
        );
        if expected.constraints.len() != actual.constraints.len() {
            return None;
        }
        let mut used = vec![false; actual.constraints.len()];
        expected
            .constraints
            .iter()
            .map(|expected| {
                let index = actual
                    .constraints
                    .iter()
                    .enumerate()
                    .position(|(index, actual)| !used[index] && actual == expected)?;
                used[index] = true;
                Some(index)
            })
            .collect()
    }
}

pub(super) fn method_contract_matches(
    resolved: &ResolvedModule,
    trait_span: seseragi_syntax::ByteSpan,
    trait_parameters: &[TypeParameter],
    instance_arguments: &[TypeRef],
    expected: &SurfaceMethod,
    actual: &SurfaceMethod,
    comparison: Comparison,
) -> Option<bool> {
    method_contracts(
        resolved,
        trait_span,
        trait_parameters,
        instance_arguments,
        expected,
        actual,
    )
    .map(|contracts| contracts.matches(comparison))
}

pub(super) fn method_contracts(
    resolved: &ResolvedModule,
    trait_span: seseragi_syntax::ByteSpan,
    trait_parameters: &[TypeParameter],
    instance_arguments: &[TypeRef],
    expected: &SurfaceMethod,
    actual: &SurfaceMethod,
) -> Option<MethodContracts> {
    if trait_parameters.len() != instance_arguments.len()
        || expected.type_parameters.len() != actual.type_parameters.len()
    {
        return Some(MethodContracts(None));
    }

    let expected_binders = method_binders(resolved, expected)?;
    let actual_binders = method_binders(resolved, actual)?;
    let trait_symbols = declaration_type_parameters(resolved, trait_span, trait_parameters)?;
    let mut substitutions = BTreeMap::new();
    for (symbol, argument) in trait_symbols.into_iter().zip(instance_arguments) {
        substitutions.insert(
            symbol,
            contract_type(resolved, argument, &BTreeMap::new(), &BTreeMap::new())?,
        );
    }

    let expected_arities = expected
        .type_parameters
        .iter()
        .map(|parameter| parameter.arity)
        .collect::<Vec<_>>();
    let actual_arities = actual
        .type_parameters
        .iter()
        .map(|parameter| parameter.arity)
        .collect::<Vec<_>>();
    let expected = contract_method(resolved, expected, &expected_binders, &substitutions)?;
    let actual = contract_method(resolved, actual, &actual_binders, &BTreeMap::new())?;
    Some(MethodContracts(Some((
        aliases::normalize(resolved, expected, &expected_arities),
        aliases::normalize(resolved, actual, &actual_arities),
    ))))
}

pub(super) fn imported_method_contract_matches(
    resolved: &ResolvedModule,
    instance_arguments: &[TypeRef],
    expected: &InterfaceMethod,
    actual: &SurfaceMethod,
    context: ImportedMethodContext<'_>,
    comparison: Comparison,
) -> Option<bool> {
    imported_method_contracts(resolved, instance_arguments, expected, actual, context)
        .map(|contracts| contracts.matches(comparison))
}

pub(super) fn imported_method_contracts(
    resolved: &ResolvedModule,
    instance_arguments: &[TypeRef],
    expected: &InterfaceMethod,
    actual: &SurfaceMethod,
    context: ImportedMethodContext<'_>,
) -> Option<MethodContracts> {
    if context.trait_parameters.len() != instance_arguments.len()
        || expected.scheme.type_parameters.len() != actual.type_parameters.len()
    {
        return Some(MethodContracts(None));
    }

    let actual_binders = method_binders(resolved, actual)?;
    let substitutions = context
        .trait_parameters
        .iter()
        .zip(instance_arguments)
        .map(|(parameter, argument)| {
            Some((
                parameter.name.clone(),
                contract_type(resolved, argument, &BTreeMap::new(), &BTreeMap::new())?,
            ))
        })
        .collect::<Option<BTreeMap<_, _>>>()?;
    let expected_arities = expected
        .scheme
        .type_parameters
        .iter()
        .map(|parameter| parameter.arity)
        .collect::<Vec<_>>();
    let actual_arities = actual
        .type_parameters
        .iter()
        .map(|parameter| parameter.arity)
        .collect::<Vec<_>>();
    let expected = interface::contract_method_from_interface(
        expected,
        &substitutions,
        context.bindings,
        context.trait_bindings,
        context.trait_name,
        context.trait_canonical,
    )?;
    let actual = contract_method(resolved, actual, &actual_binders, &BTreeMap::new())?;
    Some(MethodContracts(Some((
        aliases::normalize(resolved, expected, &expected_arities),
        aliases::normalize(resolved, actual, &actual_arities),
    ))))
}

fn contract_method(
    resolved: &ResolvedModule,
    method: &SurfaceMethod,
    binders: &BTreeMap<SymbolId, u32>,
    substitutions: &BTreeMap<SymbolId, ContractType>,
) -> Option<ContractMethod> {
    let result = contract_type(resolved, &method.return_type, binders, substitutions)?;
    let type_ref = method
        .parameters
        .iter()
        .rev()
        .try_fold(result, |result, parameter| {
            Some(ContractType::Function {
                parameter: Box::new(contract_type(
                    resolved,
                    &parameter.type_ref,
                    binders,
                    substitutions,
                )?),
                result: Box::new(result),
            })
        })?;
    // Omitted source parameters mean one anonymous Prelude Unit parameter.
    // Compare the full function type, so a returned function remains distinct
    // from this parameter while explicit currying can still match the contract.
    let type_ref = if method.parameters.is_empty() {
        ContractType::Function {
            parameter: Box::new(ContractType::Named(model::TypeIdentity::Canonical(
                "std/prelude::Unit".to_owned(),
            ))),
            result: Box::new(type_ref),
        }
    } else {
        type_ref
    };
    let constraints = method
        .constraints
        .iter()
        .map(|constraint| contract_constraint(resolved, constraint, binders, substitutions))
        .collect::<Option<Vec<_>>>()?;
    Some(ContractMethod {
        type_ref,
        constraints,
    })
}
