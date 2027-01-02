//! Local constraint inference for lambda initializers, applications and Effect
//! binds. Inference variables live only in this pass; the ordinary checker
//! validates inferred types and selects required dictionaries.
mod do_block;

pub(super) use do_block::{infer_do_bindings, InferredBindings};

use super::PureExpressionContext;
use crate::typed::functions::{
    is_effect_or_stream, substitute_type_parameters, TopLevelPureFunction,
};
use crate::typed::semantic_types::{
    semantic_values_have_same_identity, SemanticTypeKey, SemanticValueType,
};
use crate::typed::type_ref::{
    application_argument_type_from_expr, is_prelude_never, typed_type_contains_hole,
};
use crate::{SymbolId, TypedConstraint, TypedRecordField, TypedType};
use seseragi_syntax::{
    SurfaceBlockItem, SurfaceExpr, SurfacePattern, SurfaceRecordItem, TypeParameter,
};
use std::collections::{BTreeMap, BTreeSet};

// A standard export leaves a prelude trait's identity implicit. A let that
// aliases or generalizes it declares its own dictionary parameters, so it
// names the prelude trait explicitly, as a written constraint does.
fn canonical_identities(
    constraints: &[TypedConstraint],
    identities: &[Option<String>],
) -> Vec<Option<String>> {
    constraints
        .iter()
        .enumerate()
        .map(|(index, constraint)| {
            identities.get(index).cloned().flatten().or_else(|| {
                crate::prelude::trait_by_name(&constraint.name)
                    .map(|_| format!("std/prelude::{}", constraint.name))
            })
        })
        .collect()
}

#[derive(Clone)]
struct Scheme {
    value: TypedType,
    quantified: BTreeSet<String>,
    constraints: Vec<(TypedConstraint, Option<String>)>,
}
#[derive(Clone)]
pub(crate) struct InferredLambda {
    pub(crate) value: TypedType,
    arity: usize,
    method_value_factory: bool,
    pub(crate) parameters: Vec<TypeParameter>,
    pub(crate) constraints: Vec<TypedConstraint>,
    pub(crate) identities: Vec<Option<String>>,
}
impl InferredLambda {
    pub(super) fn is_method_value_factory(&self) -> bool {
        self.method_value_factory
    }
    pub(crate) fn callable(
        &self,
        symbol: String,
        context: &PureExpressionContext<'_>,
    ) -> TopLevelPureFunction {
        let mut result = self.value.clone();
        let mut parameters = Vec::new();
        for _ in 0..self.arity {
            let TypedType::Function {
                parameter,
                result: next,
            } = result
            else {
                break;
            };
            parameters.push(*parameter);
            result = *next;
        }
        TopLevelPureFunction {
            symbol,
            trait_identity: None,
            trait_method: None,
            type_parameters: self.parameters.clone(),
            constraints: self.constraints.clone(),
            constraint_identities: self.identities.clone(),
            semantic_parameters: parameters
                .iter()
                .map(|value| self.semantic_value(value, context).key)
                .collect(),
            parameters,
            semantic_result: self.semantic_value(&result, context).key,
            result,
        }
    }

    /// The scheme of one name a destructuring `let` binds, such as `p` in
    /// `let (p, _) = (Nothing, 1)`: the part of the value's type that the
    /// name receives, over the parameters that part mentions. Only a plain
    /// value scheme splits this way; dictionaries and parameters belong to
    /// the whole initializer.
    pub(crate) fn component(&self, value: &TypedType) -> Option<Self> {
        if self.arity != 0 || self.method_value_factory || !self.constraints.is_empty() {
            return None;
        }
        let parameters = self
            .parameters
            .iter()
            .filter(|parameter| mentions_named(value, &parameter.name))
            .cloned()
            .collect::<Vec<_>>();
        (!parameters.is_empty()).then(|| Self {
            value: value.clone(),
            arity: 0,
            method_value_factory: false,
            parameters,
            constraints: Vec::new(),
            identities: Vec::new(),
        })
    }

    pub(super) fn semantic_value(
        &self,
        type_ref: &TypedType,
        context: &PureExpressionContext<'_>,
    ) -> SemanticValueType {
        let mut value = context.semantic_value_from_typed_type(type_ref);
        value.key = match type_ref {
            TypedType::Named { name, arguments }
                if arguments.is_empty()
                    && self
                        .parameters
                        .iter()
                        .any(|parameter| parameter.name == *name) =>
            {
                SemanticTypeKey::SchemeParameter(name.clone())
            }
            TypedType::Tuple { elements } => SemanticTypeKey::Tuple(
                elements
                    .iter()
                    .map(|element| self.semantic_value(element, context).key)
                    .collect(),
            ),
            TypedType::Record { fields, .. } => SemanticTypeKey::Record(
                fields
                    .iter()
                    .map(|field| {
                        (
                            field.name.clone(),
                            self.semantic_value(&field.type_ref, context),
                        )
                    })
                    .collect(),
            ),
            TypedType::Function { parameter, result } => SemanticTypeKey::Function {
                parameter: Box::new(self.semantic_value(parameter, context)),
                result: Box::new(self.semantic_value(result, context)),
            },
            TypedType::Named { arguments, .. } | TypedType::ExternalNamed { arguments, .. } => {
                let arguments = arguments
                    .iter()
                    .map(|argument| self.semantic_value(argument, context))
                    .collect::<Vec<_>>();
                match value.key {
                    SemanticTypeKey::Adt { owner, .. } => SemanticTypeKey::Adt { owner, arguments },
                    SemanticTypeKey::Struct { owner, .. } => {
                        SemanticTypeKey::Struct { owner, arguments }
                    }
                    SemanticTypeKey::ExternalNominal { canonical, .. } => {
                        SemanticTypeKey::ExternalNominal {
                            canonical,
                            arguments,
                        }
                    }
                    SemanticTypeKey::NamedGeneric { name, .. } => {
                        SemanticTypeKey::NamedGeneric { name, arguments }
                    }
                    key => key,
                }
            }
            _ => value.key,
        };
        value
    }
}
pub(crate) fn infer(
    expression: &SurfaceExpr,
    context: &PureExpressionContext<'_>,
) -> Option<InferredLambda> {
    let mut ungrouped = expression;
    while let SurfaceExpr::Grouped { value, .. } = ungrouped {
        ungrouped = value;
    }
    // `(<)` or `(+)` generalizes as `\left right -> left < right` does.
    let operator_reference = match ungrouped {
        SurfaceExpr::Name {
            name,
            type_arguments: None,
            span,
        } => seseragi_syntax::standard_operator(name)
            .filter(|_| context.operator_target(*span).is_some()),
        _ => None,
    };
    // `row.first` reads a field; `list.map` or `Option.None` names a value.
    let field_read = matches!(
        ungrouped,
        SurfaceExpr::Member {
            span,
            type_arguments: None,
            ..
        } if context.target(*span).is_none() && context.operator_target(*span).is_none()
    );
    if operator_reference.is_none() && !matches!(ungrouped, SurfaceExpr::Lambda { .. }) {
        if !field_read
            && matches!(
                ungrouped,
                SurfaceExpr::Name {
                    type_arguments: None,
                    ..
                } | SurfaceExpr::Member {
                    type_arguments: None,
                    ..
                }
            )
        {
            let mut signature = context
                .target(ungrouped.span())
                .or_else(|| context.operator_target(ungrouped.span()))
                .and_then(|target| context.callable_value(target))?;
            if !signature.type_parameters.is_empty() || !signature.constraints.is_empty() {
                if context.is_recursive_member(ungrouped.span()) {
                    signature.type_parameters.clear();
                }
                let method_value_factory =
                    super::application::method_value_scheme(&signature, context)
                        || super::application::method_factory_alias(&signature, context);
                // A binder spelled like a type of the module, such as the
                // `A` of `Nothing: Maybe<A>` beside a declared `type A`,
                // would be read as that type.
                let shadows_module_type = signature.type_parameters.iter().any(|parameter| {
                    context
                        .resolution
                        .resolved()
                        .symbols_spelled(&parameter.name)
                        .any(|symbol| {
                            symbol.namespace == crate::SymbolNamespace::Type
                                && symbol.kind != crate::SymbolKind::TypeParameter
                        })
                });
                if method_value_factory || shadows_module_type {
                    // These binders belong to the let scheme, not to a
                    // same-spelled outer function parameter or module type.
                    // Instantiate only declaration variables before
                    // introducing the new frame.
                    let substitutions = signature
                        .type_parameters
                        .iter_mut()
                        .enumerate()
                        .map(|(index, parameter)| {
                            let old = parameter.name.clone();
                            let mut name = format!("Let{}T{index}", expression.span().start);
                            while context
                                .resolution
                                .resolved()
                                .symbols_spelled(&name)
                                .next()
                                .is_some()
                            {
                                name.push('_');
                            }
                            parameter.name = name.clone();
                            (old, named(&name))
                        })
                        .collect();
                    signature.parameters = signature
                        .parameters
                        .iter()
                        .map(|ty| substitute_type_parameters(ty, &substitutions))
                        .collect();
                    signature.result =
                        substitute_type_parameters(&signature.result, &substitutions);
                    for constraint in &mut signature.constraints {
                        constraint.arguments = constraint
                            .arguments
                            .iter()
                            .map(|ty| substitute_type_parameters(ty, &substitutions))
                            .collect();
                    }
                }
                return Some(InferredLambda {
                    method_value_factory,
                    value: signature
                        .parameters
                        .iter()
                        .rev()
                        .fold(signature.result.clone(), |result, parameter| {
                            function(parameter.clone(), result)
                        }),
                    // A method alias introduces dictionaries and returns the
                    // actual selected method. Its source stages are that
                    // method's stages, not an eta expansion of the trait.
                    arity: if method_value_factory {
                        0
                    } else {
                        signature.parameters.len()
                    },
                    identities: canonical_identities(
                        &signature.constraints,
                        &signature.constraint_identities,
                    ),
                    parameters: signature.type_parameters,
                    constraints: signature.constraints,
                });
            }
            return None;
        }
        // A tuple or record of such values, such as `(Nothing, 1)` or
        // `{ first: Nothing }`, follows the same rule; a destructuring `let`
        // splits its scheme by name. So does any expression that gives such a
        // value, such as `Cell { v: Nothing }` or `if b then Nothing else x`:
        // spec 2.5 has no value restriction. So does a field read of a record,
        // `row.first`: where a type is expected, the checker instantiates
        // the receiver's scheme from the field's expected type.
        if !field_read
            && !matches!(
                ungrouped,
                SurfaceExpr::Application { .. }
                    | SurfaceExpr::Tuple { .. }
                    | SurfaceExpr::Record { .. }
            )
            && !may_give_open_value(ungrouped)
        {
            return None;
        }
    }
    // A pure application whose result keeps an undecided type, such as
    // `wrap Nothing` or `keep none` (a function), generalizes as `Nothing`
    // itself does. It qualifies only when each open type is a value's own and
    // the scheme needs no dictionaries: constraints would turn the value into
    // a function of its dictionaries. A call that leaves its own type
    // argument open, such as `fail "no"` or `pick 1`, stays the checker's
    // ambiguous call (#1649).
    let application =
        operator_reference.is_none() && !matches!(ungrouped, SurfaceExpr::Lambda { .. });
    let mut arity = 0;
    let mut body = ungrouped;
    loop {
        match body {
            SurfaceExpr::Lambda { body: inner, .. } => {
                arity += 1;
                body = inner;
            }
            SurfaceExpr::Grouped { value, .. } => body = value,
            _ => break,
        }
    }
    let mut inference = Inference {
        prefix: expression.span().start,
        next: 0,
        substitutions: BTreeMap::new(),
        obligations: Vec::new(),
        context,
        open_field_receivers: false,
        value_variables: BTreeSet::new(),
        skips_unknown: false,
        widens_effects: false,
        narrower_records: Vec::new(),
        element_types: BTreeMap::new(),
    };
    let environment = inference_environment(context, [expression]);
    let value = match operator_reference {
        Some(operator) => {
            arity = 2;
            let left = inference.fresh();
            let right = inference.fresh();
            let result = inference.standard_binary(operator, left.clone(), right.clone())?;
            function(left, function(right, result))
        }
        None => {
            let unsolved = application.then(|| inference.clone());
            match (inference.expression(expression, &environment), unsolved) {
                (Some(value), _) => value,
                // The solver does not read every expression, such as a block
                // with a destructuring `let`.
                (None, Some(unsolved)) => {
                    inference = unsolved;
                    inference.closed_expression(expression, &environment)?
                }
                (None, None) => return None,
            }
        }
    };
    inference.solve_outputs()?;
    let value = inference.resolve(&value);
    let mut quantified = inference.generalize(&value, &environment);
    let mut constraints = Vec::new();
    let mut identities = Vec::new();
    for (constraint, identity) in &inference.obligations {
        let constraint = TypedConstraint {
            name: constraint.name.clone(),
            arguments: constraint
                .arguments
                .iter()
                .map(|value| inference.resolve(value))
                .collect(),
        };
        let selected = context.select_call_evidence(
            std::slice::from_ref(&constraint),
            std::slice::from_ref(identity),
        );
        // Concrete dictionaries stay concrete. Captured evidence becomes a
        // monomorphic scheme obligation; only environment-free variables are
        // quantified. This also keeps nested dictionary indexes unambiguous.
        if selected.as_ref().is_ok_and(|evidence| {
            evidence.iter().all(|item| {
                !matches!(
                    item.evidence,
                    crate::TypedInstanceEvidence::Parameter { .. }
                )
            })
        }) {
            continue;
        }
        let free = constraint
            .arguments
            .iter()
            .flat_map(|value| inference.generalize(value, &environment))
            .collect::<BTreeSet<_>>();
        if selected.is_err() && free.is_empty() {
            return None;
        }
        quantified.extend(free);
        if !constraints
            .iter()
            .zip(&identities)
            .any(|(existing, existing_identity)| {
                existing == &constraint && existing_identity == identity
            })
        {
            constraints.push(constraint);
            identities.push(identity.clone());
        }
    }
    if application
        && (quantified.is_empty()
            || !constraints.is_empty()
            || !quantified
                .iter()
                .all(|variable| inference.is_value_variable(variable)))
    {
        return None;
    }
    let substitutions = quantified
        .iter()
        .enumerate()
        .map(|(index, variable)| {
            let mut name = format!("Let{}T{}", expression.span().start, index);
            while context
                .resolution
                .resolved()
                .symbols_spelled(&name)
                .next()
                .is_some()
            {
                name.push('_');
            }
            (variable.clone(), named(&name))
        })
        .collect::<BTreeMap<_, _>>();
    Some(InferredLambda {
        arity,
        method_value_factory: false,
        constraints: constraints
            .into_iter()
            .map(|constraint| TypedConstraint {
                name: constraint.name,
                arguments: constraint
                    .arguments
                    .iter()
                    .map(|value| substitute_type_parameters(value, &substitutions))
                    .collect(),
            })
            .collect(),
        identities,
        value: substitute_type_parameters(&value, &substitutions),
        // A variable the value applies, the `F` of `F<A>` in
        // `\f -> \x -> map f x`, is a type constructor. A call decides it
        // from the argument's constructor (`Maybe` of `Maybe<Int>`).
        parameters: substitutions
            .iter()
            .map(|(variable, parameter)| match parameter {
                TypedType::Named { name, .. } => match applied_arity(&value, variable) {
                    0 => TypeParameter::value(name.clone()),
                    arity => TypeParameter::constructor(name.clone(), arity),
                },
                _ => unreachable!(),
            })
            .collect(),
    })
}
/// The solved argument types and, when fully solved, the call's result.
pub(super) struct InferredCall {
    pub(super) arguments: Vec<Option<SemanticValueType>>,
    pub(super) result: Option<SemanticValueType>,
}

/// Solve all argument equations together before the bidirectional checker
/// commits to a callback expectation. These variables are never generalized:
/// lambda parameters and captured values remain monomorphic, while each named
/// scheme reference receives its own fresh instantiation.
pub(super) fn infer_call_arguments(
    signature: &TopLevelPureFunction,
    arguments: &[&SurfaceExpr],
    expected: Option<&crate::typed::semantic_types::SemanticValueType>,
    context: &PureExpressionContext<'_>,
) -> Option<InferredCall> {
    if !arguments.iter().any(|argument| {
        let mut argument = *argument;
        while let SurfaceExpr::Grouped { value, .. } = argument {
            argument = value;
        }
        // Collection siblings share inference variables too: an empty inner
        // literal needs the type learned from later siblings before the
        // ordinary checker commits to its left-to-right expectations.
        matches!(
            argument,
            SurfaceExpr::Lambda { .. }
                | SurfaceExpr::Array { .. }
                | SurfaceExpr::List { .. }
                | SurfaceExpr::Record { .. }
        ) || context
            .target(argument.span())
            .or_else(|| context.operator_target(argument.span()))
            .and_then(|target| context.callable_value(target))
            .is_some_and(|callable| !callable.type_parameters.is_empty())
    }) {
        return None;
    }
    let environment = inference_environment(context, arguments.iter().copied());
    let mut inference = Inference {
        prefix: arguments.first()?.span().start,
        next: 0,
        substitutions: BTreeMap::new(),
        obligations: Vec::new(),
        context,
        open_field_receivers: true,
        value_variables: BTreeSet::new(),
        skips_unknown: false,
        widens_effects: false,
        narrower_records: Vec::new(),
        element_types: BTreeMap::new(),
    };
    let mut result = inference.signature(signature, None);
    let mut inferred = Vec::new();
    let mut parameters = Vec::new();
    for argument in arguments {
        let actual = inference.expression(argument, &environment)?;
        let next = inference.fresh();
        inference.unify(&result, &function(actual.clone(), next.clone()))?;
        if let TypedType::Function { parameter, .. } = inference.resolve(&result) {
            inference.relate_elements(&parameter, argument);
            parameters.push(*parameter);
        }
        inferred.push(actual);
        result = next;
    }
    if let Some(expected) =
        expected.filter(|expected| !typed_type_contains_hole(&expected.type_ref))
    {
        inference.unify(&result, &expected.type_ref)?;
    }
    inference.solve_outputs()?;
    // In `second { y: 1 } (second { y: 2 } rows)`, the variable of the literals
    // holds `{ y: Int }` even where `rows` has `{ x?: String, y: Int }` items.
    let narrower = std::mem::take(&mut inference.narrower_records)
        .iter()
        .map(|record| inference.resolve(record))
        .collect::<Vec<_>>();
    let solved = |value: &TypedType| {
        let value = inference.resolve(value);
        (!mentions_inference_variable(&value) && !typed_type_contains_hole(&value))
            .then(|| context.semantic_value_from_typed_type(&value))
    };
    Some(InferredCall {
        arguments: inferred
            .iter()
            .zip(arguments)
            .enumerate()
            .map(|(index, (value, argument))| {
                let declared = super::declared_type::argument(signature, index, None)
                    .unwrap_or(TypedType::Hole);
                let is_whole = |solved: &SemanticValueType| {
                    !narrower
                        .iter()
                        .any(|record| mentions_undeclared(&solved.type_ref, &declared, record))
                };
                let value = solved(value)?;
                // A literal has its own type, whatever it meets.
                let is_record = matches!(
                    super::application::ungrouped(argument),
                    SurfaceExpr::Record { .. }
                );
                // The arguments may decide the type parameters even where the
                // type of a literal does not show an optional field.
                if settles_optional_field(&value.type_ref, &declared) {
                    let whole = solved(parameters.get(index)?).filter(is_whole);
                    return whole.or_else(|| is_record.then_some(value));
                }
                (is_record || is_whole(&value)).then_some(value)
            })
            .collect(),
        result: solved(&result),
    })
}

/// For each argument that is an `effects.fail error`, or a call around one, the
/// type it succeeds with when the rest of the call decides that: `Int` for the
/// `fail "f"` of `effects.recover (\_ -> succeed 1) (effects.fail "f")`. Such an
/// argument says nothing about that type itself, and an Effect body would give
/// it `Never`. `solved` holds the arguments whose whole type is known already.
pub(super) fn infer_failure_successes(
    signature: &TopLevelPureFunction,
    arguments: &[&SurfaceExpr],
    solved: &[Option<SemanticValueType>],
    expected: Option<&SemanticValueType>,
    context: &PureExpressionContext<'_>,
) -> Vec<Option<TypedType>> {
    let open = arguments
        .iter()
        .enumerate()
        .map(|(index, argument)| {
            !matches!(solved.get(index), Some(Some(_))) && ends_in_effect_failure(argument, context)
        })
        .collect::<Vec<_>>();
    let mut successes = vec![None; arguments.len()];
    let Some(first) = arguments.first().filter(|_| open.contains(&true)) else {
        return successes;
    };
    let environment = inference_environment(context, arguments.iter().copied());
    let mut inference = Inference {
        prefix: first.span().start,
        next: 0,
        substitutions: BTreeMap::new(),
        obligations: Vec::new(),
        context,
        open_field_receivers: true,
        value_variables: BTreeSet::new(),
        skips_unknown: false,
        widens_effects: true,
        narrower_records: Vec::new(),
        element_types: BTreeMap::new(),
    };
    let callee = inference.signature(signature, None);
    let expected = expected.map(|expected| inference.holes_as_variables(&expected.type_ref));
    let Some(parameters) = inference.call(callee, arguments, expected.as_ref(), &environment)
    else {
        return successes;
    };
    if inference.solve_outputs().is_none() {
        return successes;
    }
    for ((success, parameter), _) in successes
        .iter_mut()
        .zip(&parameters)
        .zip(open)
        .filter(|(_, open)| *open)
    {
        *success = crate::typed::type_ref::effect_from_value_type(&inference.resolve(parameter))
            .map(|effect| effect.success)
            .filter(|success| {
                !mentions_inference_variable(success) && !typed_type_contains_hole(success)
            });
    }
    successes
}

/// Whether `expression` is `effects.fail error`, or a call with an argument
/// that is one, as `effects.fail "f" |> effects.mapError show`.
fn ends_in_effect_failure(expression: &SurfaceExpr, context: &PureExpressionContext<'_>) -> bool {
    match expression {
        SurfaceExpr::Grouped { value, .. } => ends_in_effect_failure(value, context),
        SurfaceExpr::Application { .. } => {
            crate::typed::effect_body::is_effect_failure(expression, context.resolution)
                || super::application::flatten_application(expression)
                    .1
                    .into_iter()
                    .any(|argument| ends_in_effect_failure(argument, context))
        }
        _ => false,
    }
}

/// Whether `pattern` binds a name inside it, as `reason` in `Broken reason`,
/// whose type only the scrutinee's type decides. A bare name such as `x`
/// takes the scrutinee's type itself.
fn binds_inside(pattern: &SurfacePattern) -> bool {
    !matches!(pattern, SurfacePattern::Name { .. }) && !pattern.bindings().is_empty()
}

fn holds_lambda(expression: &SurfaceExpr) -> bool {
    match expression {
        SurfaceExpr::Lambda { .. } => true,
        SurfaceExpr::Grouped { value, .. } => holds_lambda(value),
        SurfaceExpr::Application {
            function, argument, ..
        } => holds_lambda(function) || holds_lambda(argument),
        _ => false,
    }
}

/// The type of an expression that nothing around it fixes, when the
/// expression alone decides all of it. The ordinary checker still validates
/// the expression against it.
pub(crate) fn infer_closed_type(
    value: &SurfaceExpr,
    context: &PureExpressionContext<'_>,
) -> Option<SemanticValueType> {
    let environment = inference_environment(context, [value]);
    let mut inference = Inference {
        prefix: value.span().start,
        next: 0,
        substitutions: BTreeMap::new(),
        obligations: Vec::new(),
        context,
        open_field_receivers: false,
        value_variables: BTreeSet::new(),
        skips_unknown: false,
        widens_effects: false,
        narrower_records: Vec::new(),
        element_types: BTreeMap::new(),
    };
    let inferred = inference.expression(value, &environment)?;
    inference.solve_outputs()?;
    let value = inference.resolve(&inferred);
    (variables(&value).is_empty() && !typed_type_contains_hole(&value))
        .then(|| context.semantic_value_from_typed_type(&value))
}

/// Refine an absent/partial branch expectation without generalizing locals.
/// The ordinary checker still validates both branches and their identities.
pub(super) fn infer_branch_result(
    then_branch: &SurfaceExpr,
    else_branch: &SurfaceExpr,
    context: &PureExpressionContext<'_>,
) -> Option<SemanticValueType> {
    let environment = inference_environment(context, [then_branch, else_branch]);
    let mut inference = Inference {
        prefix: then_branch.span().start,
        next: 0,
        substitutions: BTreeMap::new(),
        obligations: Vec::new(),
        context,
        open_field_receivers: false,
        value_variables: BTreeSet::new(),
        skips_unknown: false,
        widens_effects: false,
        narrower_records: Vec::new(),
        element_types: BTreeMap::new(),
    };
    let yes = inference.expression(then_branch, &environment)?;
    let no = inference.expression(else_branch, &environment)?;
    inference.unify(&yes, &no)?;
    inference.solve_outputs()?;
    let value = inference.resolve(&yes);
    (variables(&value).is_empty() && !typed_type_contains_hole(&value))
        .then(|| context.semantic_value_from_typed_type(&value))
}

/// Keep generic element instantiations fresh until every sibling contributes
/// its equations. The ordinary checker still validates each inferred element.
pub(super) fn infer_collection_element(
    elements: &[SurfaceExpr],
    expected: Option<&SemanticValueType>,
    context: &PureExpressionContext<'_>,
) -> Option<SemanticValueType> {
    let environment = inference_environment(context, elements);
    let mut inference = Inference {
        prefix: elements.first()?.span().start,
        next: 0,
        substitutions: BTreeMap::new(),
        obligations: Vec::new(),
        context,
        open_field_receivers: false,
        value_variables: BTreeSet::new(),
        skips_unknown: false,
        widens_effects: false,
        narrower_records: Vec::new(),
        element_types: BTreeMap::new(),
    };
    let element = inference.fresh();
    for expression in elements {
        let actual = inference.expression(expression, &environment)?;
        inference.unify(&element, &actual)?;
    }
    if let Some(expected) = expected.filter(|value| !typed_type_contains_hole(&value.type_ref)) {
        inference.unify(&element, &expected.type_ref)?;
    }
    inference.solve_outputs()?;
    let value = inference.resolve(&element);
    (variables(&value).is_empty() && !typed_type_contains_hole(&value))
        .then(|| context.semantic_value_from_typed_type(&value))
}

/// Whether an expression names a value whose type keeps its own parameters
/// open, such as `w` after `let w = Nothing`, or `Nothing` itself. Without an
/// expected type the checker types such a value with those parameters left
/// open, so a sibling must fix them first.
pub(super) fn names_open_value(
    expression: &SurfaceExpr,
    context: &PureExpressionContext<'_>,
) -> bool {
    let mut expression = expression;
    while let SurfaceExpr::Grouped { value, .. } = expression {
        expression = value;
    }
    matches!(
        expression,
        SurfaceExpr::Name {
            type_arguments: None,
            ..
        } | SurfaceExpr::Member {
            type_arguments: None,
            ..
        }
    ) && context
        .target(expression.span())
        .and_then(|target| context.callable_value(target))
        .is_some_and(|callable| {
            !callable.type_parameters.is_empty() && callable.parameters.is_empty()
        })
}

/// Whether an expression calls a generic function without type arguments, such
/// as `maps.empty ()`. Its arguments may leave the result open, as they may
/// for a name.
pub(super) fn calls_generic_function(
    expression: &SurfaceExpr,
    context: &PureExpressionContext<'_>,
) -> bool {
    let mut callee = expression;
    let mut called = false;
    loop {
        callee = match callee {
            SurfaceExpr::Grouped { value, .. } => value,
            SurfaceExpr::Application { function, .. } => {
                called = true;
                function
            }
            _ => break,
        };
    }
    called
        && matches!(
            callee,
            SurfaceExpr::Name {
                type_arguments: None,
                ..
            } | SurfaceExpr::Member {
                type_arguments: None,
                ..
            }
        )
        && context
            .target(callee.span())
            .and_then(|target| context.callable_value(target))
            .is_some_and(|callable| !callable.type_parameters.is_empty())
}

/// The operand types of a standard operator, solved together: `Nothing` in
/// `Nothing == Just 1`, or `w` after `let w = Nothing`, takes `Maybe<Int>`
/// from the other side. An operand stays `None` when the equations leave it
/// open. The outer `None` means the operands do not unify at all; the
/// ordinary checker reports that.
pub(super) fn infer_binary_operands(
    standard: &seseragi_syntax::StandardOperator,
    left: &SurfaceExpr,
    right: &SurfaceExpr,
    context: &PureExpressionContext<'_>,
) -> Option<(Option<SemanticValueType>, Option<SemanticValueType>)> {
    let environment = inference_environment(context, [left, right]);
    let mut inference = Inference {
        prefix: left.span().start,
        next: 0,
        substitutions: BTreeMap::new(),
        obligations: Vec::new(),
        context,
        open_field_receivers: false,
        value_variables: BTreeSet::new(),
        skips_unknown: false,
        widens_effects: false,
        narrower_records: Vec::new(),
        element_types: BTreeMap::new(),
    };
    let left = inference.expression(left, &environment)?;
    let right = inference.expression(right, &environment)?;
    inference.standard_binary(standard, left.clone(), right.clone())?;
    inference.solve_outputs()?;
    let solved = |value: &TypedType| {
        let value = inference.resolve(value);
        (!mentions_inference_variable(&value) && !typed_type_contains_hole(&value))
            .then(|| context.semantic_value_from_typed_type(&value))
    };
    Some((solved(&left), solved(&right)))
}

/// The type of a match scrutinee that names an open value, solved from its
/// arms and the expected result: `w` in `match w { Just v -> v; Nothing -> 0 }`
/// after `let w = Nothing` takes `Maybe<Int>` from `v` being an `Int`. An arm
/// this solver cannot type, or whose result does not fit, adds no equation;
/// the ordinary checker reports it.
pub(super) fn infer_match_scrutinee(
    scrutinee: &SurfaceExpr,
    arms: &[seseragi_syntax::SurfaceMatchArm],
    context: &PureExpressionContext<'_>,
) -> Option<SemanticValueType> {
    let environment = inference_environment(
        context,
        [scrutinee]
            .into_iter()
            .chain(arms.iter().map(|arm| &arm.body)),
    );
    let mut inference = Inference {
        prefix: scrutinee.span().start,
        next: 0,
        substitutions: BTreeMap::new(),
        obligations: Vec::new(),
        context,
        open_field_receivers: false,
        value_variables: BTreeSet::new(),
        skips_unknown: false,
        widens_effects: false,
        narrower_records: Vec::new(),
        element_types: BTreeMap::new(),
    };
    let input = inference.expression(scrutinee, &environment)?;
    let result = inference.fresh();
    if let Some(expected) = context
        .expected()
        .filter(|expected| !typed_type_contains_hole(&expected.type_ref))
    {
        inference.unify(&result, &expected.type_ref)?;
    }
    for arm in arms {
        let Some(environment) = inference.arm_environment(arm, &input, &environment) else {
            continue;
        };
        let before = inference.clone();
        let fits = inference
            .expression(&arm.body, &environment)
            .and_then(|body| inference.unify(&result, &body));
        if fits.is_none() {
            inference = before;
        }
    }
    inference.solve_outputs()?;
    let value = inference.resolve(&input);
    (!mentions_inference_variable(&value) && !typed_type_contains_hole(&value))
        .then(|| context.semantic_value_from_typed_type(&value))
}

/// The local names that `expressions` use, with their types.
fn inference_environment<'e>(
    context: &PureExpressionContext<'_>,
    expressions: impl IntoIterator<Item = &'e SurfaceExpr>,
) -> BTreeMap<SymbolId, Scheme> {
    expressions
        .into_iter()
        .flat_map(|expression| super::retyped::used_symbols(expression.span(), context))
        .collect::<BTreeSet<_>>()
        .iter()
        .filter_map(|symbol| Some((symbol, context.parameters.get(symbol)?)))
        .map(|(symbol, value)| {
            let quantified = context
                .callable(*symbol)
                .map(|callable| {
                    callable
                        .type_parameters
                        .iter()
                        .map(|parameter| parameter.name.clone())
                        .collect()
                })
                .unwrap_or_default();
            let constraints = context
                .callable(*symbol)
                .map(|callable| {
                    callable
                        .constraints
                        .iter()
                        .cloned()
                        .zip(callable.constraint_identities.iter().cloned())
                        .collect()
                })
                .unwrap_or_default();
            (
                *symbol,
                Scheme {
                    // The solver stores TypedType, so retain the checked
                    // identity before dropping the semantic key. A captured
                    // primitive must not be re-resolved as a local nominal.
                    value: context.evidence_type(value),
                    quantified,
                    constraints,
                },
            )
        })
        .collect()
}

#[derive(Clone)]
struct Inference<'a, 'b> {
    prefix: usize,
    next: usize,
    substitutions: BTreeMap<String, TypedType>,
    obligations: Vec<(TypedConstraint, Option<String>)>,
    context: &'a PureExpressionContext<'b>,
    /// Whether a field the solver cannot type may stand for a fresh
    /// variable. Only call arguments allow it: their unsolved types are
    /// dropped, while a let scheme would generalize the guess.
    open_field_receivers: bool,
    /// Variables that stand for the open type of a value rather than of a
    /// function, such as the `A` of `Nothing: Maybe<A>`. A let may keep an
    /// application's result open only through these: `wrap Nothing` passes
    /// the open `Maybe<A>` through, while `fail "no"` leaves the success
    /// type of its own call undecided, which is an ambiguous call.
    value_variables: BTreeSet<String>,
    /// Whether an expression the solver cannot type stands for a fresh
    /// variable, as in the statements of a do block, instead of ending the
    /// inference.
    skips_unknown: bool,
    /// Whether two Effects may disagree on the services and the failure, as
    /// the arguments of one call may (spec 5.5, 5.6). The equations then decide
    /// only what the Effects succeed with.
    widens_effects: bool,
    /// Records that met one with more optional fields. A variable keeps the
    /// record it met first, which may be one of these.
    narrower_records: Vec<TypedType>,
    /// The type of each element of an array or list literal, by its position.
    /// A variable for all of them keeps only what the first ones decide.
    element_types: BTreeMap<(usize, usize), TypedType>,
}
impl Inference<'_, '_> {
    fn instance_heads(
        &self,
        constraint: &TypedConstraint,
        identity: Option<&str>,
    ) -> Vec<crate::standard::StandardInstanceHead> {
        let mut heads = crate::standard::standard_module_instance_heads(identity, &constraint.name)
            .into_iter()
            .map(|(head, _)| head)
            .collect::<Vec<_>>();
        let Some(identity) = identity else {
            return heads;
        };
        let resolution = self.context.resolution;
        for declaration in &resolution.resolved().declarations {
            let seseragi_syntax::SurfaceDecl::Instance {
                type_parameters,
                trait_name_span,
                arguments,
                ..
            } = declaration
            else {
                continue;
            };
            let canonical = resolution
                .target(*trait_name_span, crate::SymbolNamespace::Trait)
                .and_then(|target| resolution.symbol(target))
                .and_then(|symbol| symbol.canonical.as_deref());
            if canonical == Some(identity) {
                heads.push(crate::standard::StandardInstanceHead {
                    parameters: type_parameters.clone(),
                    arguments: arguments
                        .iter()
                        .map(|argument| resolution.semantic_value_from_type_ref(argument).type_ref)
                        .collect(),
                });
            }
        }
        for instance in &resolution.resolved().dependency_instances {
            if instance.trait_identity() != identity {
                continue;
            }
            let seseragi_syntax::InterfaceType::Apply { arguments, .. } = &instance.head else {
                continue;
            };
            let arguments = arguments
                .iter()
                .map(|argument| {
                    resolution
                        .semantic_value_from_imported_type(
                            argument.clone(),
                            instance.provider_module(),
                            &instance.type_parameters,
                        )
                        .map(|value| value.type_ref)
                })
                .collect::<Option<Vec<_>>>();
            if let Some(arguments) = arguments {
                heads.push(crate::standard::StandardInstanceHead {
                    parameters: instance.type_parameters.clone(),
                    arguments,
                });
            }
        }
        heads
    }

    fn solve_outputs(&mut self) -> Option<()> {
        for _ in 0..self.obligations.len() {
            let before = self.substitutions.clone();
            for (constraint, identity) in self.obligations.clone() {
                let variables = constraint
                    .arguments
                    .iter()
                    .flat_map(|argument| variables(&self.resolve(argument)))
                    .collect::<BTreeSet<_>>();
                let mut candidates = Vec::new();
                // A known input shape can relate unresolved outputs. Do not
                // choose an input type merely because one instance is visible.
                let heads = if constraint.arguments.len() > 1
                    && !variables.is_empty()
                    && variable(&self.resolve(&constraint.arguments[0])).is_none()
                {
                    self.instance_heads(&constraint, identity.as_deref())
                } else {
                    Vec::new()
                };
                for head in heads {
                    if head.parameters.iter().any(TypeParameter::is_constructor) {
                        continue;
                    }
                    let mut candidate = self.clone();
                    let substitutions = head
                        .parameters
                        .iter()
                        .map(|parameter| (parameter.name.clone(), candidate.fresh()))
                        .collect();
                    let arguments = head
                        .arguments
                        .iter()
                        .map(|argument| substitute_type_parameters(argument, &substitutions))
                        .collect::<Vec<_>>();
                    if candidate
                        .unify_many(&arguments, &constraint.arguments)
                        .is_some()
                    {
                        candidates.push(candidate);
                    }
                }
                if let [candidate] = candidates.as_slice() {
                    // These equations supply expectations only. The ordinary
                    // checker still proves the selected instance's constraints.
                    if variables
                        .iter()
                        .any(|name| self.resolve(&named(name)) != candidate.resolve(&named(name)))
                    {
                        *self = candidate.clone();
                    }
                }
                if let [left, right, output] = constraint.arguments.as_slice() {
                    if let Ok((actual, _)) = self.context.select_binary_operator_evidence(
                        &constraint.name,
                        self.resolve(left),
                        self.resolve(right),
                    ) {
                        self.unify(output, &self.context.evidence_type(&actual))?;
                    }
                }
            }
            if self.substitutions == before {
                break;
            }
        }
        Some(())
    }

    fn standard_binary(
        &mut self,
        standard: &seseragi_syntax::StandardOperator,
        left: TypedType,
        right: TypedType,
    ) -> Option<TypedType> {
        let arithmetic = standard.kind == seseragi_syntax::StandardOperatorKind::Arithmetic;
        let result = if arithmetic {
            self.fresh()
        } else {
            self.unify(&left, &right)?;
            self.context.resolution.owned_primitive(named("Bool"))
        };
        let arguments = if arithmetic {
            vec![left, right, result.clone()]
        } else {
            vec![left]
        };
        self.obligations.push((
            TypedConstraint {
                name: standard.trait_name.to_owned(),
                arguments,
            },
            self.context.trait_identity(standard.trait_name),
        ));
        Some(result)
    }

    // The question-mark prefix cannot name a source type or type parameter.
    fn fresh(&mut self) -> TypedType {
        let value = named(&format!("?let{}_{}", self.prefix, self.next));
        self.next += 1;
        value
    }
    fn holes_as_variables(&mut self, value: &TypedType) -> TypedType {
        match value {
            TypedType::Hole => self.fresh(),
            value => map_children(value, |child| self.holes_as_variables(child)),
        }
    }
    fn resolve(&self, value: &TypedType) -> TypedType {
        if let Some(variable) = variable(value) {
            if let Some(replacement) = self.substitutions.get(variable) {
                return self.resolve(replacement);
            }
        }
        // `?let1_0<A>` once `?let1_0` stands for `Maybe` reads `Maybe<A>`.
        if let TypedType::Named { name, arguments } = value {
            if let Some(replacement) = name
                .starts_with("?let")
                .then(|| self.substitutions.get(name))
                .flatten()
            {
                let applied = arguments.iter().map(|argument| self.resolve(argument));
                match self.resolve(replacement) {
                    TypedType::Named {
                        name,
                        arguments: head,
                    } => {
                        return TypedType::Named {
                            name,
                            arguments: head.into_iter().chain(applied).collect(),
                        }
                    }
                    TypedType::ExternalNamed {
                        name,
                        canonical,
                        arguments: head,
                    } => {
                        return TypedType::ExternalNamed {
                            name,
                            canonical,
                            arguments: head.into_iter().chain(applied).collect(),
                        }
                    }
                    _ => {}
                }
            }
        }
        match map_children(value, |child| self.resolve(child)) {
            TypedType::RequirementMerge { operands } => {
                crate::typed::type_ref::normalize_requirement_merge(operands)
            }
            resolved => resolved,
        }
    }

    fn nominal_application(&self, value: &TypedType) -> Option<(String, Vec<TypedType>)> {
        let value = self.context.semantic_value_from_typed_type(value);
        let (canonical, arguments) = match value.key {
            SemanticTypeKey::Adt { owner, arguments }
            | SemanticTypeKey::Struct { owner, arguments } => (
                self.context.resolution.symbol(owner)?.canonical.clone()?,
                arguments,
            ),
            SemanticTypeKey::ExternalNominal {
                canonical,
                arguments,
            } => (canonical, arguments),
            _ => return None,
        };
        Some((
            canonical,
            arguments
                .into_iter()
                .map(|argument| argument.type_ref)
                .collect(),
        ))
    }

    fn unify(&mut self, left: &TypedType, right: &TypedType) -> Option<()> {
        let left = self.resolve(left);
        let right = self.resolve(right);
        if left == right {
            return Some(());
        }
        if let Some(name) = variable(&left).or_else(|| variable(&right)) {
            let other = if variable(&left).is_some() {
                &right
            } else {
                &left
            };
            if variables(other).contains(name) {
                return None;
            }
            self.substitutions.insert(name.to_owned(), other.clone());
            return Some(());
        }
        // A type constructor variable applied to arguments, such as the
        // `F<A>` of `map`, meets a nominal application: `F<A>` and
        // `Maybe<Int>` give `F = Maybe` and `A = Int`, and `F<A>` and
        // `Either<String, Int>` give `F = Either<String>`.
        if let Some(solved) = self.unify_applied_variable(&left, &right) {
            return solved;
        }
        if let Some(solved) = self.unify_applied_variable(&right, &left) {
            return solved;
        }
        if let Some(solved) = self.unify_widening_effects(&left, &right) {
            return solved;
        }
        // A named import and an interface return can spell the same nominal
        // differently. Compare the resolved owner and expanded arguments;
        // aliases can reorder, fix or erase arguments, so their raw display
        // argument lists are not a proof. Scoped parameters and inference
        // variables have no nominal owner and keep the ordinary path below.
        if let (Some((left_owner, left_arguments)), Some((right_owner, right_arguments))) = (
            self.nominal_application(&left),
            self.nominal_application(&right),
        ) {
            return (left_owner == right_owner)
                .then(|| self.unify_many(&left_arguments, &right_arguments))
                .flatten();
        }
        match (&left, &right) {
            (
                TypedType::Function {
                    parameter: lp,
                    result: lr,
                },
                TypedType::Function {
                    parameter: rp,
                    result: rr,
                },
            ) => {
                self.unify(lp, rp)?;
                self.unify(lr, rr)
            }
            (
                TypedType::Named {
                    name: ln,
                    arguments: la,
                },
                TypedType::Named {
                    name: rn,
                    arguments: ra,
                },
            ) if ln == rn => self.unify_many(la, ra),
            (
                TypedType::ExternalNamed {
                    canonical: ln,
                    arguments: la,
                    ..
                },
                TypedType::ExternalNamed {
                    canonical: rn,
                    arguments: ra,
                    ..
                },
            ) if ln == rn => self.unify_many(la, ra),
            (TypedType::Tuple { elements: le }, TypedType::Tuple { elements: re }) => {
                self.unify_many(le, re)
            }
            (
                TypedType::Record {
                    fields: lf,
                    closed: lc,
                },
                TypedType::Record {
                    fields: rf,
                    closed: rc,
                },
            ) if lc == rc => {
                for l in lf {
                    if let Some(r) = rf.iter().find(|r| r.name == l.name) {
                        self.unify(&l.type_ref, &r.type_ref)?;
                    } else if !l.optional {
                        return None;
                    }
                }
                if !rf
                    .iter()
                    .all(|r| r.optional || lf.iter().any(|l| l.name == r.name))
                {
                    return None;
                }
                for (record, fields, other) in [(&left, lf, rf), (&right, rf, lf)] {
                    if other
                        .iter()
                        .any(|field| fields.iter().all(|own| own.name != field.name))
                    {
                        self.narrower_records.push(record.clone());
                    }
                }
                Some(())
            }
            _ if variables(&left).is_empty()
                && variables(&right).is_empty()
                && !typed_type_contains_hole(&left)
                && !typed_type_contains_hole(&right) =>
            {
                semantic_values_have_same_identity(
                    &self.context.semantic_value_from_typed_type(&left),
                    &self.context.semantic_value_from_typed_type(&right),
                )
                .then_some(())
            }
            _ => None,
        }
    }
    /// `None` unless both are Effects that may still widen; otherwise whether
    /// they succeed with the same type. A failure of type `Never` is only the
    /// least one, so it leaves the other side open.
    fn unify_widening_effects(
        &mut self,
        left: &TypedType,
        right: &TypedType,
    ) -> Option<Option<()>> {
        fn failure_and_success(value: &TypedType) -> Option<(&TypedType, &TypedType)> {
            match value {
                TypedType::Named { arguments, .. } | TypedType::ExternalNamed { arguments, .. }
                    if is_effect_or_stream(value) =>
                {
                    Some((&arguments[1], &arguments[2]))
                }
                _ => None,
            }
        }
        let (left_failure, left_success) =
            failure_and_success(left).filter(|_| self.widens_effects)?;
        let (right_failure, right_success) = failure_and_success(right)?;
        if !is_prelude_never(left_failure) && !is_prelude_never(right_failure) {
            // The checker reports two different failures.
            self.attempt(|inference| inference.unify(left_failure, right_failure));
        }
        Some(self.unify(left_success, right_success))
    }
    /// Relates the fields that two records both have. The elements
    /// `{ o: { f: 1, y: 1 }, a: Nothing }` and `{ o: { y: 1 }, a: Just 1 }` may
    /// both fit a declared type with an optional `f`, and decide `a` together.
    fn relate_shared_fields(&mut self, left: &TypedType, right: &TypedType) {
        let (TypedType::Record { fields: left, .. }, TypedType::Record { fields: right, .. }) =
            (self.resolve(left), self.resolve(right))
        else {
            return;
        };
        for left in &left {
            let Some(right) = right.iter().find(|right| right.name == left.name) else {
                continue;
            };
            let related =
                self.attempt(|inference| inference.unify(&left.type_ref, &right.type_ref));
            if related.is_none() {
                self.relate_shared_fields(&left.type_ref, &right.type_ref);
            }
        }
    }
    /// Relates every element of the array and list literals in `expression` to
    /// the `declared` type. In `[{ y: 1 }, { a: 5, y: 1 }]` for
    /// `Array<{ a?: A, y: Int }>`, only the second element decides `A`.
    fn relate_elements(&mut self, declared: &TypedType, expression: &SurfaceExpr) {
        match (
            self.resolve(declared),
            super::application::ungrouped(expression),
        ) {
            (
                TypedType::Named { arguments, .. } | TypedType::ExternalNamed { arguments, .. },
                SurfaceExpr::Array { elements, .. } | SurfaceExpr::List { elements, .. },
            ) => {
                let [declared] = arguments.as_slice() else {
                    return;
                };
                for element in elements {
                    let span = element.span();
                    if let Some(actual) = self.element_types.get(&(span.start, span.end)).cloned() {
                        let related = self.attempt(|inference| inference.unify(declared, &actual));
                        if related.is_none() {
                            self.relate_shared_fields(declared, &actual);
                        }
                    }
                    self.relate_elements(declared, element);
                }
            }
            (TypedType::Record { fields, .. }, SurfaceExpr::Record { items, .. }) => {
                for item in items {
                    let SurfaceRecordItem::Field { name, value, .. } = item else {
                        continue;
                    };
                    if let Some(field) = fields.iter().find(|field| field.name == *name) {
                        self.relate_elements(&field.type_ref, value);
                    }
                }
            }
            (TypedType::Tuple { elements: declared }, SurfaceExpr::Tuple { elements, .. })
                if declared.len() == elements.len() =>
            {
                for (declared, element) in declared.iter().zip(elements) {
                    self.relate_elements(declared, element);
                }
            }
            _ => {}
        }
    }
    /// Keeps what `equations` decide only when all of them hold.
    fn attempt(&mut self, equations: impl FnOnce(&mut Self) -> Option<()>) -> Option<()> {
        let before = (self.substitutions.clone(), self.obligations.len());
        let solved = equations(self);
        if solved.is_none() {
            self.substitutions = before.0;
            self.obligations.truncate(before.1);
        }
        solved
    }
    /// Relates `expression` to the type its surroundings give it. A lambda
    /// takes its parameter type from there before its body is read.
    fn expect(
        &mut self,
        expression: &SurfaceExpr,
        expected: &TypedType,
        environment: &BTreeMap<SymbolId, Scheme>,
    ) -> Option<()> {
        match expression {
            SurfaceExpr::Grouped { value, .. } => self.expect(value, expected, environment),
            SurfaceExpr::Lambda {
                parameter, body, ..
            } => {
                let (input, output) = (self.fresh(), self.fresh());
                self.unify(expected, &function(input.clone(), output.clone()))?;
                if let Some(annotation) = &parameter.type_ref {
                    let annotation = self.context.semantic_value_from_type_ref(annotation);
                    self.unify(&input, &self.context.evidence_type(&annotation))?;
                }
                let mut environment = environment.clone();
                if let Some(symbol) = self.context.lambda_parameter_symbol(parameter.name_span) {
                    environment.insert(
                        symbol,
                        Scheme {
                            value: self.resolve(&input),
                            quantified: BTreeSet::new(),
                            constraints: Vec::new(),
                        },
                    );
                } else if parameter.name != "_" {
                    return None;
                }
                self.expect(body, &output, &environment)
            }
            SurfaceExpr::Application { .. } => {
                let (callee, arguments) = super::application::flatten_application(expression);
                let callee = self.expression(callee, environment)?;
                self.call(callee, &arguments, Some(expected), environment)
                    .map(|_| ())
            }
            SurfaceExpr::If {
                then_branch,
                else_branch,
                ..
            } => {
                self.expect(then_branch, expected, environment)?;
                self.expect(else_branch, expected, environment)
            }
            SurfaceExpr::Match {
                scrutinee, arms, ..
            } => {
                let input = self.expression(scrutinee, environment)?;
                for arm in arms {
                    // An arm this solver cannot type adds no equation.
                    self.attempt(|inference| {
                        let environment = inference.arm_environment(arm, &input, environment)?;
                        inference.expect(&arm.body, expected, &environment)
                    });
                }
                Some(())
            }
            SurfaceExpr::Block { items, result, .. } => {
                let environment = self.block_environment(items, environment)?;
                self.expect(result, expected, &environment)
            }
            _ => {
                let actual = self.expression(expression, environment)?;
                self.unify(expected, &actual)
            }
        }
    }
    /// `environment` with the names that the pattern of `arm` binds.
    fn arm_environment(
        &self,
        arm: &seseragi_syntax::SurfaceMatchArm,
        input: &TypedType,
        environment: &BTreeMap<SymbolId, Scheme>,
    ) -> Option<BTreeMap<SymbolId, Scheme>> {
        let input = self
            .context
            .semantic_value_from_typed_type(&self.resolve(input));
        let pattern = super::pattern::type_pattern(&arm.pattern, &input, self.context);
        if pattern.invalid || !pattern.issues.is_empty() {
            return None;
        }
        let mut environment = environment.clone();
        for (symbol, value) in pattern.locals {
            environment.insert(
                symbol,
                Scheme {
                    value: self.context.evidence_type(&value),
                    quantified: BTreeSet::new(),
                    constraints: Vec::new(),
                },
            );
        }
        Some(environment)
    }
    /// The parameter types of a call, related to its result and its arguments.
    /// The arguments that hold a lambda come last, since the others give the
    /// lambda its parameter type. An argument this solver cannot type adds no
    /// equation.
    fn call(
        &mut self,
        callee: TypedType,
        arguments: &[&SurfaceExpr],
        expected: Option<&TypedType>,
        environment: &BTreeMap<SymbolId, Scheme>,
    ) -> Option<Vec<TypedType>> {
        let mut parameters = Vec::new();
        let mut result = callee;
        for _ in arguments {
            let (parameter, next) = (self.fresh(), self.fresh());
            self.unify(&result, &function(parameter.clone(), next.clone()))?;
            parameters.push(parameter);
            result = next;
        }
        if let Some(expected) = expected {
            self.unify(&result, expected)?;
        }
        let (last, first): (Vec<_>, Vec<_>) = arguments
            .iter()
            .zip(&parameters)
            .partition(|(argument, _)| holds_lambda(argument));
        for (argument, parameter) in first.into_iter().chain(last) {
            self.attempt(|inference| inference.expect(argument, parameter, environment));
        }
        Some(parameters)
    }
    /// `None` when `applied` is not a variable applied to arguments;
    /// otherwise whether it unifies with `other`.
    fn unify_applied_variable(
        &mut self,
        applied: &TypedType,
        other: &TypedType,
    ) -> Option<Option<()>> {
        let TypedType::Named { name, arguments } = applied else {
            return None;
        };
        if !name.starts_with("?let") || arguments.is_empty() {
            return None;
        }
        // `F<A>` and `F<B>` of the same variable only relate their arguments.
        if let TypedType::Named {
            name: other_name,
            arguments: other_arguments,
        } = other
        {
            if other_name == name {
                return Some(self.unify_many(arguments, other_arguments));
            }
        }
        let (head, rest) = match other {
            TypedType::Named {
                name: other_name,
                arguments: other_arguments,
            } if other_arguments.len() >= arguments.len() => {
                let split = other_arguments.len() - arguments.len();
                (
                    TypedType::Named {
                        name: other_name.clone(),
                        arguments: other_arguments[..split].to_vec(),
                    },
                    &other_arguments[split..],
                )
            }
            TypedType::ExternalNamed {
                name: other_name,
                canonical,
                arguments: other_arguments,
            } if other_arguments.len() >= arguments.len() => {
                let split = other_arguments.len() - arguments.len();
                (
                    TypedType::ExternalNamed {
                        name: other_name.clone(),
                        canonical: canonical.clone(),
                        arguments: other_arguments[..split].to_vec(),
                    },
                    &other_arguments[split..],
                )
            }
            _ => return Some(None),
        };
        if mentions_named_variable(&head, name) {
            return Some(None);
        }
        self.substitutions.insert(name.clone(), head);
        Some(self.unify_many(arguments, rest))
    }
    /// `Array<element>` or `List<element>`. A literal already proves its
    /// collection owner. Retain that identity before the solver drops its
    /// semantic key, as for captured values in `inference_environment`.
    fn collection(&self, name: &str, element: TypedType) -> TypedType {
        let arguments = vec![self.context.semantic_value_from_typed_type(&element)];
        self.context.evidence_type(&SemanticValueType {
            type_ref: TypedType::Named {
                name: name.to_owned(),
                arguments: vec![element],
            },
            key: SemanticTypeKey::NamedGeneric {
                name: name.to_owned(),
                arguments,
            },
        })
    }
    fn unify_many(&mut self, left: &[TypedType], right: &[TypedType]) -> Option<()> {
        if left.len() != right.len() {
            return None;
        }
        for (left, right) in left.iter().zip(right) {
            self.unify(left, right)?;
        }
        Some(())
    }
    fn generalize(
        &self,
        value: &TypedType,
        environment: &BTreeMap<SymbolId, Scheme>,
    ) -> BTreeSet<String> {
        let mut free = variables(&self.resolve(value));
        for scheme in environment.values() {
            if free.is_empty() {
                break;
            }
            for variable in variables(&self.resolve(&scheme.value)).difference(&scheme.quantified) {
                free.remove(variable);
            }
        }
        free
    }
    fn instantiate(&mut self, scheme: &Scheme) -> TypedType {
        let substitutions: BTreeMap<_, _> = scheme
            .quantified
            .iter()
            .map(|name| (name.clone(), self.fresh()))
            .collect();
        if !matches!(self.resolve(&scheme.value), TypedType::Function { .. }) {
            self.mark_value_variables(substitutions.values());
        }
        for (constraint, identity) in &scheme.constraints {
            self.obligations.push((
                TypedConstraint {
                    name: constraint.name.clone(),
                    arguments: constraint
                        .arguments
                        .iter()
                        .map(|value| {
                            substitute_type_parameters(&self.resolve(value), &substitutions)
                        })
                        .collect(),
                },
                identity.clone(),
            ));
        }
        substitute_type_parameters(&self.resolve(&scheme.value), &substitutions)
    }
    fn mark_value_variables<'v>(&mut self, values: impl IntoIterator<Item = &'v TypedType>) {
        self.value_variables.extend(
            values
                .into_iter()
                .filter_map(|value| variable(value).map(str::to_owned)),
        );
    }
    /// Whether a variable left in a solved type is the open type of a value
    /// the expression mentions.
    fn is_value_variable(&self, name: &str) -> bool {
        self.value_variables
            .iter()
            .any(|value| variable(&self.resolve(&named(value))) == Some(name))
    }
    fn signature(
        &mut self,
        signature: &TopLevelPureFunction,
        target: Option<SymbolId>,
    ) -> TypedType {
        let substitutions = signature
            .type_parameters
            .iter()
            .map(|parameter| (parameter.name.clone(), self.fresh()))
            .collect::<BTreeMap<_, _>>();
        if signature.parameters.is_empty() {
            self.mark_value_variables(substitutions.values());
        } else if target.is_some_and(|id| self.context.semantic_types().constructor(id).is_some()) {
            // In Left x, only the absent right side belongs to the value.
            // The payload must supply its own evidence for any open type.
            self.mark_value_variables(substitutions.iter().filter_map(|(name, value)| {
                (!signature
                    .parameters
                    .iter()
                    .any(|ty| mentions_named(ty, name)))
                .then_some(value)
            }));
        }
        let identities =
            canonical_identities(&signature.constraints, &signature.constraint_identities);
        for (index, constraint) in signature.constraints.iter().enumerate() {
            self.obligations.push((
                TypedConstraint {
                    name: constraint.name.clone(),
                    arguments: constraint
                        .arguments
                        .iter()
                        .map(|value| substitute_type_parameters(value, &substitutions))
                        .collect(),
                },
                identities.get(index).cloned().flatten(),
            ));
        }
        signature.parameters.iter().rev().fold(
            substitute_type_parameters(&signature.result, &substitutions),
            |result, parameter| {
                function(
                    substitute_type_parameters(parameter, &substitutions),
                    result,
                )
            },
        )
    }
    /// `environment` with the names that the `let`s of a block bind.
    fn block_environment(
        &mut self,
        items: &[SurfaceBlockItem],
        environment: &BTreeMap<SymbolId, Scheme>,
    ) -> Option<BTreeMap<SymbolId, Scheme>> {
        let mut environment = environment.clone();
        for item in items {
            let SurfaceBlockItem::Let {
                pattern: SurfacePattern::Name { name_span, .. },
                type_ref,
                value,
                ..
            } = item
            else {
                return None;
            };
            let obligation_start = self.obligations.len();
            let inferred = self.expression(value, &environment)?;
            let constraints = self.obligations.split_off(obligation_start);
            if let Some(annotation) = type_ref {
                self.unify(
                    &inferred,
                    &self
                        .context
                        .semantic_value_from_type_ref(annotation)
                        .type_ref,
                )?;
            }
            let value = self.resolve(&inferred);
            let mut quantified = self.generalize(&value, &environment);
            for (constraint, _) in &constraints {
                for argument in &constraint.arguments {
                    quantified.extend(self.generalize(argument, &environment));
                }
            }
            // Obligations owned by the surrounding environment cannot
            // disappear when a local binding is unused. Only constraints
            // depending on this binding's quantified variables travel
            // exclusively with its scheme.
            for (constraint, identity) in &constraints {
                let depends_on_quantified = constraint.arguments.iter().any(|argument| {
                    variables(&self.resolve(argument))
                        .iter()
                        .any(|variable| quantified.contains(variable))
                });
                if !depends_on_quantified {
                    self.obligations
                        .push((constraint.clone(), identity.clone()));
                }
            }
            environment.insert(
                self.context.binding_symbol(*name_span)?,
                Scheme {
                    value,
                    quantified,
                    constraints,
                },
            );
        }
        Some(environment)
    }
    fn expression(
        &mut self,
        expression: &SurfaceExpr,
        environment: &BTreeMap<SymbolId, Scheme>,
    ) -> Option<TypedType> {
        if !self.skips_unknown {
            return self.typed_expression(expression, environment);
        }
        match self.statement_expression(expression, environment) {
            Some(value) => Some(value),
            None => Some(self.fresh()),
        }
    }
    fn typed_expression(
        &mut self,
        expression: &SurfaceExpr,
        environment: &BTreeMap<SymbolId, Scheme>,
    ) -> Option<TypedType> {
        match expression {
            SurfaceExpr::Grouped { value, .. } => self.expression(value, environment),
            SurfaceExpr::Lambda {
                parameter, body, ..
            } => {
                let parameter_type = parameter
                    .type_ref
                    .as_ref()
                    .map(|value| self.context.semantic_value_from_type_ref(value).type_ref)
                    .unwrap_or_else(|| self.fresh());
                let mut environment = environment.clone();
                if let Some(symbol) = self.context.lambda_parameter_symbol(parameter.name_span) {
                    environment.insert(
                        symbol,
                        Scheme {
                            value: parameter_type.clone(),
                            quantified: BTreeSet::new(),
                            constraints: Vec::new(),
                        },
                    );
                } else if parameter.name != "_" {
                    return None;
                }
                let result = self.expression(body, &environment)?;
                Some(function(
                    self.resolve(&parameter_type),
                    self.resolve(&result),
                ))
            }
            SurfaceExpr::Name {
                span,
                type_arguments: None,
                ..
            } => {
                let target = self
                    .context
                    .target(*span)
                    .or_else(|| self.context.operator_target(*span))?;
                if self.context.is_recursive_member(*span) {
                    let mut signature = self.context.callable_value(target)?;
                    signature.type_parameters.clear();
                    return Some(self.signature(&signature, Some(target)));
                }
                if let Some(scheme) = environment.get(&target) {
                    return Some(self.instantiate(scheme));
                }
                if let Some(signature) = self.context.callable_value(target) {
                    return Some(self.signature(&signature, Some(target)));
                }
                if let Some(symbol) = self
                    .context
                    .resolution
                    .symbol(target)
                    .filter(|symbol| symbol.kind == crate::SymbolKind::Prelude)
                {
                    let operation =
                        crate::effect_ops::known_effect_operation_by_surface(&symbol.spelling)?;
                    let (module, _) = operation.semantic_name.rsplit_once("::")?;
                    let provider = seseragi_project::standard_module_target(module)?;
                    let export = provider
                        .interface()
                        .exports
                        .iter()
                        .find(|export| export.symbol == operation.semantic_name)?;
                    let constraints = export
                        .scheme
                        .constraints
                        .iter()
                        .map(|constraint| {
                            let arguments = constraint
                                .arguments
                                .iter()
                                .cloned()
                                .map(crate::typed::type_ref::typed_type_from_interface_type)
                                .collect::<Option<_>>()?;
                            Some((
                                TypedConstraint {
                                    name: constraint.name.clone(),
                                    arguments,
                                },
                                constraint.trait_identity.clone(),
                            ))
                        })
                        .collect::<Option<_>>()?;
                    let value = crate::typed::type_ref::typed_type_from_interface_type(
                        export.scheme.type_ref.clone(),
                    )?;
                    let quantified = export
                        .scheme
                        .type_parameters
                        .iter()
                        .map(|parameter| parameter.name.clone())
                        .collect();
                    return Some(self.instantiate(&Scheme {
                        value,
                        quantified,
                        constraints,
                    }));
                }
                self.context
                    .resolution
                    .top_level_value_type(target)
                    .cloned()
                    .filter(|value| !typed_type_contains_hole(value))
            }
            SurfaceExpr::Application {
                function: callee,
                argument,
                ..
            } => {
                let callee = self.expression(callee, environment)?;
                let argument = self.expression(argument, environment)?;
                let result = self.fresh();
                self.unify(&callee, &function(argument, result.clone()))?;
                Some(self.resolve(&result))
            }
            SurfaceExpr::Tuple { elements, .. } => Some(TypedType::Tuple {
                elements: elements
                    .iter()
                    .map(|value| self.expression(value, environment))
                    .collect::<Option<_>>()?,
            }),
            SurfaceExpr::Array { elements, .. } | SurfaceExpr::List { elements, .. } => {
                let element = self.fresh();
                for value in elements {
                    // An element whose type does not fit is the checker's
                    // error to report. Skip it, so its siblings still give the
                    // rest of the call its expectations: `[html.h1 {...}, 42]`
                    // still gives `h1` the surrounding Action.
                    let span = value.span();
                    let value = self.expression(value, environment)?;
                    self.element_types
                        .insert((span.start, span.end), value.clone());
                    let before = (self.substitutions.clone(), self.obligations.len());
                    if self.unify(&element, &value).is_none() {
                        self.substitutions = before.0;
                        self.obligations.truncate(before.1);
                        self.relate_shared_fields(&element, &value);
                    }
                }
                let name = if matches!(expression, SurfaceExpr::Array { .. }) {
                    "Array"
                } else {
                    "List"
                };
                let element = self.resolve(&element);
                Some(self.collection(name, element))
            }
            SurfaceExpr::If {
                condition,
                then_branch,
                else_branch,
                ..
            } => {
                let condition = self.expression(condition, environment)?;
                let boolean = self.context.resolution.owned_primitive(named("Bool"));
                self.unify(&condition, &boolean)?;
                let yes = self.expression(then_branch, environment)?;
                let no = self.expression(else_branch, environment)?;
                self.unify(&yes, &no)?;
                Some(self.resolve(&yes))
            }
            SurfaceExpr::Record { items, .. } => {
                let mut fields = Vec::new();
                for item in items {
                    match item {
                        SurfaceRecordItem::Field { name, value, .. } => {
                            fields.push(TypedRecordField {
                                name: name.clone(),
                                optional: false,
                                type_ref: self.expression(value, environment)?,
                            })
                        }
                        SurfaceRecordItem::Spread { value, .. } => {
                            let value = self.expression(value, environment)?;
                            let TypedType::Record { fields: spread, .. } = self.resolve(&value)
                            else {
                                return None;
                            };
                            for mut field in spread {
                                match fields.iter_mut().find(|earlier: &&mut TypedRecordField| {
                                    earlier.name == field.name
                                }) {
                                    Some(earlier) => {
                                        // An absent field keeps the earlier one.
                                        field.optional &= earlier.optional;
                                        *earlier = field;
                                    }
                                    None => fields.push(field),
                                }
                            }
                        }
                    }
                }
                Some(TypedType::Record {
                    closed: true,
                    fields,
                })
            }
            SurfaceExpr::Member {
                receiver,
                field,
                span,
                type_arguments: None,
                ..
            } => {
                if let Some(signature) = self
                    .context
                    .target(*span)
                    .and_then(|target| self.context.callable_value(target))
                {
                    return Some(self.signature(&signature, self.context.target(*span)));
                }
                let receiver = self.expression(receiver, environment)?;
                match self.resolve(&receiver) {
                    TypedType::Record { fields, .. } => fields
                        .into_iter()
                        .find(|item| item.name == *field)
                        .map(|item| {
                            if item.optional {
                                TypedType::Named {
                                    name: "Maybe".to_owned(),
                                    arguments: vec![item.type_ref],
                                }
                            } else {
                                item.type_ref
                            }
                        }),
                    TypedType::Tuple { elements } => field
                        .parse::<usize>()
                        .ok()
                        .and_then(|index| elements.get(index).cloned()),
                    // This solver does not model the fields of a nominal
                    // type, nor of an unannotated lambda parameter such as
                    // `\event -> Picked event.value`. In call arguments the
                    // checker types the access, so here it only costs the
                    // field's evidence, not the rest of the call. A let
                    // scheme would generalize the guess, so it stops there.
                    TypedType::Named { .. } | TypedType::ExternalNamed { .. }
                        if self.open_field_receivers =>
                    {
                        // The success of an `effects.fail` may depend on the
                        // field, as in `\error -> succeed error.code`.
                        self.widens_effects
                            .then(|| self.closed_expression(expression, environment))
                            .flatten()
                            .or_else(|| Some(self.fresh()))
                    }
                    _ => None,
                }
            }
            SurfaceExpr::Index {
                receiver, index, ..
            } => {
                let receiver = self.expression(receiver, environment)?;
                let index = self.expression(index, environment)?;
                let position = self.context.resolution.owned_primitive(named("Int"));
                self.unify(&index, &position)?;
                let element = self.fresh();
                self.unify(
                    &receiver,
                    &TypedType::Named {
                        name: "Array".to_owned(),
                        arguments: vec![element.clone()],
                    },
                )?;
                Some(TypedType::Named {
                    name: "Maybe".to_owned(),
                    arguments: vec![self.resolve(&element)],
                })
            }
            SurfaceExpr::Block { items, result, .. } => {
                let environment = self.block_environment(items, environment)?;
                self.expression(result, &environment)
            }
            SurfaceExpr::Binary {
                operator,
                operator_span,
                left,
                right,
                ..
            } => {
                if let Some(standard) = seseragi_syntax::standard_operator(operator) {
                    let left = self.expression(left, environment)?;
                    let right = self.expression(right, environment)?;
                    return self.standard_binary(standard, left, right);
                }
                let signature = self
                    .context
                    .operator_target(*operator_span)
                    .and_then(|target| self.context.callable_value(target))?;
                let operator = self.signature(&signature, None);
                let left = self.expression(left, environment)?;
                let right = self.expression(right, environment)?;
                let result = self.fresh();
                self.unify(&operator, &function(left, function(right, result.clone())))?;
                Some(self.resolve(&result))
            }
            SurfaceExpr::Match {
                scrutinee, arms, ..
            } if arms.iter().any(|arm| binds_inside(&arm.pattern))
                && self
                    .expression(scrutinee, environment)
                    .is_some_and(|scrutinee| variable(&self.resolve(&scrutinee)).is_some()) =>
            {
                // The scrutinee's type is not known yet, as for the `error` of
                // `effects.recover (\error -> match error {…}) (load ())`
                // before `load ()` fixes it. The checker would not know the
                // type of `reason` in `Broken reason`, and would keep a
                // callee's type parameter, such as the failure `E` of
                // `effects.fail reason`, as if it were a type. In call
                // arguments the checker types the match once the other
                // arguments fix the scrutinee. A let scheme would generalize
                // the guess, so it stops there.
                self.open_field_receivers.then(|| self.fresh())
            }
            _ => self.closed_expression(expression, environment),
        }
    }
    /// Reuse established typing for closed expressions. Never hide unresolved
    /// local inference variables behind a recovery hole. A part that the
    /// checker leaves open, such as the `A` of `Cell { v: Nothing }`, becomes a
    /// variable, as it does in `Nothing`.
    fn closed_expression(
        &mut self,
        expression: &SurfaceExpr,
        environment: &BTreeMap<SymbolId, Scheme>,
    ) -> Option<TypedType> {
        let locals = super::retyped::used_symbols(expression.span(), self.context)
            .into_iter()
            .filter_map(|symbol| {
                let value = self.resolve(&environment.get(&symbol)?.value);
                Some((symbol, self.context.semantic_value_from_typed_type(&value)))
            })
            .collect();
        let context = self.context.with_locals(locals).without_expected();
        let (reader, span) = (super::Reader::Solver, expression.span());
        let known = context
            .retyped
            .as_ref()
            .filter(|_| may_give_open_value(expression));
        let analysis = match known {
            Some(known) if known.holds(reader, span, &context) => {
                known.analysis(reader, span, &context)
            }
            _ => {
                let analysis = super::type_surface_expression(expression, &context);
                if let Some(known) = known {
                    known.record(reader, span, &context, &analysis);
                }
                analysis
            }
        };
        let value = application_argument_type_from_expr(&analysis.value);
        if typed_type_contains_hole(&value)
            || analysis.semantic_type == SemanticTypeKey::Invalid
            || analysis.pure_call_issue.is_some()
        {
            return None;
        }
        let value = SemanticValueType {
            type_ref: value,
            key: analysis.semantic_type,
        };
        // A name that a captured value has in its type is fixed outside.
        let open = super::open_branch::open_names(&value, self.context)
            .into_iter()
            .filter(|name| {
                !environment.values().any(|scheme| {
                    !scheme.quantified.contains(name) && mentions_named(&scheme.value, name)
                })
            })
            .map(|name| (name, self.fresh()))
            .collect::<BTreeMap<_, _>>();
        self.mark_value_variables(open.values());
        Some(substitute_type_parameters(
            &self.context.evidence_type(&value),
            &open,
        ))
    }
}
/// Whether an expression other than a name, an application, a tuple or a record
/// may give a value whose type stays open.
pub(super) fn may_give_open_value(expression: &SurfaceExpr) -> bool {
    matches!(
        expression,
        SurfaceExpr::Struct { .. }
            | SurfaceExpr::Array { .. }
            | SurfaceExpr::List { .. }
            | SurfaceExpr::If { .. }
            | SurfaceExpr::Match { .. }
            | SurfaceExpr::Block { .. }
            | SurfaceExpr::Index { .. }
            | SurfaceExpr::ArrayComprehension { .. }
            | SurfaceExpr::ListComprehension { .. }
            | SurfaceExpr::Do { .. }
    )
}
fn named(name: &str) -> TypedType {
    TypedType::Named {
        name: name.to_owned(),
        arguments: Vec::new(),
    }
}
fn function(parameter: TypedType, result: TypedType) -> TypedType {
    TypedType::Function {
        parameter: Box::new(parameter),
        result: Box::new(result),
    }
}
/// Also sees a variable applied as a type constructor, such as `?let1_0<A>`,
/// which `variables` leaves out.
fn mentions_inference_variable(value: &TypedType) -> bool {
    let mut found = matches!(value, TypedType::Named { name, .. } if name.starts_with("?let"));
    map_children(value, |child| {
        found |= mentions_inference_variable(child);
        child.clone()
    });
    found
}

/// Whether `value` mentions the inference variable `name`, also as the head
/// of an application.
pub(super) fn mentions_named_variable(value: &TypedType, name: &str) -> bool {
    let mut found = matches!(value, TypedType::Named { name: named, .. } if named == name);
    map_children(value, |child| {
        found |= mentions_named_variable(child, name);
        child.clone()
    });
    found
}

/// Whether `value` mentions `wanted` outside the parts that the `declared` type
/// fixes. Those parts take the declared type, whatever was solved for them.
fn mentions_undeclared(value: &TypedType, declared: &TypedType, wanted: &TypedType) -> bool {
    if !typed_type_contains_hole(declared) {
        return false;
    }
    if value == wanted {
        return true;
    }
    match (value, declared) {
        (
            TypedType::Record { fields, .. },
            TypedType::Record {
                fields: declared, ..
            },
        ) => {
            fields.iter().any(
                |field| match declared.iter().find(|item| item.name == field.name) {
                    Some(declared) => {
                        mentions_undeclared(&field.type_ref, &declared.type_ref, wanted)
                    }
                    None => mentions_type(&field.type_ref, wanted),
                },
            )
        }
        (TypedType::Tuple { elements: children }, TypedType::Tuple { elements: declared })
        | (
            TypedType::Named {
                arguments: children,
                ..
            },
            TypedType::Named {
                arguments: declared,
                ..
            },
        )
        | (
            TypedType::ExternalNamed {
                arguments: children,
                ..
            },
            TypedType::ExternalNamed {
                arguments: declared,
                ..
            },
        ) if children.len() == declared.len() => children
            .iter()
            .zip(declared)
            .any(|(child, declared)| mentions_undeclared(child, declared, wanted)),
        _ => mentions_type(value, wanted),
    }
}

/// Whether `value` fixes the presence of a field that an open `declared` type
/// leaves optional. `{ a: 1 }` solves to a required `a`, which does not fit
/// `{ a?: A }`.
fn settles_optional_field(value: &TypedType, declared: &TypedType) -> bool {
    if !typed_type_contains_hole(declared) {
        return false;
    }
    match (value, declared) {
        (
            TypedType::Record { fields, .. },
            TypedType::Record {
                fields: declared, ..
            },
        ) => declared.iter().any(|declared| {
            match fields.iter().find(|field| field.name == declared.name) {
                Some(field) => {
                    declared.optional && !field.optional
                        || settles_optional_field(&field.type_ref, &declared.type_ref)
                }
                None => declared.optional,
            }
        }),
        (TypedType::Tuple { elements: children }, TypedType::Tuple { elements: declared })
        | (
            TypedType::Named {
                arguments: children,
                ..
            },
            TypedType::Named {
                arguments: declared,
                ..
            },
        )
        | (
            TypedType::ExternalNamed {
                arguments: children,
                ..
            },
            TypedType::ExternalNamed {
                arguments: declared,
                ..
            },
        ) => children
            .iter()
            .zip(declared)
            .any(|(child, declared)| settles_optional_field(child, declared)),
        _ => false,
    }
}

fn mentions_type(value: &TypedType, wanted: &TypedType) -> bool {
    let mut found = value == wanted;
    map_children(value, |child| {
        found |= mentions_type(child, wanted);
        child.clone()
    });
    found
}

fn mentions_named(value: &TypedType, name: &str) -> bool {
    let mut found = matches!(value, TypedType::Named { name: named, arguments } if named == name && arguments.is_empty());
    map_children(value, |child| {
        found |= mentions_named(child, name);
        child.clone()
    });
    found
}

/// How many arguments `value` applies the variable `name` to, as `1` for the
/// `F` of `F<A>`; `0` when it never appears applied.
fn applied_arity(value: &TypedType, name: &str) -> u32 {
    let mut arity = match value {
        TypedType::Named {
            name: named,
            arguments,
        } if named == name => arguments.len() as u32,
        _ => 0,
    };
    map_children(value, |child| {
        arity = arity.max(applied_arity(child, name));
        child.clone()
    });
    arity
}

fn variable(value: &TypedType) -> Option<&str> {
    match value {
        TypedType::Named { name, arguments }
            if name.starts_with("?let") && arguments.is_empty() =>
        {
            Some(name)
        }
        _ => None,
    }
}
fn variables(value: &TypedType) -> BTreeSet<String> {
    let mut result = BTreeSet::new();
    if let TypedType::Named { name, .. } = value {
        if name.starts_with("?let") {
            result.insert(name.clone());
        }
    }
    map_children(value, |child| {
        result.extend(variables(child));
        child.clone()
    });
    result
}
fn map_children(value: &TypedType, mut map: impl FnMut(&TypedType) -> TypedType) -> TypedType {
    match value {
        TypedType::TypeFunction {
            parameter_kinds,
            body,
        } => TypedType::TypeFunction {
            parameter_kinds: parameter_kinds.clone(),
            body: Box::new(map(body)),
        },
        TypedType::TypeFunctionParameter { .. } => value.clone(),
        TypedType::Named { name, arguments } => TypedType::Named {
            name: name.clone(),
            arguments: arguments.iter().map(map).collect(),
        },
        TypedType::ExternalNamed {
            name,
            canonical,
            arguments,
        } => TypedType::ExternalNamed {
            name: name.clone(),
            canonical: canonical.clone(),
            arguments: arguments.iter().map(map).collect(),
        },
        TypedType::Function { parameter, result } => function(map(parameter), map(result)),
        TypedType::Tuple { elements } => TypedType::Tuple {
            elements: elements.iter().map(map).collect(),
        },
        TypedType::Record { closed, fields } => TypedType::Record {
            closed: *closed,
            fields: fields
                .iter()
                .map(|field| TypedRecordField {
                    name: field.name.clone(),
                    optional: field.optional,
                    type_ref: map(&field.type_ref),
                })
                .collect(),
        },
        TypedType::RequirementMerge { operands } => TypedType::RequirementMerge {
            operands: operands.iter().map(map).collect(),
        },
        TypedType::Hole => TypedType::Hole,
    }
}
