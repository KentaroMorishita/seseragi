//! The types of sibling branches, arms and elements that fix each other.
//!
//! Without an expected type, `Nothing` keeps its type parameter open, and the
//! checker types it as `Maybe<A>`. A sibling such as `Just 1` then fixes `A`.
//!
//! The `A` of `Nothing` is compared by name with the types in scope, so inside
//! `fn f<A>` it looks like the `A` of `f`. A position with such a name is
//! tried at the type of a sibling. The check of the branch at that type then
//! decides: a value of the real `A` does not have it.
//!
//! Every other position keeps its type, and the ordinary checks still compare
//! the branches.

use crate::typed::semantic_types::{is_standard_never_value, SemanticTypeKey, SemanticValueType};
use crate::typed::type_ref::{application_argument_type_from_expr, typed_type_contains_hole};
use crate::{SymbolKind, SymbolNamespace, TypedType};
use seseragi_syntax::SurfaceExpr;

use super::{PureExpressionContext, SurfaceExpressionAnalysis};

pub(super) fn checked_value(analysis: &SurfaceExpressionAnalysis) -> SemanticValueType {
    SemanticValueType {
        type_ref: application_argument_type_from_expr(&analysis.value),
        key: analysis.semantic_type.clone(),
    }
}

/// Types `branch` again with the type that its `siblings` fix. `None` keeps
/// the first result: the branch was not open, the siblings leave it open, or
/// it does not have that type.
pub(super) fn retype_against_siblings<'a>(
    surface: &SurfaceExpr,
    branch: &SurfaceExpressionAnalysis,
    siblings: impl Iterator<Item = &'a SurfaceExpressionAnalysis> + 'a,
    context: &PureExpressionContext<'_>,
    type_body: &mut impl FnMut(&SurfaceExpr, &PureExpressionContext<'_>) -> SurfaceExpressionAnalysis,
) -> Option<SurfaceExpressionAnalysis> {
    let expected = if is_untyped(branch) {
        common_type(siblings, context)?
    } else {
        fixed_by(&checked_value(branch), &typed_values(siblings), context)?
    };
    let retyped = type_body(surface, &context.with_expected(Some(expected)));
    (retyped.pure_call_issue.is_none() && retyped.semantic_type != SemanticTypeKey::Invalid)
        .then_some(retyped)
}

/// Whether a sibling has to fix the type of an expression or a part of it.
pub(super) fn is_open(
    analysis: &SurfaceExpressionAnalysis,
    context: &PureExpressionContext<'_>,
) -> bool {
    is_untyped(analysis)
        || has_position(&checked_value(analysis), &|value| {
            may_be_open(value, context)
        })
}

/// Whether the check of an expression left its type or a part of it unknown.
fn is_untyped(analysis: &SurfaceExpressionAnalysis) -> bool {
    analysis.pure_call_issue.is_some()
        || typed_type_contains_hole(&application_argument_type_from_expr(&analysis.value))
}

fn typed_values<'a>(
    analyses: impl Iterator<Item = &'a SurfaceExpressionAnalysis> + 'a,
) -> Vec<SemanticValueType> {
    analyses
        .filter(|analysis| !is_untyped(analysis))
        .map(checked_value)
        .collect()
}

/// The type of the first typed expression, with its open positions taken from
/// the others: `Maybe<Int>` for `Nothing` and `Just 1`.
pub(super) fn common_type<'a>(
    analyses: impl Iterator<Item = &'a SurfaceExpressionAnalysis> + 'a,
    context: &PureExpressionContext<'_>,
) -> Option<SemanticValueType> {
    let values = typed_values(analyses);
    let (first, others) = values.split_first()?;
    Some(fixed_by(first, others, context).unwrap_or_else(|| first.clone()))
}

/// `value` with its open positions taken from `siblings`. `None` when they
/// change nothing or leave a position open.
fn fixed_by(
    value: &SemanticValueType,
    siblings: &[SemanticValueType],
    context: &PureExpressionContext<'_>,
) -> Option<SemanticValueType> {
    let may_be_open = |value: &SemanticValueType| may_be_open(value, context);
    if !has_position(value, &may_be_open) {
        return None;
    }
    let mut filled = value.clone();
    // A sibling whose type only looks open, such as another `Nothing`, comes
    // after the ones whose type is certain.
    for sibling in siblings {
        filled = fill(&filled, sibling, &may_be_open, &may_be_open);
    }
    for sibling in siblings {
        filled = fill(&filled, sibling, &may_be_open, &|value| {
            is_open_position(value, context)
        });
    }
    (filled != *value && !has_open_position(&filled, context)).then_some(filled)
}

/// `value` with the `sibling`'s type at every position that `open` names,
/// unless `unfixed` holds for the sibling there.
fn fill(
    value: &SemanticValueType,
    sibling: &SemanticValueType,
    open: &impl Fn(&SemanticValueType) -> bool,
    unfixed: &impl Fn(&SemanticValueType) -> bool,
) -> SemanticValueType {
    if open(value) {
        let fixes = !has_position(sibling, unfixed)
            && sibling.key != SemanticTypeKey::Invalid
            && !typed_type_contains_hole(&sibling.type_ref)
            && !is_standard_never_value(sibling);
        return if fixes {
            sibling.clone()
        } else {
            value.clone()
        };
    }
    fill_children(value, sibling, &|value, sibling| {
        fill(value, sibling, open, unfixed)
    })
    .unwrap_or_else(|| value.clone())
}

/// `None` when the two types are not built alike.
fn fill_children(
    value: &SemanticValueType,
    sibling: &SemanticValueType,
    fill: &dyn Fn(&SemanticValueType, &SemanticValueType) -> SemanticValueType,
) -> Option<SemanticValueType> {
    let mut filled = value.clone();
    match (&mut filled.key, &sibling.key) {
        (
            SemanticTypeKey::Function { parameter, result },
            SemanticTypeKey::Function {
                parameter: other_parameter,
                result: other_result,
            },
        ) => {
            **parameter = fill(parameter, other_parameter);
            **result = fill(result, other_result);
            filled.type_ref = TypedType::Function {
                parameter: Box::new(parameter.type_ref.clone()),
                result: Box::new(result.type_ref.clone()),
            };
        }
        (SemanticTypeKey::Tuple(keys), SemanticTypeKey::Tuple(other_keys)) => {
            let (
                TypedType::Tuple { elements },
                TypedType::Tuple {
                    elements: other_elements,
                },
            ) = (&mut filled.type_ref, &sibling.type_ref)
            else {
                return None;
            };
            if keys.len() != other_keys.len()
                || keys.len() != elements.len()
                || keys.len() != other_elements.len()
            {
                return None;
            }
            for (index, (key, element)) in keys.iter_mut().zip(elements).enumerate() {
                let child = fill(
                    &SemanticValueType {
                        type_ref: element.clone(),
                        key: key.clone(),
                    },
                    &SemanticValueType {
                        type_ref: other_elements[index].clone(),
                        key: other_keys[index].clone(),
                    },
                );
                *key = child.key;
                *element = child.type_ref;
            }
        }
        (SemanticTypeKey::Record(keys), SemanticTypeKey::Record(other_keys)) => {
            let TypedType::Record { fields, .. } = &mut filled.type_ref else {
                return None;
            };
            for field in fields {
                let (Some(value), Some(other)) =
                    (keys.get_mut(&field.name), other_keys.get(&field.name))
                else {
                    return None;
                };
                *value = fill(value, other);
                field.type_ref = value.type_ref.clone();
            }
        }
        (key, other) => {
            let (arguments, other_arguments) = (arguments_mut(key)?, arguments(other)?);
            let (TypedType::Named {
                arguments: types, ..
            }
            | TypedType::ExternalNamed {
                arguments: types, ..
            }) = &mut filled.type_ref
            else {
                return None;
            };
            if arguments.len() != other_arguments.len() || arguments.len() != types.len() {
                return None;
            }
            for ((argument, other), type_ref) in
                arguments.iter_mut().zip(other_arguments).zip(types)
            {
                *argument = fill(argument, other);
                *type_ref = argument.type_ref.clone();
            }
        }
    }
    Some(filled)
}

fn arguments(key: &SemanticTypeKey) -> Option<&[SemanticValueType]> {
    match key {
        SemanticTypeKey::Adt { arguments, .. }
        | SemanticTypeKey::Struct { arguments, .. }
        | SemanticTypeKey::ExternalNominal { arguments, .. }
        | SemanticTypeKey::NamedGeneric { arguments, .. } => Some(arguments),
        _ => None,
    }
}

fn arguments_mut(key: &mut SemanticTypeKey) -> Option<&mut Vec<SemanticValueType>> {
    match key {
        SemanticTypeKey::Adt { arguments, .. }
        | SemanticTypeKey::Struct { arguments, .. }
        | SemanticTypeKey::ExternalNominal { arguments, .. }
        | SemanticTypeKey::NamedGeneric { arguments, .. } => Some(arguments),
        _ => None,
    }
}

/// Whether nothing has fixed this type yet: it is still a parameter of the
/// type that a constructor such as `Nothing` belongs to, or of a signature.
fn is_open_position(value: &SemanticValueType, context: &PureExpressionContext<'_>) -> bool {
    match &value.key {
        SemanticTypeKey::SchemeParameter(_) => true,
        SemanticTypeKey::TypeParameter(parameter) => {
            !context
                .lexical_type_parameters
                .values()
                .any(|bound| bound == parameter)
                && context.semantic_types().declares_parameter(*parameter)
        }
        // `succeed Nothing` keeps only the name of the parameter.
        SemanticTypeKey::Other => matches!(
            &value.type_ref,
            TypedType::Named { name, arguments }
                if arguments.is_empty()
                    && !context.lexical_type_parameters.contains_key(name)
                    && !names_declared_type(name, context)
        ),
        _ => false,
    }
}

/// Whether nothing may have fixed this type yet. A type in scope that shares
/// its name with the type parameter of a declaration may stand for either.
fn may_be_open(value: &SemanticValueType, context: &PureExpressionContext<'_>) -> bool {
    is_open_position(value, context)
        || matches!(
            &value.type_ref,
            TypedType::Named { name, arguments }
                if arguments.is_empty()
                    && !crate::prelude::is_standalone_symbol(SymbolNamespace::Type, name)
                    && context.resolution.resolved().symbols.iter().any(|symbol| {
                        symbol.kind == SymbolKind::TypeParameter
                            && symbol.spelling == *name
                            && context.semantic_types().declares_parameter(symbol.id)
                    })
        )
}

fn names_declared_type(name: &str, context: &PureExpressionContext<'_>) -> bool {
    crate::prelude::is_standalone_symbol(SymbolNamespace::Type, name)
        || context.resolution.resolved().symbols.iter().any(|symbol| {
            symbol.namespace == SymbolNamespace::Type
                && symbol.kind != SymbolKind::TypeParameter
                && symbol.spelling == name
        })
}

pub(super) fn has_open_position(
    value: &SemanticValueType,
    context: &PureExpressionContext<'_>,
) -> bool {
    has_position(value, &|value| is_open_position(value, context))
}

/// Whether `found` holds for the type or for one of its parts.
fn has_position(value: &SemanticValueType, found: &dyn Fn(&SemanticValueType) -> bool) -> bool {
    let inside = |value: &SemanticValueType| has_position(value, found);
    match &value.key {
        SemanticTypeKey::Function { parameter, result } => inside(parameter) || inside(result),
        SemanticTypeKey::Tuple(keys) => match &value.type_ref {
            TypedType::Tuple { elements } => elements.iter().zip(keys).any(|(type_ref, key)| {
                inside(&SemanticValueType {
                    type_ref: type_ref.clone(),
                    key: key.clone(),
                })
            }),
            _ => false,
        },
        SemanticTypeKey::Record(fields) => fields.values().any(inside),
        key => found(value) || arguments(key).is_some_and(|arguments| arguments.iter().any(inside)),
    }
}
