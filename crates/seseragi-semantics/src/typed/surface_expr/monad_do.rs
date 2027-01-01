mod joined;

use crate::{TypedConstraint, TypedExpr, TypedMonadDoStatement, TypedType};
use seseragi_syntax::{
    ByteSpan, SurfaceDoItem, SurfaceExpr, SurfaceLambdaParameter, SurfacePattern,
};

use super::do_binding::DoBindings;
use super::pattern::type_pattern;
use super::retyped::Reader;
use super::{
    type_surface_expression, PureExpressionContext, SemanticTypeKey, SurfaceExpressionAnalysis,
};
use crate::typed::pure_issues::{record_pattern_source, MonadDoIssue, PureCallIssue, TypeSource};
use crate::typed::service_conflict::ServiceConflict;
use crate::typed::type_ref::{inferred_type_from_expr, typed_type_contains_hole};

pub(super) fn type_monad_do(
    items: &[SurfaceDoItem],
    result: Option<&SurfaceExpr>,
    origin: ByteSpan,
    base_context: &PureExpressionContext<'_>,
) -> SurfaceExpressionAnalysis {
    if fixed_expectation(base_context).is_some() {
        return type_monad_do_with(items, result, origin, base_context, None);
    }
    if let Some(known) = &base_context.retyped {
        if known.holds(Reader::MonadDo, origin, base_context) {
            return known.analysis(Reader::MonadDo, origin, base_context);
        }
    }
    let mut context = base_context.without_expected();
    context.retyped.get_or_insert_default();
    let analysis = type_monad_do_with(items, result, origin, &context, None);
    if let Some(known) = &base_context.retyped {
        known.record(Reader::MonadDo, origin, base_context, &analysis);
    }
    analysis
}

/// Whether the first action of a do block without an expected type, or else
/// its final expression, is in a monad that `is_other` accepts. The action may
/// use the names of the `let` statements before it.
pub(crate) fn first_action_is_in(
    items: &[SurfaceDoItem],
    result: Option<&SurfaceExpr>,
    origin: ByteSpan,
    base_context: &PureExpressionContext<'_>,
    is_other: impl Fn(&TypedType) -> bool,
) -> bool {
    let base_context = base_context.without_expected().with_lexical_scope(origin);
    let mut locals = base_context.scoped_locals();
    let mut inferred_callables = base_context.scoped_callables();
    let mut first = result;
    for item in items {
        let (pattern, type_ref, value) = match item {
            SurfaceDoItem::Bind { value, .. } | SurfaceDoItem::Expression { value, .. } => {
                first = Some(value);
                break;
            }
            SurfaceDoItem::Let {
                pattern,
                type_ref,
                value,
                ..
            } => (pattern, type_ref, value),
        };
        let binding = super::pattern::type_pattern_binding(
            pattern,
            type_ref.as_ref(),
            value,
            &base_context.with_scope(&mut locals, &inferred_callables),
            Reader::Let,
            type_surface_expression,
        );
        inferred_callables.extend(
            binding
                .inferred_callable
                .into_iter()
                .chain(binding.component_callables),
        );
        locals.extend(binding.pattern.locals);
    }
    let Some(first) = first else {
        return false;
    };
    let context = base_context.with_scope(&mut locals, &inferred_callables);
    let actual = inferred_type_from_expr(&type_surface_expression(first, &context).value);
    is_other(&actual)
        && monad_parts(&actual).is_some_and(|(constructor, _)| {
            DoMonad::select(partial(&constructor), first.span(), &context).is_ok()
        })
}

/// The expected type, when it fixes the monad. An argument position such as
/// `st.run 5 (do { ... })` expects `StateT<Int, M, A>` before the call has
/// fixed `M`; the checker masks that slot to `_`. Such an expectation cannot
/// name the monad, so the first bind or the final expression does.
fn fixed_expectation<'c>(
    context: &'c PureExpressionContext<'_>,
) -> Option<&'c super::SemanticValueType> {
    context.expected().filter(|expected| {
        expected.type_ref != TypedType::Hole && !names_an_open_monad(&expected.type_ref)
    })
}

/// `bound_value` is the analysis of the first bind's value, when the caller
/// has typed it already.
fn type_monad_do_with(
    items: &[SurfaceDoItem],
    result: Option<&SurfaceExpr>,
    origin: ByteSpan,
    base_context: &PureExpressionContext<'_>,
    mut bound_value: Option<SurfaceExpressionAnalysis>,
) -> SurfaceExpressionAnalysis {
    // Spec 4.13: the expected type, the first bind, or the final expression
    // fixes the monad `M`.
    let expected = fixed_expectation(base_context).cloned();
    let mut monad = None;
    if let Some(expected) = &expected {
        match DoMonad::expected(&expected.type_ref, items, result, origin, base_context) {
            Ok(selected) => monad = Some(selected),
            Err(invalid) => return *invalid,
        }
    }

    let mut locals = base_context.scoped_locals();
    let mut inferred_callables = base_context.scoped_callables();
    let mut statements = Vec::new();
    let mut merged = SurfaceExpressionAnalysis::valid_with_semantic_type(
        hole(origin),
        expected
            .as_ref()
            .map(|expected| expected.key.clone())
            .unwrap_or(SemanticTypeKey::Invalid),
    );

    let bindings = DoBindings::new(items, result, base_context);
    for (index, item) in items.iter().enumerate() {
        let context = base_context
            .with_scope(&mut locals, &inferred_callables)
            .with_expected(match item {
                SurfaceDoItem::Let { .. } => None,
                // Intermediate actions share the constructor, but infer their
                // own payload.
                _ => monad.as_ref().map(|monad| monad.intermediate.clone()),
            });
        match item {
            SurfaceDoItem::Expression { value, .. } => {
                let analysis = type_surface_expression(value, &context);
                let actual = inferred_type_from_expr(&analysis.value);
                if monad.is_none() {
                    let actions = joined::Actions {
                        items: &items[index..],
                        result,
                        origin,
                    };
                    match DoMonad::infer(&actual, value.span(), &actions, &context) {
                        Ok(selected) => monad = Some(selected),
                        Err(invalid) => return without_monad(merged, analysis, invalid),
                    }
                }
                let monad = monad.as_ref().expect("the do monad was selected");
                if let Some(issue) =
                    monad_type_issue(value.span(), &monad.constructor, &analysis, &context)
                {
                    merged.monad_do_issue = merged.monad_do_issue.take().or(Some(issue));
                }
                statements.push(TypedMonadDoStatement::Expression {
                    value: analysis.value.clone(),
                });
                merged.merge_issues_from(analysis);
            }
            SurfaceDoItem::Bind {
                pattern,
                value,
                span,
            } => {
                let own = bound_value
                    .take()
                    .unwrap_or_else(|| type_surface_expression(value, &context));
                let bound = bindings.bound_value(
                    index,
                    (own, ()),
                    |analysis, ()| analysis.has_issues(),
                    |expected| {
                        let context = context.with_expected(Some(expected));
                        (type_surface_expression(value, &context), ())
                    },
                );
                let analysis = bound.analysis;
                let actual = inferred_type_from_expr(&analysis.value);
                if monad.is_none() {
                    let actions = joined::Actions {
                        items: &items[index..],
                        result,
                        origin,
                    };
                    match DoMonad::infer(&actual, value.span(), &actions, &context) {
                        Ok(selected) => monad = Some(selected),
                        Err(invalid) => return without_monad(merged, analysis, invalid),
                    }
                }
                let constructor = &monad
                    .as_ref()
                    .expect("the do monad was selected")
                    .constructor;
                let payload = monad_payload(constructor, &actual, &context);
                if payload.is_none() {
                    merged.monad_do_issue = merged.monad_do_issue.take().or_else(|| {
                        monad_type_issue(value.span(), constructor, &analysis, &context)
                    });
                }
                if let Some(payload) = payload {
                    // A value with errors of its own leaves nothing to compare.
                    let pattern_input = bound.payload.unwrap_or_else(|| {
                        let payload = if analysis.has_issues() {
                            unfixed_as_hole(payload, &context)
                        } else {
                            payload
                        };
                        base_context.semantic_value_from_typed_type(&payload)
                    });
                    let type_ref = pattern_input.type_ref.clone();
                    let mut pattern_analysis = type_pattern(pattern, &pattern_input, &context);
                    record_pattern_source(
                        &mut pattern_analysis.issues,
                        pattern.span(),
                        TypeSource::Value(value.span()),
                    );
                    // `1 <- Nothing`: a target cannot test a value whose type
                    // nothing fixes in a bind, and none ever arrives.
                    if type_ref == TypedType::Hole && can_fail(&pattern_analysis.typed) {
                        pattern_analysis.typed = crate::TypedPattern::Invalid {
                            origin: pattern.span(),
                        };
                    }
                    if pattern_analysis.is_refutable() {
                        merged.monad_do_issue = merged.monad_do_issue.take().or(Some(
                            MonadDoIssue::RefutableBindPattern {
                                pattern: pattern.span(),
                            },
                        ));
                    }
                    locals.extend(pattern_analysis.locals.clone());
                    merged.match_issues.extend(pattern_analysis.issues);
                    statements.push(TypedMonadDoStatement::Bind {
                        pattern: pattern_analysis.typed,
                        value: analysis.value.clone(),
                        origin: *span,
                    });
                }
                merged.merge_issues_from(analysis);
            }
            SurfaceDoItem::Let {
                pattern,
                type_ref,
                value,
                span,
            } => {
                let binding = super::pattern::type_pattern_binding(
                    pattern,
                    type_ref.as_ref(),
                    value,
                    &context,
                    Reader::Let,
                    type_surface_expression,
                );
                merged.pure_call_issue = merged.pure_call_issue.take().or(binding.mismatch);
                if binding.pattern.is_refutable() {
                    merged.monad_do_issue =
                        merged
                            .monad_do_issue
                            .take()
                            .or(Some(MonadDoIssue::RefutableBindPattern {
                                pattern: pattern.span(),
                            }));
                }
                for (symbol, callable) in binding
                    .inferred_callable
                    .iter()
                    .chain(&binding.component_callables)
                {
                    inferred_callables.insert(*symbol, callable.clone());
                }
                locals.extend(binding.pattern.locals.clone());
                merged.match_issues.extend(binding.pattern.issues);
                statements.push(TypedMonadDoStatement::PureLet {
                    type_parameters: binding
                        .inferred_callable
                        .as_ref()
                        .map(|(_, callable)| callable.type_parameters.clone())
                        .unwrap_or_else(|| binding.component_type_parameters.clone()),
                    constraints: binding
                        .inferred_callable
                        .as_ref()
                        .map(|(_, callable)| callable.constraints.clone())
                        .unwrap_or_default(),
                    constraint_identities: binding
                        .inferred_callable
                        .as_ref()
                        .map(|(_, callable)| callable.constraint_identities.clone())
                        .unwrap_or_default(),
                    pattern: binding.pattern.typed,
                    value: binding.expression.value.clone(),
                    origin: *span,
                });
                merged.merge_issues_from(binding.expression);
            }
        }
    }

    let Some(result) = result else {
        merged.monad_do_issue =
            merged
                .monad_do_issue
                .take()
                .or(Some(MonadDoIssue::MissingFinalExpression {
                    do_block: origin,
                }));
        return merged;
    };
    let result_context = base_context
        .with_scope(&mut locals, &inferred_callables)
        .with_expected(
            expected
                .clone()
                .or_else(|| monad.as_ref().map(|monad| monad.intermediate.clone())),
        );
    let result_analysis = type_surface_expression(result, &result_context);
    let result_type = inferred_type_from_expr(&result_analysis.value);
    if monad.is_none() {
        let actions = joined::Actions {
            items: &[],
            result: Some(result),
            origin,
        };
        match DoMonad::infer(&result_type, result.span(), &actions, &result_context) {
            Ok(selected) => monad = Some(selected),
            Err(invalid) => return without_monad(merged, result_analysis, invalid),
        }
    }
    let DoMonad {
        constructor,
        evidence,
        service_conflict,
        ..
    } = monad.expect("the do monad was selected");
    if let Some(issue) = monad_type_issue(
        result.span(),
        &constructor,
        &result_analysis,
        &result_context,
    ) {
        merged.monad_do_issue = merged.monad_do_issue.take().or(Some(issue));
    }
    // An action that does not match the joined services follows from the
    // conflict.
    if let Some(conflict) = service_conflict {
        merged.monad_do_issue = Some(MonadDoIssue::ServiceTypeConflict(conflict));
    }
    let (type_ref, key) = match expected {
        // `wt.listen (do { ...; pure 1 })` expects `WriterT<W, Maybe, _>`:
        // the call fixes the monad, and the final expression the payload.
        Some(expected) => {
            match open_payload_filled(&expected.type_ref, &result_type, &result_context) {
                Some(filled) => {
                    let key = base_context.semantic_value_from_typed_type(&filled).key;
                    (filled, key)
                }
                None => (expected.type_ref, expected.key),
            }
        }
        None => match monad_payload(&constructor, &result_type, &result_context) {
            // The final expression may need fewer services than the block.
            Some(payload) if widens(&constructor) => {
                let type_ref = apply_constructor(&constructor, payload);
                let key = base_context.semantic_value_from_typed_type(&type_ref).key;
                let key = with_payload_of(key, &result_analysis.semantic_type);
                (type_ref, key)
            }
            Some(_) => (result_type, result_analysis.semantic_type.clone()),
            // An action of another monad, which is an error, does not change
            // the monad of the block.
            None => {
                let type_ref = apply_constructor(&constructor, TypedType::Hole);
                let key = base_context.semantic_value_from_typed_type(&type_ref).key;
                (type_ref, key)
            }
        },
    };
    let result_value = result_analysis.value.clone();
    merged.merge_issues_from(result_analysis);
    merged.semantic_type = key;
    merged.value = TypedExpr::MonadDo {
        statements,
        result: Box::new(result_value),
        evidence,
        type_ref,
        origin,
    };
    merged
}

/// The monad a do block runs in, with its `Monad` evidence.
struct DoMonad {
    constructor: TypedType,
    evidence: crate::TypedCallEvidence,
    intermediate: super::SemanticValueType,
    /// A service that the actions need with different types. An annotation
    /// fixes each service, so there an action does not match it instead.
    service_conflict: Option<Box<ServiceConflict>>,
}

impl DoMonad {
    /// The monad that the expected type names. A do block is typed recursively,
    /// so this and its temporaries stay out of its frame.
    #[inline(never)]
    fn expected(
        expected: &TypedType,
        items: &[SurfaceDoItem],
        result: Option<&SurfaceExpr>,
        origin: ByteSpan,
        context: &PureExpressionContext<'_>,
    ) -> Result<Self, Box<SurfaceExpressionAnalysis>> {
        let Some((written, _)) = monad_parts(expected) else {
            return Err(Box::new(invalid_monad_do(
                origin,
                MonadDoIssue::ResultTypeNotMonadic {
                    expression: origin,
                    actual: expected.clone(),
                },
            )));
        };
        // `MaybeT<Effect<R, E, _>, A>` names the monad `MaybeT<Effect<R, E>>`;
        // later stages see the one partly applied spelling.
        let mut selected = Self::select(partial(&written), origin, context).map_err(Box::new)?;
        // The type that inference gave this block, as for the body of a
        // lambda, keeps the conflict of its actions.
        let actions = joined::Actions {
            items,
            result,
            origin,
        };
        selected.service_conflict = actions.known_conflict(&selected.constructor, context);
        Ok(selected)
    }

    /// Selects the monad from the type of the first action or of the final
    /// expression when the do block has no expected type.
    fn infer(
        actual: &TypedType,
        origin: ByteSpan,
        actions: &joined::Actions<'_>,
        context: &PureExpressionContext<'_>,
    ) -> Result<Self, SurfaceExpressionAnalysis> {
        let Some((constructor, _)) = monad_parts(actual) else {
            return Err(invalid_monad_do(
                origin,
                MonadDoIssue::ResultTypeNotMonadic {
                    expression: origin,
                    actual: actual.clone(),
                },
            ));
        };
        let mut constructor = partial(&constructor);
        // An Effect or Stream do block joins the services and failures of
        // all its actions, which one action cannot fix.
        let mut service_conflict = None;
        if widens(&constructor) {
            (constructor, service_conflict) = actions.joined_constructor(constructor, context);
        }
        let mut selected = Self::select(constructor, origin, context)?;
        selected.service_conflict = service_conflict;
        Ok(selected)
    }

    fn select(
        constructor: TypedType,
        origin: ByteSpan,
        context: &PureExpressionContext<'_>,
    ) -> Result<Self, SurfaceExpressionAnalysis> {
        let constraint = TypedConstraint {
            name: "Monad".to_owned(),
            arguments: vec![constructor.clone()],
        };
        let identity = context.trait_identity("Monad");
        let evidence = identity
            .as_ref()
            .and_then(|identity| {
                context
                    .select_call_evidence(&[constraint.clone()], &[Some(identity.clone())])
                    .ok()
            })
            .and_then(|mut evidence| (evidence.len() == 1).then(|| evidence.remove(0)));
        let Some(evidence) = evidence else {
            return Err(invalid_do(
                origin,
                PureCallIssue::MissingInstance {
                    scoped: context.scoped_evidence(),
                    callee: origin,
                    constraint,
                    unfixed_arguments: false,
                },
            ));
        };
        let intermediate = context
            .semantic_value_from_typed_type(&apply_constructor(&constructor, TypedType::Hole));
        Ok(Self {
            constructor,
            evidence,
            intermediate,
            service_conflict: None,
        })
    }
}

/// `value >>= \name -> body` where nothing fixes the payload of `value`, as in
/// `Nothing >>= \n -> Just (n + 1)`, types as `do { name <- value; body }`.
/// The lambda never runs, so its parameter takes the unfixed type there too,
/// and both forms give the same result.
pub(super) struct UnfixedFlatMap<'e> {
    value: &'e SurfaceExpr,
    function: &'e SurfaceExpr,
    parameter: &'e SurfaceLambdaParameter,
    body: &'e SurfaceExpr,
}

impl<'e> UnfixedFlatMap<'e> {
    /// `None` unless the right operand is a lambda without a parameter type.
    /// An annotation gives the parameter its type, and the body is checked
    /// against it as in any other call.
    pub(super) fn new(value: &'e SurfaceExpr, function: &'e SurfaceExpr) -> Option<Self> {
        let mut lambda = function;
        while let SurfaceExpr::Grouped { value, .. } = lambda {
            lambda = value;
        }
        match lambda {
            SurfaceExpr::Lambda {
                parameter, body, ..
            } if parameter.type_ref.is_none() => Some(Self {
                value,
                function,
                parameter,
                body,
            }),
            _ => None,
        }
    }

    pub(super) fn is_function(&self, operand: &SurfaceExpr) -> bool {
        std::ptr::eq(operand, self.function)
    }

    /// Whether `operand` is the value and `analysis` leaves its payload open.
    pub(super) fn is_unfixed_value(
        &self,
        operand: &SurfaceExpr,
        analysis: &SurfaceExpressionAnalysis,
        context: &PureExpressionContext<'_>,
    ) -> bool {
        std::ptr::eq(operand, self.value)
            && monad_parts(&inferred_type_from_expr(&analysis.value))
                .is_some_and(|(_, payload)| unfixed_as_hole(payload, context) == TypedType::Hole)
    }

    /// Types the `do` form with the analysis the value already has.
    pub(super) fn type_as_do(
        &self,
        value: SurfaceExpressionAnalysis,
        origin: ByteSpan,
        context: &PureExpressionContext<'_>,
    ) -> SurfaceExpressionAnalysis {
        let bind = SurfaceDoItem::Bind {
            pattern: SurfacePattern::Name {
                name: self.parameter.name.clone(),
                name_span: self.parameter.name_span,
                span: self.parameter.name_span,
            },
            value: self.value.clone(),
            span: self.value.span(),
        };
        type_monad_do_with(&[bind], Some(self.body), origin, context, Some(value))
    }
}

/// Stands in for an operand whose call is typed again in another form.
pub(super) fn untyped_operand(origin: ByteSpan) -> SurfaceExpressionAnalysis {
    SurfaceExpressionAnalysis::valid_with_semantic_type(hole(origin), SemanticTypeKey::Invalid)
}

/// Whether `pattern` has a part that some value does not match.
fn can_fail(pattern: &crate::TypedPattern) -> bool {
    match pattern {
        crate::TypedPattern::Binding { .. } | crate::TypedPattern::Wildcard { .. } => false,
        crate::TypedPattern::Tuple { elements, .. } => elements.iter().any(can_fail),
        crate::TypedPattern::Record { fields, .. } => {
            fields.iter().any(|field| can_fail(&field.pattern))
        }
        _ => true,
    }
}

fn monad_type_issue(
    origin: ByteSpan,
    constructor: &TypedType,
    action: &SurfaceExpressionAnalysis,
    context: &PureExpressionContext<'_>,
) -> Option<MonadDoIssue> {
    let actual = inferred_type_from_expr(&action.value);
    // Its own error already says why the action has no type.
    if actual == TypedType::Hole && action.has_issues() {
        return None;
    }
    monad_payload(constructor, &actual, context)
        .is_none()
        .then(|| MonadDoIssue::ConstructorMismatch {
            expression: origin,
            expected: apply_constructor(constructor, TypedType::Hole),
            actual,
        })
}

/// A type parameter of a constructor, such as the `A` of `Nothing`, names no
/// type here. Like the element of `[]`, it becomes a hole, so no backend
/// writes a type name that does not exist.
pub(super) fn unfixed_as_hole(
    type_ref: TypedType,
    context: &PureExpressionContext<'_>,
) -> TypedType {
    match type_ref {
        TypedType::Named { name, arguments }
            if arguments.is_empty()
                && crate::prelude::type_constructor_arity(&name).is_none()
                && context
                    .semantic_value_from_typed_type(&TypedType::Named {
                        name: name.clone(),
                        arguments: Vec::new(),
                    })
                    .key
                    == SemanticTypeKey::Other =>
        {
            TypedType::Hole
        }
        TypedType::Named { name, arguments } => TypedType::Named {
            name,
            arguments: arguments
                .into_iter()
                .map(|argument| unfixed_as_hole(argument, context))
                .collect(),
        },
        TypedType::Tuple { elements } => TypedType::Tuple {
            elements: elements
                .into_iter()
                .map(|element| unfixed_as_hole(element, context))
                .collect(),
        },
        TypedType::Record { mut fields, closed } => {
            for field in &mut fields {
                let type_ref = std::mem::replace(&mut field.type_ref, TypedType::Hole);
                field.type_ref = unfixed_as_hole(type_ref, context);
            }
            TypedType::Record { fields, closed }
        }
        other => other,
    }
}

fn monad_payload(
    constructor: &TypedType,
    applied: &TypedType,
    context: &PureExpressionContext<'_>,
) -> Option<TypedType> {
    let (actual_constructor, payload) = monad_parts(applied)?;
    // The same written constructor is the same monad, including one with a
    // `_` slot such as the `Effect<R, E, _>` inside `MaybeT`.
    if partial(constructor) == partial(&actual_constructor) {
        return Some(payload);
    }
    // An Effect or Stream that needs fewer services, or fails with Never,
    // runs in the do block's wider Effect; its success type is unchanged.
    let widened = widens(constructor)
        && crate::typed::semantic_types::semantic_values_are_compatible(
            &context
                .semantic_value_from_typed_type(&apply_constructor(constructor, payload.clone())),
            &context.semantic_value_from_typed_type(applied),
        );
    (widened
        || crate::typed::semantic_types::semantic_values_have_same_identity(
            &context.semantic_value_from_typed_type(constructor),
            &context.semantic_value_from_typed_type(&actual_constructor),
        ))
    .then_some(payload)
}

// A written `_` slot and an omitted last argument both leave a type
// constructor partly applied, as `Effect<R, E, _>` and `Effect<R, E>` do.
fn partial(type_ref: &TypedType) -> TypedType {
    let strip = |arguments: &[TypedType]| {
        let mut arguments = arguments.iter().map(partial).collect::<Vec<_>>();
        while matches!(arguments.last(), Some(TypedType::Hole)) {
            arguments.pop();
        }
        arguments
    };
    match type_ref {
        TypedType::Named { name, arguments } => TypedType::Named {
            name: name.clone(),
            arguments: strip(arguments),
        },
        TypedType::ExternalNamed {
            name,
            canonical,
            arguments,
        } => TypedType::ExternalNamed {
            name: name.clone(),
            canonical: canonical.clone(),
            arguments: strip(arguments),
        },
        other => other.clone(),
    }
}

// An expected type whose constructor has an unfixed argument, as the
// `StateT<Int, _, _>` of an argument the call has not fixed yet. A `_`
// nested inside an argument, as in `MaybeT<Effect<R, E, _>, A>`, is the
// written spelling of a partly applied base monad instead.
fn names_an_open_monad(expected: &TypedType) -> bool {
    let Some((constructor, _)) = monad_parts(expected) else {
        return false;
    };
    let arguments = match &constructor {
        TypedType::Named { arguments, .. } | TypedType::ExternalNamed { arguments, .. } => {
            arguments
        }
        _ => return false,
    };
    arguments
        .iter()
        .any(|argument| matches!(argument, TypedType::Hole))
}

// The expected type with its open payload replaced by the payload of the
// final expression, when that expression runs in the expected monad.
fn open_payload_filled(
    expected: &TypedType,
    result: &TypedType,
    context: &PureExpressionContext<'_>,
) -> Option<TypedType> {
    let (constructor, payload) = monad_parts(expected)?;
    if !typed_type_contains_hole(&payload) {
        return None;
    }
    let result_payload = monad_payload(&constructor, result, context)?;
    (!typed_type_contains_hole(&result_payload))
        .then(|| apply_constructor(&constructor, result_payload))
}

// Only Effect and Stream widen their services and a Never failure.
fn widens(constructor: &TypedType) -> bool {
    match constructor {
        TypedType::Named { name, arguments } => name == "Effect" && arguments.len() == 2,
        TypedType::ExternalNamed {
            canonical,
            arguments,
            ..
        } => {
            matches!(
                canonical.as_str(),
                "std/prelude::Effect" | "std/stream::Stream"
            ) && arguments.len() == 2
        }
        _ => false,
    }
}

fn monad_parts(type_ref: &TypedType) -> Option<(TypedType, TypedType)> {
    match type_ref {
        TypedType::Named { name, arguments } if !arguments.is_empty() => Some((
            TypedType::Named {
                name: name.clone(),
                arguments: arguments[..arguments.len() - 1].to_vec(),
            },
            arguments.last()?.clone(),
        )),
        TypedType::ExternalNamed {
            name,
            canonical,
            arguments,
        } if !arguments.is_empty() => Some((
            TypedType::ExternalNamed {
                name: name.clone(),
                canonical: canonical.clone(),
                arguments: arguments[..arguments.len() - 1].to_vec(),
            },
            arguments.last()?.clone(),
        )),
        _ => None,
    }
}

/// `key` with its payload taken from `result`, which knows which declaration a
/// type name in the payload means.
fn with_payload_of(mut key: SemanticTypeKey, result: &SemanticTypeKey) -> SemanticTypeKey {
    if let (
        SemanticTypeKey::NamedGeneric { arguments, .. }
        | SemanticTypeKey::ExternalNominal { arguments, .. },
        SemanticTypeKey::NamedGeneric {
            arguments: result, ..
        }
        | SemanticTypeKey::ExternalNominal {
            arguments: result, ..
        },
    ) = (&mut key, result)
    {
        if let (Some(payload), Some(result)) = (arguments.last_mut(), result.last()) {
            *payload = result.clone();
        }
    }
    key
}

fn apply_constructor(constructor: &TypedType, argument: TypedType) -> TypedType {
    match constructor {
        TypedType::Named { name, arguments } => {
            let mut applied = arguments.clone();
            applied.push(argument);
            TypedType::Named {
                name: name.clone(),
                arguments: applied,
            }
        }
        TypedType::ExternalNamed {
            name,
            canonical,
            arguments,
        } => {
            let mut applied = arguments.clone();
            applied.push(argument);
            TypedType::ExternalNamed {
                name: name.clone(),
                canonical: canonical.clone(),
                arguments: applied,
            }
        }
        _ => TypedType::Hole,
    }
}

/// The analysis of a do block whose monad `action` had to fix and did not.
/// `merged` has the errors of the statements before `action`, and `invalid`
/// says why there is no monad.
fn without_monad(
    mut merged: SurfaceExpressionAnalysis,
    mut action: SurfaceExpressionAnalysis,
    invalid: SurfaceExpressionAnalysis,
) -> SurfaceExpressionAnalysis {
    // `pure z` finds no `Applicative` only because the monad is open, which
    // `invalid` reports.
    let lacks_only_the_monad = matches!(
        &action.pure_call_issue,
        Some(PureCallIssue::MissingInstance {
            constraint,
            unfixed_arguments: true,
            ..
        }) if matches!(constraint.name.as_str(), "Functor" | "Applicative" | "Monad")
    );
    if lacks_only_the_monad {
        action.pure_call_issue = None;
    }
    merged.merge_issues_from(action);
    merged.merge_issues_from(invalid);
    merged.semantic_type = SemanticTypeKey::Invalid;
    merged
}

fn invalid_do(origin: ByteSpan, issue: PureCallIssue) -> SurfaceExpressionAnalysis {
    let mut analysis =
        SurfaceExpressionAnalysis::valid_with_semantic_type(hole(origin), SemanticTypeKey::Invalid);
    analysis.pure_call_issue = Some(issue);
    analysis
}

fn invalid_monad_do(origin: ByteSpan, issue: MonadDoIssue) -> SurfaceExpressionAnalysis {
    let mut analysis =
        SurfaceExpressionAnalysis::valid_with_semantic_type(hole(origin), SemanticTypeKey::Invalid);
    analysis.monad_do_issue = Some(issue);
    analysis
}

fn hole(origin: ByteSpan) -> TypedExpr {
    TypedExpr::Variable {
        callable_signature: None,
        name: String::new(),
        evidence: Vec::new(),
        type_ref: TypedType::Hole,
        origin,
    }
}
