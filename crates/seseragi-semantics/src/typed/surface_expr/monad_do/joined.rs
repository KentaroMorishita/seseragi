//! The services and the failure of an Effect or Stream do block that has no
//! expected type. Each action needs its own services, so only all of them
//! together fix the monad (spec 5).
use seseragi_syntax::{ByteSpan, SurfaceDoItem, SurfaceExpr};
use std::collections::BTreeMap;

use super::super::pattern::{type_pattern, type_pattern_binding};
use super::super::{type_surface_expression, PureExpressionContext};
use super::{apply_constructor, monad_parts, partial, unfixed_as_hole, widens};
use crate::typed::service_conflict::{repeats_a_service, service_type_conflict, ServiceConflict};
use crate::typed::type_ref::{
    inferred_type_from_expr, is_prelude_never, normalize_requirement_merge,
    typed_type_contains_hole,
};
use crate::TypedType;

/// The part of a do block from its first action on.
pub(super) struct Actions<'a> {
    pub(super) items: &'a [SurfaceDoItem],
    pub(super) result: Option<&'a SurfaceExpr>,
    pub(super) origin: ByteSpan,
}

impl Actions<'_> {
    /// `first` is the constructor of the first action, as `Effect<R, E>`.
    /// `context` has the names the statements before it bind.
    pub(super) fn joined_constructor(
        &self,
        first: TypedType,
        context: &PureExpressionContext<'_>,
    ) -> (TypedType, Option<Box<ServiceConflict>>) {
        let context = context.without_expected();
        let actions = self.types(&first, &context);
        let conflict = self.service_conflict(&actions, &context);
        (join(first, actions), conflict)
    }

    /// The conflict in `constructor`, when inference joined it before.
    /// A do block is typed recursively, so this stays out of its frame.
    #[inline(never)]
    pub(super) fn known_conflict(
        &self,
        constructor: &TypedType,
        context: &PureExpressionContext<'_>,
    ) -> Option<Box<ServiceConflict>> {
        let (environment, _) = channels(constructor)?;
        if !widens(constructor) || !repeats_a_service(environment) {
            return None;
        }
        let context = context.without_expected();
        self.service_conflict(&self.types(constructor, &context), &context)
    }

    fn types(&self, first: &TypedType, context: &PureExpressionContext<'_>) -> Vec<TypedType> {
        if matches!(first, TypedType::Named { .. }) {
            crate::typed::effect_body::do_action_types(
                self.items,
                self.result,
                self.origin,
                context,
                context.resolution,
            )
        } else {
            self.stream_types(first, context)
        }
    }

    /// `types` has the type of each action, before the joined services fix it.
    fn service_conflict(
        &self,
        types: &[TypedType],
        context: &PureExpressionContext<'_>,
    ) -> Option<Box<ServiceConflict>> {
        let origins = self
            .items
            .iter()
            .filter_map(|item| match item {
                SurfaceDoItem::Expression { value, .. } | SurfaceDoItem::Bind { value, .. } => {
                    Some(value.span())
                }
                SurfaceDoItem::Let { .. } => None,
            })
            .chain(self.result.map(SurfaceExpr::span));
        let environments = origins
            .zip(types)
            .filter_map(|(origin, action)| Some((origin, environment(action)?)));
        service_type_conflict(environments, |_, service| {
            context.semantic_value_from_typed_type(&service.type_ref)
        })
    }

    fn stream_types(
        &self,
        first: &TypedType,
        base_context: &PureExpressionContext<'_>,
    ) -> Vec<TypedType> {
        let mut locals = BTreeMap::new();
        let mut inferred_callables = BTreeMap::new();
        let mut joined = first.clone();
        let mut types = Vec::new();
        for item in self.items {
            let context = base_context
                .with_locals(locals.clone())
                .with_inferred_callables(inferred_callables.clone());
            let value = match item {
                SurfaceDoItem::Expression { value, .. } | SurfaceDoItem::Bind { value, .. } => {
                    value
                }
                SurfaceDoItem::Let {
                    pattern,
                    type_ref,
                    value,
                    ..
                } => {
                    let binding = type_pattern_binding(
                        pattern,
                        type_ref.as_ref(),
                        value,
                        &context,
                        crate::typed::surface_expr::Reader::Let,
                        type_surface_expression,
                    );
                    inferred_callables.extend(binding.inferred_callable);
                    inferred_callables.extend(binding.component_callables);
                    locals.extend(binding.pattern.locals);
                    continue;
                }
            };
            let action = action_type(value, &joined, &context);
            if let (SurfaceDoItem::Bind { pattern, .. }, Some((_, payload))) =
                (item, monad_parts(&action))
            {
                let input =
                    context.semantic_value_from_typed_type(&unfixed_as_hole(payload, &context));
                locals.extend(type_pattern(pattern, &input, &context).locals);
            }
            joined = join(joined, vec![action.clone()]);
            types.push(action);
        }
        if let Some(result) = self.result {
            let context = base_context
                .with_locals(locals)
                .with_inferred_callables(inferred_callables);
            types.push(action_type(result, &joined, &context));
        }
        types
    }
}

/// An action such as `pure 1` has no type of its own until the monad is known.
fn action_type(
    value: &SurfaceExpr,
    joined: &TypedType,
    context: &PureExpressionContext<'_>,
) -> TypedType {
    let action = inferred_type_from_expr(&type_surface_expression(value, context).value);
    if monad_parts(&action).is_some() {
        return action;
    }
    let expected =
        context.semantic_value_from_typed_type(&apply_constructor(joined, TypedType::Hole));
    let context = context.with_expected(Some(expected));
    inferred_type_from_expr(&type_surface_expression(value, &context).value)
}

/// Joins the services of every action, and takes the first failure that is
/// not `Never`. An action of another monad, or with another failure, is left
/// for the caller to report against the joined type.
fn join(first: TypedType, actions: Vec<TypedType>) -> TypedType {
    let Some((mut environments, mut failure)) =
        channels(&first).map(|(environment, failure)| (vec![environment.clone()], failure.clone()))
    else {
        return first;
    };
    for action in actions {
        let Some((constructor, _)) = monad_parts(&action) else {
            continue;
        };
        let constructor = partial(&constructor);
        if !same_head(&first, &constructor) {
            continue;
        }
        let Some((environment, action_failure)) = channels(&constructor) else {
            continue;
        };
        if !typed_type_contains_hole(environment) && !environments.contains(environment) {
            environments.push(environment.clone());
        }
        if is_prelude_never(&failure) && !typed_type_contains_hole(action_failure) {
            failure = action_failure.clone();
        }
    }
    let arguments = vec![normalize_requirement_merge(environments), failure];
    match first {
        TypedType::Named { name, .. } => TypedType::Named { name, arguments },
        TypedType::ExternalNamed {
            name, canonical, ..
        } => TypedType::ExternalNamed {
            name,
            canonical,
            arguments,
        },
        other => other,
    }
}

/// The services that an `Effect<R, E, A>` or `Stream<R, E, A>` needs.
fn environment(action: &TypedType) -> Option<TypedType> {
    let (constructor, _) = monad_parts(action)?;
    channels(&constructor).map(|(environment, _)| environment.clone())
}

/// The services and the failure of `Effect<R, E>` or `Stream<R, E>`.
fn channels(constructor: &TypedType) -> Option<(&TypedType, &TypedType)> {
    match constructor {
        TypedType::Named { arguments, .. } | TypedType::ExternalNamed { arguments, .. } => {
            match arguments.as_slice() {
                [environment, failure] => Some((environment, failure)),
                _ => None,
            }
        }
        _ => None,
    }
}

fn same_head(left: &TypedType, right: &TypedType) -> bool {
    match (left, right) {
        (TypedType::Named { name: left, .. }, TypedType::Named { name: right, .. }) => {
            left == right
        }
        (
            TypedType::ExternalNamed {
                canonical: left, ..
            },
            TypedType::ExternalNamed {
                canonical: right, ..
            },
        ) => left == right,
        _ => false,
    }
}
