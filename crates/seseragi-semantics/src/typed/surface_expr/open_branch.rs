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

use crate::typed::pure_issues::PureCallIssue;
use crate::typed::semantic_types::{is_standard_never_value, SemanticTypeKey, SemanticValueType};
use crate::typed::type_ref::{application_argument_type_from_expr, typed_type_contains_hole};
use crate::{SymbolKind, SymbolNamespace, TypedConstraint, TypedType};
use seseragi_syntax::{ByteSpan, SurfaceExpr};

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
    fixed_types(branch, siblings, context)
        .into_iter()
        .map(|expected| {
            // Nested branches reach the same expression at the same type again.
            let context = context.with_expected(Some(expected));
            type_body(surface, &context.with_shared_analyses())
        })
        .find(|retyped| {
            retyped.pure_call_issue.is_none() && retyped.semantic_type != SemanticTypeKey::Invalid
        })
}

/// How many siblings' types are completed from the others. Branches that agree
/// rarely need a second one; many different types belong to a wrong program.
const MOST_STARTING_TYPES: usize = 8;

/// The types that `siblings` give an expression whose own type is open, the
/// likeliest one first. Empty when the expression is not open.
pub(super) fn fixed_types<'a>(
    analysis: &SurfaceExpressionAnalysis,
    siblings: impl Iterator<Item = &'a SurfaceExpressionAnalysis> + 'a,
    context: &PureExpressionContext<'_>,
) -> Vec<SemanticValueType> {
    if !is_open(analysis, context) {
        return Vec::new();
    }
    let own = known_parts(checked_value(analysis), context);
    // A failed call still shows a part of the type, as `(["a"], none ())` does,
    // but a sibling without a problem comes first.
    let (checked, failed): (Vec<_>, Vec<_>) =
        siblings.partition(|sibling| sibling.pure_call_issue.is_none());
    // A `match` can have many arms, but they have few different types.
    let known = |siblings: Vec<&SurfaceExpressionAnalysis>| {
        distinct(siblings.into_iter().map(checked_value))
            .into_iter()
            .map(|value| known_parts(value, context))
    };
    let mut siblings = distinct(known(checked));
    let bases = siblings.len().min(MOST_STARTING_TYPES);
    siblings = distinct(siblings.into_iter().chain(known(failed)));
    // What is known of the expression itself decides first. Otherwise it has
    // the type that the siblings have together: `Effect<{}, String, Int>` for
    // `fail "f"` and `succeed 1`.
    let mut types = Vec::from_iter(filled_from(&own, &siblings, false, context));
    if is_untyped(analysis) {
        for (index, sibling) in siblings[..bases].iter().enumerate() {
            let others = [&siblings[..index], &siblings[index + 1..]].concat();
            types.extend(filled_from(sibling, &others, true, context));
            types.push(sibling.clone());
        }
    }
    // Siblings with an open part of their own still say the rest: `Just Nothing`
    // makes `Nothing` a `Maybe<Maybe<A>>`.
    types.push(
        siblings
            .iter()
            .fold(own.clone(), |own, sibling| fixed_by(&own, sibling, context)),
    );
    // Its own type says nothing new of a branch without a problem.
    types.retain(|value| is_untyped(analysis) || *value != own);
    types.retain(|value| {
        !typed_type_contains_hole(&value.type_ref) && context.expected() != Some(value)
    });
    // No branch may fix a parameter, such as the `B` of `Left 1`. The type that
    // leaves the fewest open still lets the branches agree.
    types.sort_by_key(|value| has_open_position(value, context));
    distinct(types)
}

/// Gives branches that differ only in what they leave open one type:
/// `q` of `[q]`, matched against `let c = [Nothing]`, and `Nothing`. `retype`
/// types one branch again with an expected type.
pub(super) fn share_open_type(
    branches: &mut [SurfaceExpressionAnalysis],
    context: &PureExpressionContext<'_>,
    mut retype: impl FnMut(usize, SemanticValueType) -> SurfaceExpressionAnalysis,
) {
    let values = branches.iter().map(checked_value).collect::<Vec<_>>();
    let mut bases = distinct(
        values
            .iter()
            .filter(|value| !is_standard_never_value(value))
            .cloned(),
    );
    if bases.len() < 2
        || branches.iter().any(SurfaceExpressionAnalysis::has_issues)
        || distinct(
            bases
                .iter()
                .map(|value| open_positions_as_holes(value, context)),
        )
        .len()
            > 1
    {
        return;
    }
    bases.truncate(MOST_STARTING_TYPES);
    for base in bases {
        let shared = values
            .iter()
            .enumerate()
            .map(|(index, value)| {
                if *value == base || is_standard_never_value(value) {
                    return Some(branches[index].clone());
                }
                let retyped = retype(index, base.clone());
                (!retyped.has_issues() && checked_value(&retyped) == base).then_some(retyped)
            })
            .collect::<Option<Vec<_>>>();
        if let Some(shared) = shared {
            branches.clone_from_slice(&shared);
            return;
        }
    }
}

/// The values without repeated ones, in the order in which they first appear.
fn distinct(values: impl IntoIterator<Item = SemanticValueType>) -> Vec<SemanticValueType> {
    let mut kept = Vec::new();
    for value in values {
        if !kept.contains(&value) {
            kept.push(value);
        }
    }
    kept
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

/// Whether a struct field value may leave a part of its type for the other
/// fields to fix. A value whose whole type is a type parameter in scope, such
/// as `y` of `y: B` inside `fn f<A, B>`, has that type even when a declaration
/// has a parameter of the same name: no constructor such as `Nothing` gives a
/// bare parameter.
pub(super) fn is_open_field_value(
    analysis: &SurfaceExpressionAnalysis,
    context: &PureExpressionContext<'_>,
) -> bool {
    let in_scope = !is_untyped(analysis)
        && matches!(
            &analysis.semantic_type,
            SemanticTypeKey::TypeParameter(parameter)
                if context
                    .lexical_type_parameters
                    .values()
                    .any(|bound| bound == parameter)
        );
    !in_scope && is_open(analysis, context)
}

/// Whether a part of a type may still be open, or is unknown.
pub(super) fn may_have_open_position(
    value: &SemanticValueType,
    context: &PureExpressionContext<'_>,
) -> bool {
    typed_type_contains_hole(&value.type_ref)
        || has_position(value, &|value| may_be_open(value, context))
}

/// Whether the check of an expression left its type or a part of it unknown.
fn is_untyped(analysis: &SurfaceExpressionAnalysis) -> bool {
    analysis.pure_call_issue.is_some()
        || typed_type_contains_hole(&application_argument_type_from_expr(&analysis.value))
}

/// `value` with keys for the known parts around a hole. The check of `[]`
/// gives no key to the whole `Array<_>`.
fn known_parts(
    mut value: SemanticValueType,
    context: &PureExpressionContext<'_>,
) -> SemanticValueType {
    if value.key == SemanticTypeKey::Invalid && value.type_ref != TypedType::Hole {
        value = context.semantic_value_from_typed_type(&value.type_ref);
    }
    fill_children(&value, &value, &|part, _| {
        known_parts(part.clone(), context)
    })
    .unwrap_or(value)
}

/// `value` with its open positions taken from `siblings`. `None` when they
/// change nothing. `join` also takes the positions that are `Never` from the
/// siblings, as the type of the whole `match` does.
pub(super) fn filled_from(
    value: &SemanticValueType,
    siblings: &[SemanticValueType],
    join: bool,
    context: &PureExpressionContext<'_>,
) -> Option<SemanticValueType> {
    let unknown = |value: &SemanticValueType| value.type_ref == TypedType::Hole;
    let may_be_open = |value: &SemanticValueType| unknown(value) || may_be_open(value, context);
    let open =
        |value: &SemanticValueType| may_be_open(value) || (join && is_standard_never_value(value));
    let mut filled = value.clone();
    // A sibling whose type only looks open, such as another `Nothing`, comes
    // after the ones whose type is certain.
    for sibling in siblings {
        filled = fill(&filled, sibling, &open, &may_be_open);
    }
    for sibling in siblings {
        filled = fill(&filled, sibling, &open, &|value| {
            unknown(value) || is_open_position(value, context)
        });
    }
    (filled != *value).then_some(filled)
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

/// `value` with each open position taken from `other` where `other` says
/// more there, even when that part is open in turn: `Maybe<A>` and
/// `Maybe<Maybe<A>>` give `Maybe<Maybe<A>>`.
pub(super) fn fixed_by(
    value: &SemanticValueType,
    other: &SemanticValueType,
    context: &PureExpressionContext<'_>,
) -> SemanticValueType {
    let open = |value: &SemanticValueType| {
        value.type_ref == TypedType::Hole
            || value.key == SemanticTypeKey::Invalid
            || is_open_position(value, context)
    };
    if open(value) {
        return if open(other) {
            value.clone()
        } else {
            other.clone()
        };
    }
    fill_children(value, other, &|value, other| {
        fixed_by(value, other, context)
    })
    .unwrap_or_else(|| value.clone())
}

/// `value` with a hole for each open position.
pub(super) fn open_positions_as_holes(
    value: &SemanticValueType,
    context: &PureExpressionContext<'_>,
) -> SemanticValueType {
    let hole = SemanticValueType {
        type_ref: TypedType::Hole,
        key: SemanticTypeKey::Invalid,
    };
    replace_open_positions(value, &hole, context)
}

fn replace_open_positions(
    value: &SemanticValueType,
    replacement: &SemanticValueType,
    context: &PureExpressionContext<'_>,
) -> SemanticValueType {
    if value.type_ref == TypedType::Hole || is_open_position(value, context) {
        return replacement.clone();
    }
    fill_children(value, value, &|value, _| {
        replace_open_positions(value, replacement, context)
    })
    .unwrap_or_else(|| value.clone())
}

/// `None` when the two types are not built alike.
pub(super) fn fill_children(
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
pub(super) fn is_open_position(
    value: &SemanticValueType,
    context: &PureExpressionContext<'_>,
) -> bool {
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

/// The issue for `constraint` without an instance. When only a type that a
/// value leaves open is in the way, as in `Nothing == Nothing`, no instance is
/// missing: that value needs a type.
#[inline(never)]
pub(crate) fn missing_instance_of(
    values: &[(ByteSpan, &SemanticValueType)],
    callee: ByteSpan,
    constraint: TypedConstraint,
    context: &PureExpressionContext<'_>,
) -> PureCallIssue {
    let undecided = values
        .iter()
        .find(|(_, value)| leaves_type_open(value, context))
        .filter(|_| needs_only_open_types(&constraint, context));
    if let Some((call, _)) = undecided {
        return PureCallIssue::AmbiguousTypeArguments { call: *call };
    }
    PureCallIssue::MissingInstance {
        scoped: context.scoped_evidence(),
        callee,
        constraint,
        unfixed_arguments: false,
    }
}

/// Also true for `y` after `y <- Nothing`, which has no type at all.
fn leaves_type_open(value: &SemanticValueType, context: &PureExpressionContext<'_>) -> bool {
    typed_type_contains_hole(&value.type_ref) || has_open_position(value, context)
}

/// Whether nothing but open types keeps `constraint` from an instance: it has
/// no other argument, or `Int` in their place gives one.
pub(super) fn needs_only_open_types(
    constraint: &TypedConstraint,
    context: &PureExpressionContext<'_>,
) -> bool {
    let arguments = constraint
        .arguments
        .iter()
        .map(|argument| context.semantic_value_from_typed_type(argument))
        .collect::<Vec<_>>();
    if arguments
        .iter()
        .all(|value| value.type_ref == TypedType::Hole || is_open_position(value, context))
    {
        return true;
    }
    let int = SemanticValueType {
        type_ref: TypedType::Named {
            name: "Int".to_owned(),
            arguments: Vec::new(),
        },
        key: SemanticTypeKey::Other,
    };
    let filled = TypedConstraint {
        name: constraint.name.clone(),
        arguments: arguments
            .iter()
            .map(|value| replace_open_positions(value, &int, context).type_ref)
            .collect(),
    };
    filled != *constraint
        && crate::typed::call_evidence::select_function_call_evidence(
            &[filled],
            &[context.trait_identity(&constraint.name)],
            context.resolution,
            &context.evidence_parameters,
        )
        .is_ok()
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
                    && context.resolution.resolved().symbols_spelled(name).any(|symbol| symbol.kind == SymbolKind::TypeParameter
                            && context.semantic_types().declares_parameter(symbol.id))
        )
}

/// A module that never writes `Ordering` has no symbol for it, although
/// `compare 1 2` has that type.
fn names_declared_type(name: &str, context: &PureExpressionContext<'_>) -> bool {
    crate::prelude::type_constructor_arity(name).is_some()
        || context
            .resolution
            .resolved()
            .symbols_spelled(&name)
            .any(|symbol| {
                symbol.namespace == SymbolNamespace::Type
                    && symbol.kind != SymbolKind::TypeParameter
            })
}

/// Whether the type has an open position, or one that has no key.
pub(super) fn has_open_position(
    value: &SemanticValueType,
    context: &PureExpressionContext<'_>,
) -> bool {
    has_position(value, &|value| {
        value.key == SemanticTypeKey::Invalid || is_open_position(value, context)
    })
}

/// The names of the open positions in the type.
pub(super) fn open_names(
    value: &SemanticValueType,
    context: &PureExpressionContext<'_>,
) -> std::collections::BTreeSet<String> {
    let names = std::cell::RefCell::new(std::collections::BTreeSet::new());
    has_position(value, &|value| {
        if let (true, TypedType::Named { name, .. }) =
            (is_open_position(value, context), &value.type_ref)
        {
            names.borrow_mut().insert(name.clone());
        }
        false
    });
    names.into_inner()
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
