use crate::prelude::selecting_arguments;
use crate::{TypedExpr, TypedType};
use seseragi_syntax::{ByteSpan, SurfaceExpr, TypeRef};
use std::collections::BTreeMap;

use super::instantiation::{explain_value, GenericCall};
use super::open_branch::{
    fixed_by, has_open_position, is_open, needs_only_open_types, open_positions_as_holes,
};
use super::{
    declared_type, type_surface_expression, PureExpressionContext, SurfaceExpressionAnalysis,
};
use crate::typed::explained::ExplainedTypes;
use crate::typed::functions::{
    infer_type_parameters, instantiated_application, instantiated_application_indexed,
    instantiated_application_result_type, is_effect_or_stream, reopen_annotated_parameters,
    reopen_widened_channels, substitute_type_parameters, widens_into, widens_services,
    InstantiatedApplication, ReopenedServices, TopLevelPureFunction,
};
use crate::typed::pure_issues::{
    record_expected_source, ArrayIssue, ExpectedBy, PureCallIssue, SavedConflict, TypeSource,
};
use crate::typed::semantic_types::{
    semantic_values_are_compatible, SemanticTypeKey, SemanticValueType,
};
use crate::typed::type_ref::{application_argument_type_from_expr, typed_type_contains_hole};

mod candidates;
mod namespace_struct;

use candidates::{select_trait_method_candidate, type_trait_method_selection_error};

fn generic_call_signature(signature: &TopLevelPureFunction) -> Option<crate::TypedCallSignature> {
    (signature.trait_identity.is_none() && !signature.type_parameters.is_empty()).then(|| {
        crate::TypedCallSignature {
            type_parameters: signature.type_parameters.clone(),
            parameters: signature.parameters.clone(),
            result: signature.result.clone(),
            argument_types: Vec::new(),
            instantiated_type_arguments: Vec::new(),
        }
    })
}

/// A trait method call records no signature of its own. When an argument widens
/// to what another one needs, the backends still have to know the common type.
fn widened_method_signature(
    application: &InstantiatedApplication,
    arguments: &[TypedExpr],
    result: &TypedType,
    context: &PureExpressionContext<'_>,
) -> Option<crate::TypedCallSignature> {
    let parameters = application
        .parameters
        .get(..arguments.len())?
        .iter()
        .map(|parameter| context.evidence_type(parameter))
        .collect::<Vec<_>>();
    parameters
        .iter()
        .zip(arguments)
        .any(|(parameter, argument)| {
            widens_into(&application_argument_type_from_expr(argument), parameter)
        })
        .then(|| crate::TypedCallSignature {
            type_parameters: Vec::new(),
            parameters,
            result: result.clone(),
            argument_types: Vec::new(),
            instantiated_type_arguments: Vec::new(),
        })
}

/// The declared parameters of a user trait method with type parameters of its
/// own, as this application instantiates them. The TypeScript backend reads the
/// method with these types, because host inference would fix a method type
/// parameter at the first argument that mentions it: `Nothing` would then
/// reject a later `Just 3`. Methods over type constructors keep their erased
/// path, and an incomplete instantiation records nothing.
fn checked_method_parameters(
    signature: &TopLevelPureFunction,
    application: &InstantiatedApplication,
    declared_arity: usize,
    context: &PureExpressionContext<'_>,
) -> Vec<TypedType> {
    let trait_parameters = signature
        .constraints
        .first()
        .map_or(0, |constraint| constraint.arguments.len());
    let own_parameters = signature.type_parameters.len() > trait_parameters;
    let user_trait = signature
        .trait_identity
        .as_deref()
        .is_some_and(|identity| !identity.starts_with("std/"));
    if !own_parameters
        || !user_trait
        || signature
            .type_parameters
            .iter()
            .any(|parameter| parameter.is_constructor())
    {
        return Vec::new();
    }
    application
        .parameters
        .get(..declared_arity)
        .map(|parameters| {
            parameters
                .iter()
                .map(|parameter| context.evidence_type(parameter))
                .collect::<Vec<_>>()
        })
        .filter(|parameters| !parameters.iter().any(typed_type_contains_hole))
        .unwrap_or_default()
}

// First-class references keep the existing HKT-only projection. Ordinary
// monomorphic value uses already carry their checked callable type; the new
// instantiation descriptor belongs to applying a named generic call.
fn unconstrained_hkt_signature(
    signature: &TopLevelPureFunction,
) -> Option<crate::TypedCallSignature> {
    generic_call_signature(signature)
        .filter(|_| signature.constraints.is_empty())
        .filter(|value| value.type_parameters.iter().any(|p| p.is_constructor()))
}

fn callable_reference(
    signature: &TopLevelPureFunction,
    callee_signature: Option<crate::TypedCallSignature>,
    type_ref: TypedType,
    origin: ByteSpan,
) -> TypedExpr {
    TypedExpr::Variable {
        name: signature.symbol.clone(),
        callable_signature: callee_signature,
        evidence: Vec::new(),
        type_ref,
        origin,
    }
}

pub(super) fn type_application(
    expression: &SurfaceExpr,
    context: &PureExpressionContext<'_>,
) -> SurfaceExpressionAnalysis {
    type_application_with(expression, context, type_surface_expression)
}

pub(super) fn type_trait_operator_contract_error(
    origin: ByteSpan,
    context: &PureExpressionContext<'_>,
) -> SurfaceExpressionAnalysis {
    type_trait_method_selection_error(
        &[],
        origin,
        PureCallIssue::TraitMethodNoMatch { callee: origin },
        context,
    )
}

pub(super) fn type_explicit_callable_value(
    signature: TopLevelPureFunction,
    arguments: &[TypeRef],
    span: ByteSpan,
    context: &PureExpressionContext<'_>,
) -> SurfaceExpressionAnalysis {
    let callee_signature = unconstrained_hkt_signature(&signature);
    let (signature, issue) =
        instantiate_explicit_signature(signature, Some(arguments), span, context);
    let mut analysis = type_callable_value(&signature, span, context);
    if issue.is_some() {
        analysis.pure_call_issue = issue;
        analysis.semantic_type = SemanticTypeKey::Invalid;
    } else if callee_signature.is_some() && analysis.pure_call_issue.is_none() {
        let type_ref = application_argument_type_from_expr(&analysis.value);
        analysis.value = callable_reference(&signature, callee_signature, type_ref, span);
    }
    analysis
}

/// Types a named callable used without value arguments. Unconstrained
/// ordinary callables remain variables. Higher-kinded references retain their
/// checked scheme, while constrained callables capture dictionaries after
/// every remaining curried value parameter.
pub(super) fn type_callable_value(
    signature: &TopLevelPureFunction,
    span: ByteSpan,
    context: &PureExpressionContext<'_>,
) -> SurfaceExpressionAnalysis {
    let mut application = instantiated_application(
        signature,
        context.expected(),
        0,
        &[],
        &|value| context.evidence_type(value),
        &context.prelude_never(),
        &|value, other| fixed_by(value, other, context),
    );
    refine_collection_parameters(&mut application, signature, context);
    for parameter in &mut application.parameters {
        *parameter = context.hydrate_callable_parameter(parameter.clone(), span);
    }
    application.result = context.hydrate_semantic_value(application.result);

    // A callable scheme is instantiated at a value use. Leaving its parameters
    // in an Array element or record field would make them free types in the
    // generated program. Let aliases supply their scheme as an expectation;
    // other uses need enough context to select one monotype.
    let value_type = instantiated_application_result_type(&application, 0);
    if matches!(value_type, TypedType::Function { .. })
        && contains_unresolved_type_parameter(
            &value_type,
            &signature.type_parameters,
            &application.resolved_type_parameters,
        )
    {
        let mut analysis = SurfaceExpressionAnalysis::valid(TypedExpr::Variable {
            callable_signature: None,
            name: signature.symbol.clone(),
            evidence: Vec::new(),
            type_ref: TypedType::Hole,
            origin: span,
        });
        analysis.pure_call_issue = Some(PureCallIssue::CallableTypeUnresolved { callee: span });
        analysis.semantic_type = SemanticTypeKey::Invalid;
        return analysis;
    }

    if let Some(issue) = context
        .expected()
        .and_then(|expected| context.recursive_call_issue(span, &[], &expected.type_ref))
    {
        let mut analysis = SurfaceExpressionAnalysis::valid(TypedExpr::Variable {
            callable_signature: None,
            name: signature.symbol.clone(),
            evidence: Vec::new(),
            type_ref: TypedType::Hole,
            origin: span,
        });
        analysis.pure_call_issue = Some(issue);
        analysis.semantic_type = SemanticTypeKey::Invalid;
        return analysis;
    }

    if signature.constraints.is_empty() && foreign_template(context, &signature.symbol).is_none() {
        // A saved reference needs the same checked function identity as an
        // immediate call. Keep quantified slots and nominal children instead
        // of forcing a later use to recover them from display types.
        let semantic_type = application
            .parameters
            .iter()
            .rev()
            .fold(application.result.clone(), |result, parameter| {
                SemanticValueType::function(parameter.clone(), result)
            })
            .key;
        return SurfaceExpressionAnalysis::valid_with_semantic_type(
            callable_reference(
                signature,
                unconstrained_hkt_signature(signature),
                instantiated_application_result_type(&application, 0),
                span,
            ),
            semantic_type,
        );
    }

    let mut analysis = type_known_application(
        signature.clone(),
        span,
        &[],
        span,
        context,
        type_surface_expression,
    );
    let unresolved_constraint = matches!(
        &analysis.value,
        TypedExpr::Call { evidence, .. } if evidence.is_empty()
    ) && analysis.pure_call_issue.is_none();
    if unresolved_constraint {
        let constraint = application
            .constraints
            .into_iter()
            .next()
            .expect("constrained callable must retain its first constraint");
        analysis.pure_call_issue = Some(PureCallIssue::MissingInstance {
            scoped: context.scoped_evidence(),
            callee: span,
            unfixed_arguments: selecting_arguments(&constraint).iter().any(|argument| {
                contains_unresolved_type_parameter(
                    argument,
                    &signature.type_parameters,
                    &application.resolved_type_parameters,
                )
            }),
            constraint,
        });
        analysis.semantic_type = SemanticTypeKey::Invalid;
        if let TypedExpr::Call { type_ref, .. } = &mut analysis.value {
            *type_ref = TypedType::Hole;
        }
    }
    if analysis.pure_call_issue.is_none()
        && !signature.parameters.is_empty()
        && !closed_selected_method_value(&analysis.value, signature, context)
        && !available_selected_method_value(&analysis.value, signature, span, context)
    {
        analysis.value = abstract_callable_value(analysis.value, signature.parameters.len());
    }
    analysis
}

/// A source body can capture a dictionary it already received. A newly
/// generalized let scheme cannot: its dictionaries are introduced at a later
/// stage. Keep this proof separate from the closed monomorphic case above.
fn available_selected_method_value(
    value: &TypedExpr,
    signature: &TopLevelPureFunction,
    span: ByteSpan,
    context: &PureExpressionContext<'_>,
) -> bool {
    let TypedExpr::Call {
        arguments,
        evidence,
        trait_dispatch: Some(dispatch),
        deferred_evidence_parameters,
        deferred_evidence_type_constructor_parameters,
        evidence_argument_index,
        type_ref,
        ..
    } = value
    else {
        return false;
    };
    let Some(selected) = evidence.first() else {
        return false;
    };
    let context = context.with_lexical_scope(span);
    if (context.deferred_let_evidence && !context.deferred_method_value)
        || !arguments.is_empty()
        || (dispatch.method_contract.is_some()
            && !context.resolution.declared_method_value_scheme(signature))
        || !deferred_evidence_parameters.is_empty()
        || !deferred_evidence_type_constructor_parameters.is_empty()
        || evidence_argument_index.is_some()
        || signature.trait_identity.as_deref() != Some(dispatch.trait_identity.as_str())
        || signature.trait_method.as_deref() != Some(dispatch.method.as_str())
        || signature.constraint_identities.first() != Some(&Some(dispatch.trait_identity.clone()))
        || signature.constraints.len() != evidence.len()
    {
        return false;
    }
    // Parameter dictionaries have no instance method body in this module.
    // Certify only the canonical signatures also validated by the native ABI.
    // A selected local/imported provider retains its checked method body.
    if matches!(
        selected.evidence,
        crate::TypedInstanceEvidence::Parameter { .. }
    ) && !matches!(
        (dispatch.trait_identity.as_str(), dispatch.method.as_str()),
        ("std/prelude::Eq", "eq")
            | ("std/prelude::Add", "add")
            | ("std/prelude::Sub", "sub")
            | ("std/prelude::Mul", "mul")
            | ("std/prelude::Div", "div")
            | ("std/prelude::Rem", "rem")
            | ("std/prelude::Pow", "pow")
    ) && !canonical_ord_method_scheme(signature)
        && !context.resolution.declared_method_value_scheme(signature)
    {
        return false;
    }
    (available_method_type(type_ref, &context)
        || (context.deferred_method_value && method_value_scheme(signature, &context)))
        && evidence
            .iter()
            .zip(&signature.constraint_identities)
            .all(|(selected, identity)| {
                identity
                    .as_ref()
                    .is_some_and(|identity| available_method_evidence(selected, identity, &context))
            })
}

pub(super) fn method_value_scheme(
    signature: &TopLevelPureFunction,
    context: &PureExpressionContext<'_>,
) -> bool {
    standard_method_value_scheme(signature)
        || context.resolution.declared_method_value_scheme(signature)
}

/// Bounded dictionary-only alias schemes. Their source signature is the
/// canonical Prelude contract also checked by the native method-value ABI.
/// User traits and method-owned constraints require their own signature proof.
pub(super) fn standard_method_value_scheme(signature: &TopLevelPureFunction) -> bool {
    if canonical_ord_method_scheme(signature) {
        return true;
    }
    let Some(identity) = &signature.trait_identity else {
        return false;
    };
    signature.constraints.len() == 1
        && signature.constraint_identities.as_slice() == [Some(identity.clone())]
        && signature.type_parameters.iter().all(|p| p.arity == 0)
        && matches!(
            (identity.as_str(), signature.trait_method.as_deref()),
            ("std/prelude::Eq", Some("eq"))
                | ("std/prelude::Add", Some("add"))
                | ("std/prelude::Sub", Some("sub"))
                | ("std/prelude::Mul", Some("mul"))
                | ("std/prelude::Div", Some("div"))
                | ("std/prelude::Rem", Some("rem"))
                | ("std/prelude::Pow", Some("pow"))
        )
}

/// Ord has a value-kind primary parameter and an Ordering result. Its trusted
/// Prelude signature, rather than a same-named source declaration or the number
/// of arrows in an implementation, certifies the method value's full type.
fn canonical_ord_value_type(signature: &TopLevelPureFunction) -> Option<TypedType> {
    if signature.constraint_identities.as_slice() != [Some("std/prelude::Ord".into())]
        || signature.constraints.len() != 1
        || signature.type_parameters.iter().any(|p| p.arity != 0)
    {
        return None;
    }
    let [argument] = signature.constraints[0].arguments.as_slice() else {
        return None;
    };
    if typed_type_contains_hole(argument) {
        return None;
    }
    let method = crate::prelude::trait_method_by_canonical("std/prelude::Ord::compare")?;
    let declared = crate::prelude::trait_method_signature(method);
    let [parameter] = declared.type_parameters.as_slice() else {
        return None;
    };
    let substitutions = BTreeMap::from([(parameter.name.clone(), argument.clone())]);
    let value = declared
        .parameters
        .into_iter()
        .rev()
        .fold(declared.result, |result, parameter| TypedType::Function {
            parameter: Box::new(parameter),
            result: Box::new(result),
        });
    Some(substitute_type_parameters(&value, &substitutions))
}

fn canonical_ord_method_scheme(signature: &TopLevelPureFunction) -> bool {
    signature.trait_identity.as_deref() == Some("std/prelude::Ord")
        && signature.trait_method.as_deref() == Some("compare")
        && canonical_ord_value_type(signature).is_some_and(|expected| {
            signature
                .parameters
                .iter()
                .rev()
                .fold(signature.result.clone(), |result, parameter| {
                    TypedType::Function {
                        parameter: Box::new(parameter.clone()),
                        result: Box::new(result),
                    }
                })
                == expected
        })
}

pub(super) fn method_factory_alias(
    signature: &TopLevelPureFunction,
    context: &PureExpressionContext<'_>,
) -> bool {
    signature.trait_identity.is_none()
        && signature.parameters.is_empty()
        && !signature.constraints.is_empty()
        && (signature.type_parameters.iter().all(|p| p.arity == 0)
            || matches!(signature.constraint_identities.first(), Some(Some(identity))
                if context.resolution.declared_method_factory_trait(identity)))
        && matches!(signature.constraint_identities.first(), Some(Some(identity)) if (signature.constraints.len() == 1 && matches!(identity.as_str(),
            "std/prelude::Eq" | "std/prelude::Add" | "std/prelude::Sub"
            | "std/prelude::Mul" | "std/prelude::Div" | "std/prelude::Rem" | "std/prelude::Pow"))
            || context.resolution.declared_method_factory_trait(identity)
            || (identity == "std/prelude::Ord"
                && canonical_ord_value_type(signature).as_ref() == Some(&signature.result)))
}

fn available_method_evidence(
    selected: &crate::TypedCallEvidence,
    trait_identity: &str,
    context: &PureExpressionContext<'_>,
) -> bool {
    use crate::TypedInstanceEvidence;
    match &selected.evidence {
        TypedInstanceEvidence::Parameter { .. } => {
            context.available_method_parameter(selected, trait_identity)
        }
        TypedInstanceEvidence::Local {
            type_arguments,
            evidence_arguments,
            ..
        }
        | TypedInstanceEvidence::Imported {
            type_arguments,
            evidence_arguments,
            ..
        } => {
            selected
                .constraint
                .arguments
                .iter()
                .chain(type_arguments)
                .all(|ty| available_method_type(ty, context))
                && evidence_arguments.iter().all(|child| {
                    context
                        .trait_identity(&child.constraint.name)
                        .is_some_and(|identity| {
                            available_method_evidence(child, &identity, context)
                        })
                })
        }
        // Do not recapture a primitive dictionary's erased spelling as a
        // lexical binder. Conditional standard dictionaries need a separate
        // proof before their open type arguments enter this path.
        TypedInstanceEvidence::Standard { .. } => closed_method_evidence(selected, context),
    }
}

fn available_method_type(ty: &TypedType, context: &PureExpressionContext<'_>) -> bool {
    if closed_method_type(ty, context) {
        return true;
    }
    match ty {
        TypedType::Function { parameter, result } => {
            available_method_type(parameter, context) && available_method_type(result, context)
        }
        TypedType::Tuple { elements } => {
            elements.iter().all(|ty| available_method_type(ty, context))
        }
        TypedType::Record { closed, fields } => {
            *closed
                && fields
                    .iter()
                    .all(|f| available_method_type(&f.type_ref, context))
        }
        TypedType::Named { .. } | TypedType::ExternalNamed { .. } => {
            fn known(key: &SemanticTypeKey, context: &PureExpressionContext<'_>) -> bool {
                match key {
                    SemanticTypeKey::TypeParameter(id) => context
                        .lexical_type_parameters
                        .values()
                        .any(|available| available == id),
                    SemanticTypeKey::Adt { arguments, .. }
                    | SemanticTypeKey::Struct { arguments, .. }
                    | SemanticTypeKey::ExternalNominal { arguments, .. } => {
                        arguments.iter().all(|a| known(&a.key, context))
                    }
                    SemanticTypeKey::NamedGeneric { name, arguments } => {
                        crate::prelude::is_applied_type_constructor(name)
                            && arguments.iter().all(|a| known(&a.key, context))
                    }
                    SemanticTypeKey::Application {
                        constructor,
                        arguments,
                    } => {
                        known(&constructor.key, context)
                            && arguments.iter().all(|a| known(&a.key, context))
                    }
                    SemanticTypeKey::Tuple(elements) => elements.iter().all(|k| known(k, context)),
                    // This key does not retain whether its row is closed.
                    SemanticTypeKey::Record(_) => false,
                    _ => false,
                }
            }
            known(&context.semantic_value_from_typed_type(ty).key, context)
        }
        TypedType::TypeFunction { .. } => closed_type_function(ty, context, &[]),
        TypedType::TypeFunctionParameter { .. }
        | TypedType::Hole
        | TypedType::RequirementMerge { .. } => false,
    }
}

/// A closed method already has its primary dictionary. Preserve that method
/// value: eta-expanding all trait parameters would postpone a source method
/// body whose first stage returns a function. Generalized callables and method
/// constraints still need their separate dictionary-introduction stages.
fn closed_selected_method_value(
    value: &TypedExpr,
    signature: &TopLevelPureFunction,
    context: &PureExpressionContext<'_>,
) -> bool {
    let TypedExpr::Call {
        arguments,
        evidence,
        trait_dispatch: Some(dispatch),
        deferred_evidence_parameters,
        deferred_evidence_type_constructor_parameters,
        evidence_argument_index,
        type_ref,
        ..
    } = value
    else {
        return false;
    };
    arguments.is_empty()
        && !evidence.is_empty()
        && (dispatch.method_contract.is_none()
            || context.resolution.declared_method_value_scheme(signature))
        && deferred_evidence_parameters.is_empty()
        && deferred_evidence_type_constructor_parameters.is_empty()
        && evidence_argument_index.is_none()
        && signature.trait_identity.as_deref() == Some(dispatch.trait_identity.as_str())
        && signature.trait_method.as_deref() == Some(dispatch.method.as_str())
        && signature.constraint_identities.len() == evidence.len()
        && signature.constraint_identities[0].as_deref() == Some(dispatch.trait_identity.as_str())
        // A residual declaration binder is not a closed type, even if an
        // inferred substitution kept its spelling. Do not identify it with a
        // builtin of the same name after erasure; retain scheme abstraction.
        && !contains_unresolved_type_parameter(type_ref, &signature.type_parameters, &Default::default())
        && closed_method_type(type_ref, context)
        && evidence.iter().all(|selected| closed_method_evidence(selected, context))
}

fn closed_method_evidence(
    selected: &crate::TypedCallEvidence,
    context: &PureExpressionContext<'_>,
) -> bool {
    use crate::TypedInstanceEvidence;
    let (type_arguments, children) = match &selected.evidence {
        TypedInstanceEvidence::Local {
            type_arguments,
            evidence_arguments,
            ..
        }
        | TypedInstanceEvidence::Imported {
            type_arguments,
            evidence_arguments,
            ..
        }
        | TypedInstanceEvidence::Standard {
            type_arguments,
            evidence_arguments,
            ..
        } => (type_arguments, evidence_arguments),
        TypedInstanceEvidence::Parameter { .. } => return false,
    };
    selected
        .constraint
        .arguments
        .iter()
        .chain(type_arguments)
        .all(|ty| closed_method_type(ty, context))
        && children
            .iter()
            .all(|child| closed_method_evidence(child, context))
}

fn closed_type_function(
    ty: &TypedType,
    context: &PureExpressionContext<'_>,
    scopes: &[Vec<u32>],
) -> bool {
    match ty {
        TypedType::TypeFunction {
            parameter_kinds,
            body,
        } => {
            if parameter_kinds.is_empty() || parameter_kinds.iter().any(|kind| *kind != 0) {
                return false;
            }
            let mut nested = scopes.to_vec();
            nested.push(parameter_kinds.clone());
            closed_type_function(body, context, &nested)
        }
        TypedType::TypeFunctionParameter { depth, index } => scopes
            .iter()
            .rev()
            .nth(*depth as usize)
            .and_then(|scope| scope.get(*index as usize))
            .is_some_and(|kind| *kind == 0),
        TypedType::Named { name, arguments } => {
            closed_method_type(
                &TypedType::Named {
                    name: name.clone(),
                    arguments: vec![],
                },
                context,
            ) && arguments
                .iter()
                .all(|argument| closed_type_function(argument, context, scopes))
        }
        TypedType::ExternalNamed {
            name,
            canonical,
            arguments,
        } => {
            closed_method_type(
                &TypedType::ExternalNamed {
                    name: name.clone(),
                    canonical: canonical.clone(),
                    arguments: vec![],
                },
                context,
            ) && arguments
                .iter()
                .all(|argument| closed_type_function(argument, context, scopes))
        }
        TypedType::Function { parameter, result } => {
            closed_type_function(parameter, context, scopes)
                && closed_type_function(result, context, scopes)
        }
        TypedType::Tuple { elements } => elements
            .iter()
            .all(|element| closed_type_function(element, context, scopes)),
        TypedType::Record { closed, fields } => {
            *closed
                && fields
                    .iter()
                    .all(|field| closed_type_function(&field.type_ref, context, scopes))
        }
        TypedType::RequirementMerge { operands } => operands
            .iter()
            .all(|operand| closed_type_function(operand, context, scopes)),
        TypedType::Hole => false,
    }
}

fn closed_method_type(ty: &TypedType, context: &PureExpressionContext<'_>) -> bool {
    match ty {
        TypedType::Function { parameter, result } => {
            closed_method_type(parameter, context) && closed_method_type(result, context)
        }
        TypedType::Tuple { elements } => elements.iter().all(|ty| closed_method_type(ty, context)),
        TypedType::Record { closed, fields } => {
            *closed
                && fields
                    .iter()
                    .all(|field| closed_method_type(&field.type_ref, context))
        }
        TypedType::Named { arguments, .. } | TypedType::ExternalNamed { arguments, .. } => {
            // Use the scoped semantic key so a binder named Int or Array is
            // never certified merely because it has a standard spelling.
            let value = context.semantic_value_from_typed_type(ty);
            let owner_is_closed = match &value.key {
                SemanticTypeKey::Adt { .. }
                | SemanticTypeKey::Struct { .. }
                | SemanticTypeKey::ExternalNominal { .. } => true,
                SemanticTypeKey::NamedGeneric { name, .. } => {
                    crate::prelude::is_applied_type_constructor(name)
                }
                SemanticTypeKey::Other => matches!(ty, TypedType::Named { name, .. }
                    if crate::prelude::type_constructor_arity(name).is_some()),
                _ => false,
            };
            owner_is_closed && arguments.iter().all(|ty| closed_method_type(ty, context))
        }
        TypedType::TypeFunction { .. } => closed_type_function(ty, context, &[]),
        TypedType::TypeFunctionParameter { .. }
        | TypedType::Hole
        | TypedType::RequirementMerge { .. } => false,
    }
}

/// Keep a constrained first-class callable's declared arity explicit. This
/// lets a generalized alias abstract its dictionaries after its value
/// parameters, including when the callable's result is itself a function.
fn abstract_callable_value(mut value: TypedExpr, arity: usize) -> TypedExpr {
    let TypedExpr::Call {
        arguments,
        callee_signature,
        deferred_evidence_parameters,
        deferred_evidence_type_constructor_parameters,
        evidence_argument_index,
        type_ref,
        origin,
        ..
    } = &mut value
    else {
        return value;
    };
    let origin = *origin;
    let mut parameters = Vec::new();
    // The abstracted parameters carry the alias's own binders. Record the
    // instantiation they prove, as an applied call does, so a backend can
    // check the referenced declaration against it.
    if let Some(signature) = callee_signature.as_mut().filter(|signature| {
        signature.instantiated_type_arguments.is_empty()
            && !signature.type_parameters.is_empty()
            && signature.parameters.len() == arity
    }) {
        let mut instantiated = BTreeMap::new();
        let mut actual = type_ref.clone();
        for template in &signature.parameters {
            let TypedType::Function { parameter, result } = actual else {
                break;
            };
            crate::typed::functions::infer_type_parameters(
                template,
                &parameter,
                &signature.type_parameters,
                &mut instantiated,
            );
            actual = *result;
        }
        crate::typed::functions::infer_type_parameters(
            &signature.result,
            &actual,
            &signature.type_parameters,
            &mut instantiated,
        );
        if let Some(selected) = signature
            .type_parameters
            .iter()
            .map(|parameter| instantiated.get(&parameter.name).cloned())
            .collect::<Option<Vec<_>>>()
        {
            signature.instantiated_type_arguments = selected;
        }
    }
    for index in 0..arity {
        let TypedType::Function { parameter, result } = type_ref.clone() else {
            return value;
        };
        let name = format!("__ssrg$partial${index}");
        arguments.push(TypedExpr::Variable {
            callable_signature: None,
            name: name.clone(),
            evidence: Vec::new(),
            type_ref: (*parameter).clone(),
            origin,
        });
        parameters.push(crate::TypedParameter::Named {
            name,
            type_ref: *parameter,
            origin,
        });
        *type_ref = *result;
    }
    deferred_evidence_parameters.clear();
    deferred_evidence_type_constructor_parameters.clear();
    *evidence_argument_index = None;
    let mut body_type = type_ref.clone();
    for parameter in parameters.into_iter().rev() {
        let crate::TypedParameter::Named { type_ref, .. } = &parameter else {
            unreachable!()
        };
        body_type = TypedType::Function {
            parameter: Box::new(type_ref.clone()),
            result: Box::new(body_type),
        };
        value = TypedExpr::Lambda {
            parameter,
            body: Box::new(value),
            type_ref: body_type.clone(),
            origin,
        };
    }
    value
}

pub(crate) fn type_application_with(
    expression: &SurfaceExpr,
    context: &PureExpressionContext<'_>,
    mut type_argument: impl FnMut(&SurfaceExpr, &PureExpressionContext<'_>) -> SurfaceExpressionAnalysis,
) -> SurfaceExpressionAnalysis {
    let (callee, argument_nodes) = flatten_application(expression);
    if let Some(construction) = namespace_struct::normalize(callee, &argument_nodes, context) {
        return type_argument(&construction, context);
    }
    let explicit_type_arguments = explicit_type_arguments(callee);
    if let SurfaceExpr::Member {
        receiver,
        field,
        field_span,
        ..
    } = callee
    {
        if context.target(callee.span()).is_none() {
            if let Some(owner) = context.type_target(receiver.span()) {
                if let Some(signature) = context.inherent_method_by_owner(owner, field) {
                    if explicit_type_arguments
                        .is_some_and(|written| written.len() == signature.type_parameters.len())
                    {
                        context
                            .resolution
                            .record_instantiated_method(callee.span(), &signature.symbol);
                    }
                    return type_known_application_with_explicit(
                        signature,
                        explicit_type_arguments,
                        *field_span,
                        &argument_nodes,
                        expression.span(),
                        context,
                        &mut type_argument,
                    );
                }
                return type_argument(callee, &context.without_expected());
            }
            let receiver_analysis = type_argument(receiver, &context.without_expected());
            if let Some(signature) =
                context.inherent_method(&receiver_analysis.semantic_type, field)
            {
                if explicit_type_arguments
                    .is_some_and(|written| written.len() == signature.type_parameters.len())
                {
                    context
                        .resolution
                        .record_instantiated_method(callee.span(), &signature.symbol);
                }
                let mut method_arguments = Vec::with_capacity(argument_nodes.len() + 1);
                method_arguments.push(receiver.as_ref());
                method_arguments.extend(argument_nodes);
                return type_known_application_with_explicit(
                    signature,
                    explicit_type_arguments,
                    *field_span,
                    &method_arguments,
                    expression.span(),
                    context,
                    &mut type_argument,
                );
            }
            let field_value = type_argument(callee, &context.without_expected());
            if matches!(
                application_argument_type_from_expr(&field_value.value),
                TypedType::Function { .. }
            ) {
                return type_function_expression_application(
                    callee,
                    field_value,
                    &argument_nodes,
                    expression.span(),
                    explicit_type_arguments,
                    context,
                    &mut type_argument,
                );
            }
        }
    }
    let callee_span = callee.span();
    if context.unproved_trait_operator(callee_span) {
        if argument_nodes.len() >= 2 {
            if let Some((operator, signature)) = context.trait_operator_method(callee_span) {
                // Check the real member's signature and dictionary stage in ABI
                // order, then retain source order for shared Core staging.
                let mut method_arguments = argument_nodes.clone();
                for (index, source) in operator.method_operand_sources.iter().enumerate() {
                    method_arguments[index] = argument_nodes[*source];
                }
                let mut analysis = type_known_application_with_explicit(
                    signature,
                    explicit_type_arguments,
                    callee_span,
                    &method_arguments,
                    expression.span(),
                    context,
                    &mut type_argument,
                );
                if !analysis.has_issues() {
                    if let TypedExpr::Call {
                        callee,
                        arguments,
                        trait_dispatch: Some(_),
                        ..
                    } = &mut analysis.value
                    {
                        *callee = operator.spelling.to_owned();
                        if operator.method_operand_sources == [1, 0] {
                            arguments.swap(0, 1);
                        }
                    }
                }
                return analysis;
            }
        }
        return type_trait_method_selection_error(
            &argument_nodes,
            expression.span(),
            PureCallIssue::TraitMethodNoMatch {
                callee: callee_span,
            },
            context,
        );
    }
    let mut signature = if let Some(target) = context
        .target(callee_span)
        .or_else(|| context.operator_target(callee_span))
    {
        let Some(signature) = context.callable_value(target) else {
            return type_unknown_application(callee, &argument_nodes, expression.span(), context);
        };
        signature
    } else if matches!(callee, SurfaceExpr::Name { .. }) {
        match select_trait_method_candidate(callee_span, &argument_nodes, context) {
            Some(Ok(signature)) => signature,
            Some(Err(issue)) => {
                return type_trait_method_selection_error(
                    &argument_nodes,
                    expression.span(),
                    issue,
                    context,
                );
            }
            None => {
                return type_unknown_application(
                    callee,
                    &argument_nodes,
                    expression.span(),
                    context,
                );
            }
        }
    } else {
        return type_unknown_application(callee, &argument_nodes, expression.span(), context);
    };

    if signature.symbol == "std/prelude:::" && explicit_type_arguments.is_none() {
        if let [head, tail] = argument_nodes.as_slice() {
            return super::cons::type_cons_with(
                head,
                tail,
                expression.span(),
                context,
                type_argument,
            );
        }
    }

    if argument_nodes.len() >= 2
        && seseragi_syntax::standard_trait_operator(&signature.symbol)
            .is_some_and(|operator| operator.method_operand_sources == [1, 0])
    {
        // Retain the method's established contextual inference order. This is
        // static checking only: Core receives source order and stages evaluation.
        signature.parameters.swap(0, 1);
        signature.semantic_parameters.swap(0, 1);
        let mut method_arguments = argument_nodes.clone();
        method_arguments.swap(0, 1);
        if let [value, function] = argument_nodes.as_slice() {
            if signature.symbol == ">>=" {
                if let Some(flat_map) = super::monad_do::UnfixedFlatMap::new(value, function) {
                    return type_lambda_flat_map(
                        flat_map,
                        signature,
                        explicit_type_arguments,
                        callee_span,
                        &method_arguments,
                        expression.span(),
                        context,
                        &mut type_argument,
                    );
                }
            }
        }
        let mut analysis = type_known_application_with_explicit(
            signature,
            explicit_type_arguments,
            callee_span,
            &method_arguments,
            expression.span(),
            context,
            type_argument,
        );
        restore_source_operands(&mut analysis, callee_span, &method_arguments);
        return analysis;
    }

    type_known_application_with_explicit(
        signature,
        explicit_type_arguments,
        callee_span,
        &argument_nodes,
        expression.span(),
        context,
        type_argument,
    )
}

/// Puts the operands of a call typed in method order back in source order. An
/// issue found inside an operand counts the arguments of its own call, unless
/// its expected type comes from this one, whose operator is `callee`.
fn restore_source_operands(
    analysis: &mut SurfaceExpressionAnalysis,
    callee: ByteSpan,
    operands: &[&SurfaceExpr],
) {
    if let TypedExpr::Call { arguments, .. } = &mut analysis.value {
        arguments.swap(0, 1);
    }
    let swapped = |index: &mut usize, explained: &mut ExplainedTypes| {
        if *index < 2 {
            *index = 1 - *index;
            if let Some(instantiation) = explained.instantiation_mut() {
                instantiation.swap_operands();
            }
        }
    };
    match &mut analysis.pure_call_issue {
        Some(PureCallIssue::ArgumentType {
            argument,
            index,
            explained,
            ..
        }) if operands.iter().any(|operand| operand.span() == *argument) => {
            swapped(index, explained);
        }
        Some(
            PureCallIssue::LambdaBodyTypeMismatch {
                expected_by: Some(by),
                explained,
                ..
            }
            | PureCallIssue::LambdaParameterTypeMismatch {
                expected_by: Some(by),
                explained,
                ..
            },
        ) => {
            if let Some(index) = by.parameter_of(callee) {
                swapped(index, explained);
            }
        }
        _ => {}
    }
    if let Some(ArrayIssue::ElementTypeMismatch {
        conflict: Some(conflict),
        ..
    }) = &mut analysis.array_issue
    {
        let SavedConflict {
            expected,
            explained,
            ..
        } = conflict.as_mut();
        if let Some(index) = expected.as_mut().and_then(|by| by.parameter_of(callee)) {
            swapped(index, explained);
        }
    }
}

/// Types `value >>= \\name -> body`. The value is typed before the lambda, so
/// whether its payload is fixed is known without typing either operand twice;
/// typing one twice would double the work at every step of a chain.
#[allow(clippy::too_many_arguments)]
fn type_lambda_flat_map(
    flat_map: super::monad_do::UnfixedFlatMap<'_>,
    mut signature: TopLevelPureFunction,
    explicit_type_arguments: Option<&[TypeRef]>,
    callee_span: ByteSpan,
    method_arguments: &[&SurfaceExpr],
    expression_span: ByteSpan,
    context: &PureExpressionContext<'_>,
    type_argument: &mut dyn FnMut(
        &SurfaceExpr,
        &PureExpressionContext<'_>,
    ) -> SurfaceExpressionAnalysis,
) -> SurfaceExpressionAnalysis {
    // A bare generic value such as `Nothing` waits for context as a lambda
    // does, which would put the lambda first. Source order types it first.
    let mut arguments = method_arguments.to_vec();
    let source_order = requires_callable_context(arguments[1], context);
    if source_order {
        signature.parameters.swap(0, 1);
        signature.semantic_parameters.swap(0, 1);
        arguments.swap(0, 1);
    }
    let mut latest_value = None;
    let mut unfixed_value: Option<Box<SurfaceExpressionAnalysis>> = None;
    let mut analysis = Box::new(type_known_application_with_explicit(
        signature,
        explicit_type_arguments,
        callee_span,
        &arguments,
        expression_span,
        context,
        |argument: &SurfaceExpr, argument_context: &PureExpressionContext<'_>| {
            if flat_map.is_function(argument) {
                unfixed_value = unfixed_value.take().or_else(|| latest_value.take());
                if unfixed_value.is_some() {
                    return super::monad_do::untyped_operand(argument.span());
                }
            }
            let analysis = type_argument(argument, argument_context);
            if flat_map.is_unfixed_value(argument, &analysis, context) {
                latest_value = Some(Box::new(analysis.clone()));
            }
            analysis
        },
    ));
    if let Some(value) = unfixed_value {
        drop(analysis);
        return flat_map.type_as_do(*value, expression_span, context);
    }
    if !source_order {
        restore_source_operands(&mut analysis, callee_span, method_arguments);
    }
    *analysis
}

pub(super) fn type_inherent_method_member(
    receiver: &SurfaceExpr,
    field: &str,
    field_span: ByteSpan,
    explicit_type_arguments: Option<&[TypeRef]>,
    span: ByteSpan,
    context: &PureExpressionContext<'_>,
) -> Option<SurfaceExpressionAnalysis> {
    let receiver_analysis = type_surface_expression(receiver, &context.without_expected());
    let signature = context.inherent_method(&receiver_analysis.semantic_type, field)?;
    if explicit_type_arguments
        .is_some_and(|written| written.len() == signature.type_parameters.len())
    {
        context
            .resolution
            .record_instantiated_method(span, &signature.symbol);
    }
    Some(type_known_application_with_explicit(
        signature,
        explicit_type_arguments,
        field_span,
        &[receiver],
        span,
        context,
        type_surface_expression,
    ))
}

pub(crate) fn type_known_application(
    signature: crate::typed::functions::TopLevelPureFunction,
    callee_span: ByteSpan,
    argument_nodes: &[&SurfaceExpr],
    expression_span: ByteSpan,
    context: &PureExpressionContext<'_>,
    type_argument: impl FnMut(&SurfaceExpr, &PureExpressionContext<'_>) -> SurfaceExpressionAnalysis,
) -> SurfaceExpressionAnalysis {
    type_known_application_with_explicit(
        signature,
        None,
        callee_span,
        argument_nodes,
        expression_span,
        context,
        type_argument,
    )
}

pub(crate) fn type_known_application_with_explicit(
    signature: crate::typed::functions::TopLevelPureFunction,
    explicit_type_arguments: Option<&[TypeRef]>,
    callee_span: ByteSpan,
    argument_nodes: &[&SurfaceExpr],
    expression_span: ByteSpan,
    context: &PureExpressionContext<'_>,
    mut type_argument: impl FnMut(&SurfaceExpr, &PureExpressionContext<'_>) -> SurfaceExpressionAnalysis,
) -> SurfaceExpressionAnalysis {
    let callee_signature = generic_call_signature(&signature);
    let explicit_instantiation = explicit_type_arguments.map(|arguments| {
        arguments
            .iter()
            .map(|argument| context.evidence_type(&context.semantic_value_from_type_ref(argument)))
            .collect::<Vec<_>>()
    });
    let declared_signature = explicit_type_arguments.map(|_| Box::new(signature.clone()));
    let (mut signature, explicit_issue) =
        instantiate_explicit_signature(signature, explicit_type_arguments, callee_span, context);
    let method_factory_alias = method_factory_alias(&signature, context);
    let declared_arity = signature.parameters.len();
    // Infer across the whole source application, including function-valued results.
    // Dictionary application still belongs immediately after the declared parameters.
    while let TypedType::Function { parameter, result } = signature.result.clone() {
        let (parameter_key, result_key) = match &signature.semantic_result {
            SemanticTypeKey::Function { parameter, result } => {
                (parameter.key.clone(), result.key.clone())
            }
            _ => (
                context.semantic_value_from_typed_type(&parameter).key,
                context.semantic_value_from_typed_type(&result).key,
            ),
        };
        signature.semantic_parameters.push(parameter_key);
        signature.parameters.push(*parameter);
        signature.result = *result;
        signature.semantic_result = result_key;
    }
    let mut analyses = (0..argument_nodes.len())
        .map(|_| None)
        .collect::<Vec<Option<SurfaceExpressionAnalysis>>>();
    let mut semantic_arguments = (0..argument_nodes.len())
        .map(|_| None)
        .collect::<Vec<Option<SemanticValueType>>>();
    let inferred_call = super::let_inference::infer_call_arguments(
        &signature,
        argument_nodes,
        context.expected(),
        context,
    );
    // A type parameter the argument types leave open, such as the Action of
    // `html.main<Action, C>` that only `IntoChildren<C, Action>` relates to
    // the children, is fixed by solving the constraints (spec 2.12, step 4).
    // Without an expected type, that solved result stands in for one.
    let solved_result = inferred_call
        .as_ref()
        .filter(|_| context.expected().is_none())
        .and_then(|call| {
            let result = call.result.clone()?;
            let arguments = call
                .arguments
                .iter()
                .cloned()
                .enumerate()
                .map(|(index, argument)| argument.map(|argument| (index, argument)))
                .collect::<Option<Vec<_>>>()?;
            let probe = instantiated_application_indexed(
                &signature,
                None,
                argument_nodes.len(),
                &arguments,
                &|value| context.evidence_type(value),
                &context.prelude_never(),
                &|value, other| fixed_by(value, other, context),
            );
            signature
                .type_parameters
                .iter()
                .any(|parameter| !probe.resolved_type_parameters.contains(&parameter.name))
                .then_some(result)
        });
    let expected_application = context.expected().or(solved_result.as_ref());
    let inferred_arguments = inferred_call.map(|call| call.arguments);
    let failure_successes = super::let_inference::infer_failure_successes(
        &signature,
        argument_nodes,
        inferred_arguments.as_deref().unwrap_or_default(),
        expected_application,
        context,
    );
    // Arguments that need a callable context wait for the others. Among them,
    // an unannotated lambda goes last: in `filter (\x -> x > 2) (map f xs)`,
    // the `map` call also waits, and only its result fixes `x`. A `pure 3`
    // comes between: `x` fixes its Applicative in `pure f <*> x`, and it fixes
    // the parameter in `pure (\x -> x + 1) <*> pure 3`.
    // A record literal waits for calls: in `second { y: 1 } (second r rows)`,
    // `{ y: 1 }` alone would fix a type that `rows` may not have.
    let mut argument_order = argument_nodes
        .iter()
        .enumerate()
        .map(|(index, argument)| {
            let stage = if is_unannotated_lambda(argument) {
                4
            } else if requires_callable_context(argument, context) {
                3
            } else if leaves_applicative_open(argument, context) {
                2
            } else if waits_for_calls(&signature, argument_nodes, index) {
                1
            } else {
                0
            };
            (stage, index)
        })
        .collect::<Vec<_>>();
    argument_order.sort();
    let argument_order = argument_order
        .into_iter()
        .map(|(_, index)| index)
        .collect::<Vec<_>>();
    // An argument that is a call whose own type arguments stay open, as
    // `effects.fail "x"` in `map (\_: Unit -> 0) (effects.fail "x")`, is typed
    // once more after the others, which may fix them. An Effect body gives that
    // call the success type `Never` at first, which would reject the others. It
    // still comes before a callback, whose parameter takes that type.
    let mut argument_order = std::collections::VecDeque::from(argument_order);
    let mut retried = std::collections::BTreeSet::new();
    while let Some(index) = argument_order.pop_front() {
        let argument = argument_nodes[index];
        let indexed_arguments = semantic_arguments
            .iter()
            .enumerate()
            .filter_map(|(index, argument)| argument.clone().map(|argument| (index, argument)))
            .collect::<Vec<_>>();
        let mut partial_application = instantiated_application_indexed(
            &signature,
            expected_application,
            argument_nodes.len(),
            &indexed_arguments,
            &|value| context.evidence_type(value),
            &context.prelude_never(),
            &|value, other| fixed_by(value, other, context),
        );
        refine_collection_parameters(&mut partial_application, &signature, context);
        for parameter in &mut partial_application.parameters {
            *parameter = context.hydrate_callable_parameter(parameter.clone(), callee_span);
        }
        let expected = partial_application
            .parameters
            .get(index)
            .cloned()
            .filter(|expected| {
                !is_unresolved_parameter_expectation(
                    &expected.type_ref,
                    &signature.type_parameters,
                    &partial_application.resolved_type_parameters,
                )
            })
            .map(|mut expected| {
                mask_unresolved_semantic_type_parameters(
                    &mut expected,
                    &signature.type_parameters,
                    &partial_application.resolved_type_parameters,
                );
                // What an earlier argument leaves open, this one may fix. A
                // function still needs a type for its parameters.
                if requires_callable_context(argument, context) {
                    expected
                } else {
                    open_positions_as_holes(&expected, context)
                }
            })
            .filter(|expected| expected.type_ref != TypedType::Hole);
        let inferred = inferred_arguments
            .as_ref()
            .and_then(|arguments| arguments.get(index))
            .and_then(|argument| argument.clone());
        // This argument may widen what the earlier ones decided.
        let offers_more_services = inferred.is_none()
            && signature.parameters.get(index).is_some_and(|template| {
                widens_services(
                    template,
                    &signature.type_parameters,
                    &partial_application.widening_type_parameters,
                )
            });
        let reopened = expected.clone().map(|mut expected| {
            if let Some(template) = signature.parameters.get(index) {
                reopen_widened_channels(
                    template,
                    &mut expected,
                    &signature.type_parameters,
                    &partial_application.widening_type_parameters,
                    if offers_more_services && is_probing_services() {
                        ReopenedServices::All
                    } else {
                        ReopenedServices::Empty
                    },
                );
                reopen_annotated_parameters(
                    template,
                    &mut expected,
                    &signature.type_parameters,
                    &partial_application.widening_type_parameters,
                    &annotated_parameters(argument),
                );
            }
            expected
        });
        let narrower = expected.filter(|expected| {
            inferred.is_none()
                && !is_effect_or_stream(&expected.type_ref)
                && reopened.as_ref() != Some(expected)
        });
        // A declared type without type parameters is already whole. The solved
        // type of `[{ y: 1 }]` would lose the optional field that it declares.
        let declared = reopened
            .as_ref()
            .filter(|expected| {
                !typed_type_contains_hole(&expected.type_ref)
                    && signature.parameters.get(index) == Some(&expected.type_ref)
            })
            .cloned();
        let is_declared = declared.is_some();
        let declared_type = declared_type::argument(
            &signature,
            index,
            context.declared.as_deref().or_else(|| {
                context
                    .expected()
                    .filter(|_| !context.expected_may_change)
                    .map(|expected| &expected.type_ref)
            }),
        );
        let inferred = match (inferred, &reopened, &declared_type) {
            (Some(inferred), Some(reopened), Some(declared)) => Some(
                declared_type::with_declared_fields(inferred, reopened, declared),
            ),
            (inferred, _, _) => inferred,
        };
        let expected = declared
            .or(inferred)
            .or(reopened)
            .or_else(|| {
                lambda_expectation_with_holes(
                    &signature,
                    index,
                    argument,
                    argument_nodes.len(),
                    expected_application,
                    context,
                )
            })
            .map(|expected| {
                fill_open_lambda_expectation(
                    expected,
                    &signature,
                    index,
                    argument,
                    argument_nodes.len(),
                    expected_application,
                    context,
                )
            });
        let expected = fill_from_annotated_lambdas(
            expected,
            &signature,
            index,
            argument_nodes,
            &semantic_arguments,
            context,
        );
        let expected = expected.filter(|expected| {
            !needs_other_services(argument, expected, offers_more_services, context)
        });
        let expected = match narrower {
            Some(narrower) if needs_known_services(argument, &expected, &narrower, context) => {
                Some(narrower)
            }
            _ => expected,
        };
        let expected = match &failure_successes[index] {
            Some(success) => Some(expect_success(expected, success, context)),
            None => expected,
        };
        let argument_context = if is_declared {
            context.with_expected(expected)
        } else {
            context
                .with_open_expected(expected)
                .with_declared(declared_type)
        };
        let analysis = type_argument(argument, &argument_context);
        let retry_position = if has_open_type_arguments(&analysis, argument) {
            argument_order.len()
        } else if failure_successes[index].is_none()
            && crate::typed::effect_body::is_effect_failure(argument, context.resolution)
        {
            argument_order
                .iter()
                .position(|index| requires_callable_context(argument_nodes[*index], context))
                .unwrap_or(argument_order.len())
        } else {
            0
        };
        if retry_position > 0 && retried.insert(index) {
            argument_order.insert(retry_position, index);
            continue;
        }
        semantic_arguments[index] = Some(SemanticValueType {
            type_ref: application_argument_type_from_expr(&analysis.value),
            key: analysis.semantic_type.clone(),
        });
        analyses[index] = Some(analysis);
    }
    let indexed_arguments = semantic_arguments
        .iter()
        .enumerate()
        .filter_map(|(index, argument)| argument.clone().map(|argument| (index, argument)))
        .collect::<Vec<_>>();
    let mut application = instantiated_application_indexed(
        &signature,
        expected_application,
        argument_nodes.len(),
        &indexed_arguments,
        &|value| context.evidence_type(value),
        &context.prelude_never(),
        &|value, other| fixed_by(value, other, context),
    );
    refine_collection_parameters(&mut application, &signature, context);
    for parameter in &mut application.parameters {
        *parameter = context.hydrate_callable_parameter(parameter.clone(), callee_span);
    }
    // A constructor application such as `Right 7` typed before a later
    // argument fixed its other type arguments, as in
    // `deferreds.complete (Right 7) gate`, keeps them open. When that is the
    // only disagreement, type it again against the parameter the whole call
    // now fixes.
    for _ in 0..argument_nodes.len() {
        let arguments = analyses
            .iter()
            .map(|analysis| analysis.as_ref().expect("typed argument").value.clone())
            .collect::<Vec<_>>();
        let semantic = semantic_arguments
            .iter()
            .map(|argument| argument.clone().expect("typed argument"))
            .collect::<Vec<_>>();
        let Some(PureCallIssue::ArgumentType { index, .. }) = call_issue(
            callee_span,
            application.parameters.len(),
            &application.parameters,
            argument_nodes,
            &arguments,
            &semantic,
        ) else {
            break;
        };
        // A call such as `keep (Left 1) (Left 2)` keeps a part of its type open
        // in the same way. One with a problem of its own is not typed again, so
        // that the work does not double at every level of nesting.
        let retypes = |index: usize| {
            retypes_against_expected(argument_nodes[index], context)
                || analyses[index]
                    .as_ref()
                    .is_some_and(|analysis| !analysis.has_issues() && is_open(analysis, context))
        };
        let retype_mismatched = application
            .parameters
            .get(index)
            .cloned()
            .filter(|expected| {
                retypes(index)
                    && !is_unresolved_parameter_expectation(
                        &expected.type_ref,
                        &signature.type_parameters,
                        &application.resolved_type_parameters,
                    )
                    && !contains_type_parameter(
                        &expected.type_ref,
                        &open_parameters(&signature, &application),
                    )
            })
            .map(|expected| (index, expected));
        // The constructor may instead be an earlier argument whose open type
        // argument the mismatched later argument fixes, as in
        // `same (Right 1) (parse text)`. Retype it against what the other
        // arguments alone decide.
        let Some((index, expected)) = retype_mismatched.or_else(|| {
            (0..argument_nodes.len())
                .filter(|other| *other != index)
                .filter(|other| retypes(*other))
                .find_map(|other| {
                    let others = semantic_arguments
                        .iter()
                        .enumerate()
                        .filter(|(position, _)| *position != other)
                        .filter_map(|(position, argument)| {
                            argument.clone().map(|argument| (position, argument))
                        })
                        .collect::<Vec<_>>();
                    let mut without = instantiated_application_indexed(
                        &signature,
                        expected_application,
                        argument_nodes.len(),
                        &others,
                        &|value| context.evidence_type(value),
                        &context.prelude_never(),
                        &|value, other| fixed_by(value, other, context),
                    );
                    refine_collection_parameters(&mut without, &signature, context);
                    let expected = context.hydrate_callable_parameter(
                        without.parameters.get(other)?.clone(),
                        callee_span,
                    );
                    (!is_unresolved_parameter_expectation(
                        &expected.type_ref,
                        &signature.type_parameters,
                        &without.resolved_type_parameters,
                    ) && !contains_type_parameter(
                        &expected.type_ref,
                        &open_parameters(&signature, &without),
                    ))
                    .then_some((other, expected))
                })
        }) else {
            break;
        };
        let analysis = type_argument(
            argument_nodes[index],
            &context.with_expected(Some(expected)),
        );
        let retyped = SemanticValueType {
            type_ref: application_argument_type_from_expr(&analysis.value),
            key: analysis.semantic_type.clone(),
        };
        if analysis.pure_call_issue.is_some()
            || semantic_arguments[index].as_ref() == Some(&retyped)
        {
            break;
        }
        semantic_arguments[index] = Some(retyped);
        analyses[index] = Some(analysis);
        let indexed_arguments = semantic_arguments
            .iter()
            .enumerate()
            .filter_map(|(index, argument)| argument.clone().map(|argument| (index, argument)))
            .collect::<Vec<_>>();
        application = instantiated_application_indexed(
            &signature,
            expected_application,
            argument_nodes.len(),
            &indexed_arguments,
            &|value| context.evidence_type(value),
            &context.prelude_never(),
            &|value, other| fixed_by(value, other, context),
        );
        refine_collection_parameters(&mut application, &signature, context);
        for parameter in &mut application.parameters {
            *parameter = context.hydrate_callable_parameter(parameter.clone(), callee_span);
        }
    }
    // `Right 7` can have any failure, so `fromEither (Right 7)` fails with
    // nothing. Type it again at the widening minimum of the result (spec 2.12).
    if argument_nodes.len() == signature.parameters.len() {
        let mut defaulted = false;
        for (index, argument) in argument_nodes.iter().enumerate() {
            let Some(expected) = analyses[index]
                .as_ref()
                .filter(|analysis| !analysis.has_issues() && is_open(analysis, context))
                .and_then(|_| {
                    let arguments = semantic_arguments.iter().flatten().collect::<Vec<_>>();
                    widening_minimum_argument(&signature, &arguments, index, context)
                })
            else {
                continue;
            };
            let analysis = type_argument(argument, &context.with_expected(Some(expected)));
            if analysis.has_issues() {
                continue;
            }
            semantic_arguments[index] = Some(SemanticValueType {
                type_ref: application_argument_type_from_expr(&analysis.value),
                key: analysis.semantic_type.clone(),
            });
            analyses[index] = Some(analysis);
            defaulted = true;
        }
        if defaulted {
            let indexed_arguments = semantic_arguments
                .iter()
                .enumerate()
                .filter_map(|(index, argument)| argument.clone().map(|argument| (index, argument)))
                .collect::<Vec<_>>();
            application = instantiated_application_indexed(
                &signature,
                expected_application,
                argument_nodes.len(),
                &indexed_arguments,
                &|value| context.evidence_type(value),
                &context.prelude_never(),
                &|value, other| fixed_by(value, other, context),
            );
            refine_collection_parameters(&mut application, &signature, context);
            for parameter in &mut application.parameters {
                *parameter = context.hydrate_callable_parameter(parameter.clone(), callee_span);
            }
        }
    }
    application.result = context.hydrate_semantic_value(application.result);
    let mut child_analyses = analyses
        .into_iter()
        .map(|analysis| analysis.expect("every application argument is typed"))
        .collect::<Vec<_>>();
    for (index, (child, argument)) in child_analyses.iter_mut().zip(argument_nodes).enumerate() {
        record_expected_source(
            child,
            argument,
            TypeSource::Parameter {
                callee: callee_span,
                index,
            },
        );
    }
    let by_arguments = application_by_arguments(
        &signature,
        &application,
        expected_application,
        &semantic_arguments,
        callee_span,
        context,
    );
    let expected_application = if let Some(by_arguments) = by_arguments {
        application = by_arguments;
        None
    } else {
        expected_application
    };
    // An argument may be typed before the call fixes the parameter: the `B` of
    // `map narrow rows` comes from the expected result.
    for (index, ((child, known), parameter)) in child_analyses
        .iter_mut()
        .zip(&mut semantic_arguments)
        .zip(&application.parameters)
        .enumerate()
    {
        let declared = signature.parameters.get(index);
        if super::hidden_fields::take_fixed_type(child, parameter, declared) {
            *known = Some(parameter.clone());
        }
    }
    let arguments = child_analyses
        .iter()
        .map(|analysis| analysis.value.clone())
        .collect::<Vec<_>>();
    let semantic_arguments = semantic_arguments
        .into_iter()
        .map(|argument| argument.expect("every application argument has a semantic type"))
        .collect::<Vec<_>>();
    let mut issue = explicit_issue.or_else(|| {
        call_issue(
            callee_span,
            application.parameters.len(),
            &application.parameters,
            argument_nodes,
            &arguments,
            &semantic_arguments,
        )
    });
    let open = open_parameters(&signature, &application);
    if let Some(PureCallIssue::ArgumentType {
        index, explained, ..
    }) = &mut issue
    {
        explain_value(
            explained,
            argument_nodes[*index],
            &semantic_arguments[*index],
            context,
        );
        if let Some(declared) = declared_parameter(&signature, *index) {
            explained.mark_open(declared, &open);
        }
    }
    let generic = declared_signature.as_deref().unwrap_or(&signature);
    if !generic.type_parameters.is_empty() {
        let call = GenericCall {
            callee: callee_span,
            signature: generic,
            application: &application,
            open: &open,
            arguments: argument_nodes,
            argument_types: &semantic_arguments,
            explicit: explicit_type_arguments.is_some(),
        };
        call.explain(&mut issue, context);
        for (index, child) in child_analyses.iter_mut().enumerate() {
            call.explain_argument(index, child, context);
        }
    }
    let computed_argument_issue = child_analyses
        .iter()
        .filter(|child| child.prioritize_computed_argument_issue)
        .filter_map(|child| child.pure_call_issue.as_ref())
        .find(|issue| matches!(issue, PureCallIssue::ArgumentType { .. }))
        .cloned();
    let prioritize_computed_argument_issue = issue.is_none() && computed_argument_issue.is_some();
    if prioritize_computed_argument_issue {
        // Preserve a computed callee's precise argument error through an enclosing
        // constrained call, leaving ordinary-call diagnostic priority intact.
        issue = computed_argument_issue;
    }
    if issue.is_none() && !context.recursive_groups.is_empty() {
        // Infer the callback expectation from the other arguments. A recursive
        // member's own scheme must not erase a more specific expectation.
        let other_arguments = indexed_arguments
            .iter()
            .filter(|(index, _)| {
                let mut value = argument_nodes[*index];
                while let SurfaceExpr::Grouped { value: inner, .. } = value {
                    value = inner;
                }
                !context.is_recursive_member(value.span())
            })
            .cloned()
            .collect::<Vec<_>>();
        let callback_application = instantiated_application_indexed(
            &signature,
            expected_application,
            argument_nodes.len(),
            &other_arguments,
            &|value| context.evidence_type(value),
            &context.prelude_never(),
            &|value, other| fixed_by(value, other, context),
        );
        for (argument, parameter) in argument_nodes.iter().zip(&callback_application.parameters) {
            let mut value = *argument;
            while let SurfaceExpr::Grouped { value: inner, .. } = value {
                value = inner;
            }
            if let Some(found) =
                context.recursive_call_issue(value.span(), &[], &parameter.type_ref)
            {
                issue = Some(found);
                break;
            }
        }
    }
    if issue.is_none() {
        issue = context.recursive_call_issue(
            callee_span,
            &semantic_arguments
                .iter()
                .map(|v| v.type_ref.clone())
                .collect::<Vec<_>>(),
            &instantiated_application_result_type(&application, arguments.len()),
        );
    }
    // An invalid argument cannot supply reliable type-parameter evidence.
    // Preserve its primary diagnostic instead of cascading into an unresolved
    // callable-result diagnostic during recovery.
    if issue.is_none() && child_analyses.iter().all(|child| !child.has_issues()) {
        let callable_result = instantiated_application_result_type(&application, arguments.len());
        if matches!(callable_result, TypedType::Function { .. })
            && contains_unresolved_type_parameter(
                &callable_result,
                &signature.type_parameters,
                &application.resolved_type_parameters,
            )
        {
            issue = Some(PureCallIssue::CallableTypeUnresolved {
                callee: expression_span,
            });
        }
    }
    // Inferred primitive keys must reach dictionary matching without being
    // recaptured by a same-name lexical nominal declaration.
    for (constraint, inferred) in application
        .constraints
        .iter_mut()
        .zip(&application.evidence_constraints)
    {
        constraint.arguments = inferred
            .arguments
            .iter()
            .map(|argument| {
                crate::typed::call_evidence::preserve_evidence_identity(
                    &without_trailing_holes(argument),
                    context.resolution,
                )
            })
            .collect();
    }
    let saturated = arguments.len() >= declared_arity;
    let concrete_partial_constraints = !saturated
        && signature.trait_identity.is_none()
        && !application.constraints.is_empty()
        && application.constraints.iter().all(|constraint| {
            constraint.arguments.iter().all(|argument| {
                !contains_unresolved_type_parameter(
                    argument,
                    &signature.type_parameters,
                    &application.resolved_type_parameters,
                )
            })
        });
    let scoped_partial_evidence = (!saturated
        && signature.trait_identity.is_none()
        && !application.constraints.is_empty()
        && !concrete_partial_constraints)
        .then(|| {
            context
                .select_call_evidence(&application.constraints, &application.constraint_identities)
                .ok()
                .filter(|evidence| {
                    evidence.iter().all(|item| {
                        matches!(
                            item.evidence,
                            crate::TypedInstanceEvidence::Parameter { .. }
                        )
                    })
                })
        })
        .flatten();
    let invalid_argument = child_analyses.iter().any(|child| child.has_issues())
        || context.resolution.resolved().issues.iter().any(|issue| {
            matches!(issue.code.as_str(), "SES-N0001" | "SES-P0101" | "SES-P0102")
                && expression_span.start <= issue.primary.start
                && issue.primary.end <= expression_span.end
        });
    let has_unfixed_argument = |constraint: &crate::TypedConstraint| {
        selecting_arguments(constraint).iter().any(|argument| {
            contains_unresolved_type_parameter(
                argument,
                &signature.type_parameters,
                &application.resolved_type_parameters,
            )
        })
    };
    // Whether the outermost type is a type parameter that nothing fixed.
    let is_open = |type_ref: &TypedType| {
        mask_unresolved_type_parameters(
            type_ref,
            &signature.type_parameters,
            &application.resolved_type_parameters,
        ) == TypedType::Hole
    };
    let result_is_open = type_contains_unresolved(
        &application.result.type_ref,
        &|name| {
            signature
                .type_parameters
                .iter()
                .any(|parameter| parameter.name == name)
                && !application.resolved_type_parameters.contains(name)
        },
        false, // A hole in a partial type constructor is not a free type argument.
    );
    let requires_evidence = saturated
        || signature.trait_identity.is_some()
        || concrete_partial_constraints
        || scoped_partial_evidence.is_some();
    let mut evidence = if issue.is_none() && requires_evidence {
        match scoped_partial_evidence.map(Ok).unwrap_or_else(|| {
            if signature.trait_method.is_some() {
                context.select_trait_call_evidence(
                    &application.constraints,
                    &application.constraint_identities,
                )
            } else {
                context.select_call_evidence(
                    &application.constraints,
                    &application.constraint_identities,
                )
            }
        }) {
            Ok(evidence) => evidence,
            // An argument that failed to type-check cannot select an
            // instance. Its own error is the one to fix, so keep it instead.
            Err(_) if invalid_argument => Vec::new(),
            // `writerT.lift (Just 1)` needs `Monoid<W>` for a `W` that nothing
            // fixes. No instance can be missing for a type that is not known.
            // A constraint with a known part, such as the `Int` that is no
            // child of `html.div`, keeps its own error.
            Err(constraint)
                if saturated
                    && signature.trait_method.is_none()
                    && result_is_open
                    && selecting_arguments(&constraint).iter().all(&is_open) =>
            {
                issue = Some(PureCallIssue::AmbiguousTypeArguments {
                    call: expression_span,
                });
                Vec::new()
            }
            // `show (Right 1)` needs `Show<E>` for the failure of `Right`.
            Err(constraint)
                if needs_only_open_types(&constraint, context)
                    && open_argument(&semantic_arguments, context).is_some() =>
            {
                issue = open_argument(&semantic_arguments, context).map(|index| {
                    PureCallIssue::AmbiguousTypeArguments {
                        call: argument_nodes[index].span(),
                    }
                });
                Vec::new()
            }
            Err(constraint) => {
                issue = Some(PureCallIssue::MissingInstance {
                    scoped: context.scoped_evidence(),
                    callee: callee_span,
                    unfixed_arguments: has_unfixed_argument(&constraint),
                    constraint,
                });
                Vec::new()
            }
        }
    } else {
        Vec::new()
    };
    if issue.is_none() {
        if let Some(template) = foreign_template(context, &signature.symbol) {
            let mut bindings = BTreeMap::new();
            for (formal, actual) in template.parameters.iter().zip(&application.parameters) {
                infer_type_parameters(
                    formal,
                    &crate::typed::functions::evidence_type(actual),
                    &template.type_parameters,
                    &mut bindings,
                );
            }
            infer_type_parameters(
                &template.result,
                &crate::typed::functions::evidence_type(&application.result),
                &template.type_parameters,
                &mut bindings,
            );
            for parameter in &template.type_parameters {
                let value = bindings.get(&parameter.name);
                if parameter.arity != 0
                    || !value.is_some_and(|value| concrete_foreign_codec(value, context))
                {
                    issue = Some(PureCallIssue::ForeignGenericCodecRequired {
                        callee: callee_span,
                    });
                    break;
                }
                // Preserve canonical primitive type arguments where a caller
                // nominal or generic binder would recapture their display name.
                // The runtime codec continues to use the same scalar string ABI.
                let value = crate::typed::call_evidence::preserve_evidence_identity(
                    value.unwrap(),
                    context.resolution,
                );
                evidence.push(crate::TypedCallEvidence {
                    trait_identity: None,
                    constraint: crate::TypedConstraint {
                        name: "ForeignCodec".into(),
                        arguments: vec![value.clone()],
                    },
                    evidence: crate::TypedInstanceEvidence::Standard {
                        identity: "@seseragi/foreign-codec".into(),
                        type_arguments: vec![value],
                        evidence_arguments: Vec::new(),
                    },
                });
            }
        }
    }
    // A type argument still open once every value argument is known makes
    // the call ambiguous (spec 2.12). Constructors keep their payload-based
    // inference. An argument that is itself an ambiguous call already reports
    // the cause; its recovery type gives this call no evidence.
    if issue.is_none()
        && !invalid_argument
        && !semantic_arguments
            .iter()
            .any(|argument| typed_type_contains_hole(&argument.type_ref))
        && arguments.len() >= application.parameters.len()
        && !signature.type_parameters.is_empty()
        && !context
            .target(callee_span)
            .and_then(|target| context.resolution.symbol(target))
            .is_some_and(|symbol| symbol.kind == crate::SymbolKind::Constructor)
        && result_is_open
    {
        issue = Some(PureCallIssue::AmbiguousTypeArguments {
            call: expression_span,
        });
    }
    // `eitherT.run m` for a failed `m` results in `M<Either<E, A>>` with `M`
    // open. The error of `m` is the one to fix, so the result is a failed value
    // as well, not a type for a pattern or an operator to disagree with.
    let failed_argument = issue.is_none()
        && arguments.len() >= application.parameters.len()
        && semantic_arguments.iter().any(|argument| {
            argument.key == SemanticTypeKey::Invalid && typed_type_contains_hole(&argument.type_ref)
        })
        && is_open(&application.result.type_ref);
    let type_ref = if issue.is_none() && !failed_argument {
        instantiated_application_result_type(&application, arguments.len())
    } else {
        TypedType::Hole
    };
    let semantic_type = if issue.is_some() || failed_argument {
        SemanticTypeKey::Invalid
    } else if arguments.len() >= application.parameters.len() {
        application.result.key.clone()
    } else if arguments.is_empty() {
        // Dictionary-only callable selection retains its checked function
        // identity before any source value arguments are applied.
        application
            .parameters
            .iter()
            .rev()
            .fold(application.result.clone(), |result, parameter| {
                SemanticValueType::function(parameter.clone(), result)
            })
            .key
    } else {
        // A source partial retains its already checked parameter and result
        // identities. Erasing this chain to Other makes a canonical alias body
        // depend on structural display names at the next function boundary.
        application
            .parameters
            .iter()
            .skip(arguments.len())
            .rev()
            .fold(application.result.clone(), |result, parameter| {
                SemanticValueType::function(parameter.clone(), result)
            })
            .key
    };
    let deferred_evidence_parameters =
        if !evidence.is_empty() && !saturated && signature.trait_identity.is_none() {
            application
                .parameters
                .iter()
                .take(declared_arity)
                .skip(arguments.len())
                .map(|parameter| parameter.type_ref.clone())
                .collect()
        } else {
            Vec::new()
        };
    let deferred_evidence_type_constructor_parameters = if deferred_evidence_parameters.is_empty() {
        Vec::new()
    } else {
        signature
            .type_parameters
            .iter()
            .filter(|parameter| parameter.is_constructor())
            .map(|parameter| parameter.name.clone())
            .collect()
    };
    let mut result = SurfaceExpressionAnalysis::valid_with_semantic_type(
        TypedExpr::Call {
            callee: signature.symbol.clone(),
            callee_signature: if issue.is_none() {
                // The source checker has instantiated every method stage.
                // Preserve that complete returned type at a dictionary-only
                // alias use; host inference cannot recover a function-valued
                // result from an erased dictionary argument.
                let factory_signature = method_factory_alias
                    .then(|| {
                        let result = application
                            .parameters
                            .iter()
                            .take(arguments.len())
                            .rev()
                            .fold(type_ref.clone(), |result, parameter| TypedType::Function {
                                parameter: Box::new(context.evidence_type(parameter)),
                                result: Box::new(result),
                            });
                        (!typed_type_contains_hole(&result)).then_some(crate::TypedCallSignature {
                            type_parameters: Vec::new(),
                            parameters: Vec::new(),
                            result,
                            argument_types: Vec::new(),
                            instantiated_type_arguments: Vec::new(),
                        })
                    })
                    .flatten();
                let widened_signature = signature.trait_identity.as_ref().and_then(|_| {
                    widened_method_signature(&application, &arguments, &type_ref, context)
                });
                factory_signature
                    .or(callee_signature)
                    .or(widened_signature)
                    .map(|mut signature| {
                        let selected = explicit_instantiation.clone().or_else(|| {
                            signature
                                .type_parameters
                                .iter()
                                .map(|parameter| {
                                    application
                                        .instantiated_type_arguments
                                        .get(&parameter.name)
                                        .cloned()
                                })
                                .collect::<Option<Vec<_>>>()
                        });
                        if let Some(selected) = selected.filter(|selected| {
                            selected.len() == signature.type_parameters.len()
                                && selected
                                    .iter()
                                    .all(|value| !typed_type_contains_hole(value))
                        }) {
                            signature.instantiated_type_arguments = selected;
                        }
                        signature.argument_types = arguments
                            .iter()
                            .map(application_argument_type_from_expr)
                            .collect();
                        signature
                    })
            } else {
                None
            },
            arguments,
            evidence,
            deferred_evidence_parameters,
            deferred_evidence_type_constructor_parameters,
            evidence_argument_index: (argument_nodes.len() > declared_arity)
                .then_some(declared_arity),
            trait_dispatch: signature
                .trait_identity
                .clone()
                .zip(signature.trait_method.clone())
                .map(|(trait_identity, method)| crate::TypedTraitDispatch {
                    trait_identity,
                    method,
                    method_contract: (application.constraints.len() > 1).then(|| {
                        crate::TypedTraitMethodContract {
                            parameters: application
                                .parameters
                                .iter()
                                .take(declared_arity)
                                .map(|parameter| context.evidence_type(parameter))
                                .collect(),
                            constraints: application.constraints.clone(),
                            constraint_identities: application.constraint_identities.clone(),
                        }
                    }),
                    checked_parameters: checked_method_parameters(
                        &signature,
                        &application,
                        declared_arity,
                        context,
                    ),
                }),
            type_ref,
            origin: expression_span,
        },
        semantic_type,
    );
    result.pure_call_issue = issue;
    result.prioritize_computed_argument_issue = prioritize_computed_argument_issue;
    for child in child_analyses {
        result.merge_issues_from(child);
    }
    if !result.has_issues() {
        result.value = stage_available_method_application(
            result.value,
            &signature,
            instantiated_application_result_type(&application, 0),
            callee_span,
            context,
        );
    }
    result
}

/// A primary Parameter describes a method's complete value type, not its
/// implementation's source stages. Specialize the available dictionaries once
/// before applying source arguments, using the same checked value entry as a
/// saved method. Keep ordinary and unproved dictionary ABIs separate.
fn stage_available_method_application(
    call: TypedExpr,
    signature: &TopLevelPureFunction,
    method_type: TypedType,
    callee_span: ByteSpan,
    context: &PureExpressionContext<'_>,
) -> TypedExpr {
    let TypedExpr::Call {
        arguments,
        evidence,
        trait_dispatch: Some(dispatch),
        ..
    } = &call
    else {
        return call;
    };
    if arguments.is_empty()
        || dispatch.method_contract.is_none()
        // Operator resolution still has to restore source operand order
        // before the shared Core operator staging selects the method value.
        || context.operator_target(callee_span).is_some()
        || seseragi_syntax::standard_trait_operator(&signature.symbol).is_some()
        || !matches!(
            evidence.first().map(|selected| &selected.evidence),
            Some(crate::TypedInstanceEvidence::Parameter { .. })
        )
        || !context.resolution.declared_method_value_scheme(signature)
    {
        return call;
    }
    let mut value = call.clone();
    let TypedExpr::Call {
        arguments,
        callee_signature,
        deferred_evidence_parameters,
        deferred_evidence_type_constructor_parameters,
        evidence_argument_index,
        type_ref,
        origin,
        ..
    } = &mut value
    else {
        unreachable!()
    };
    arguments.clear();
    *callee_signature = None;
    deferred_evidence_parameters.clear();
    deferred_evidence_type_constructor_parameters.clear();
    *evidence_argument_index = None;
    *type_ref = method_type.clone();
    *origin = callee_span;
    if !available_selected_method_value(&value, signature, callee_span, context) {
        return call;
    }
    let TypedExpr::Call {
        arguments,
        type_ref,
        origin,
        ..
    } = call
    else {
        unreachable!()
    };
    let name = format!("__ssrg$method$call${}", callee_span.start);
    TypedExpr::Block {
        statements: vec![crate::TypedBlockStatement::Let {
            constraints: Vec::new(),
            constraint_identities: Vec::new(),
            type_parameters: Vec::new(),
            pattern: crate::TypedPattern::Binding {
                symbol: crate::SymbolId(u32::MAX),
                name: name.clone(),
                type_ref: method_type,
                origin: callee_span,
            },
            value,
            origin: callee_span,
        }],
        result: Box::new(TypedExpr::Call {
            callee: name,
            arguments,
            callee_signature: None,
            evidence: Vec::new(),
            deferred_evidence_parameters: Vec::new(),
            deferred_evidence_type_constructor_parameters: Vec::new(),
            evidence_argument_index: None,
            trait_dispatch: None,
            type_ref: type_ref.clone(),
            origin,
        }),
        type_ref,
        origin,
    }
}

pub(crate) fn explicit_type_arguments(expression: &SurfaceExpr) -> Option<&[TypeRef]> {
    match expression {
        SurfaceExpr::Name { type_arguments, .. } | SurfaceExpr::Member { type_arguments, .. } => {
            type_arguments.as_deref()
        }
        _ => None,
    }
}

/// Iterable and Reducible determine their element from the collection. Reuse
/// the same scoped/imported evidence selection as `for`, so
/// constructors infer element/key/value types without a collection-specific
/// array shortcut or a Map/Set-only inference rule.
fn refine_collection_parameters(
    application: &mut InstantiatedApplication,
    signature: &TopLevelPureFunction,
    context: &PureExpressionContext<'_>,
) {
    let mut substitutions = BTreeMap::new();
    // Operator selection consumes the identity-preserving evidence arguments,
    // rather than the display types substituted for source annotations.
    for constraint in &application.evidence_constraints {
        if let [left, right, output] = constraint.arguments.as_slice() {
            let selected = context.select_binary_operator_evidence(
                &constraint.name,
                left.clone(),
                right.clone(),
            );
            if let Ok((actual, _)) = selected {
                infer_type_parameters(
                    output,
                    &context.evidence_type(&actual),
                    &signature.type_parameters,
                    &mut substitutions,
                );
            }
        }
    }
    for (constraint, identity) in application
        .constraints
        .iter()
        .zip(&application.constraint_identities)
    {
        // An absent identity denotes the standard-operation fallback, exactly
        // as in select_function_call_evidence; named user traits stay distinct.
        if !matches!(constraint.name.as_str(), "Iterable" | "Reducible")
            || identity
                .as_deref()
                .is_some_and(|identity| identity != format!("std/prelude::{}", constraint.name))
        {
            continue;
        }
        let [collection, element] = constraint.arguments.as_slice() else {
            continue;
        };
        let Some(actual) =
            context.infer_standard_collection_element(&constraint.name, collection.clone())
        else {
            continue;
        };
        infer_type_parameters(
            element,
            &actual,
            &signature.type_parameters,
            &mut substitutions,
        );
    }
    // Html children already fix the event type: `html.div { children }` with
    // `children: Array<Html<Msg>>` builds an `Html<Msg>`. Only the Html,
    // Array and List instances name the Action, so String and Unit children
    // leave it open.
    for (constraint, identity) in application
        .constraints
        .iter()
        .zip(&application.constraint_identities)
    {
        if identity.as_deref() != Some("std/web/html::trait(IntoChildren)") {
            continue;
        }
        let [children, action] = constraint.arguments.as_slice() else {
            continue;
        };
        let Some(actual) = html_children_action(children) else {
            continue;
        };
        if contains_type_parameter(actual, &signature.type_parameters) {
            continue;
        }
        infer_type_parameters(
            action,
            actual,
            &signature.type_parameters,
            &mut substitutions,
        );
    }
    if substitutions.is_empty() {
        return;
    }
    // Collection evidence refines the source scheme, while expected-result
    // inference may already have attached an ADT key to a still-generic type.
    // Substitute the source type once and recover its matching scoped key;
    // rebuilding a type from that stale key can apply the ADT arguments twice.
    // An unchanged value already has its checked key, including primitives
    // whose display names now denote a different local nominal declaration.
    for parameter in &mut application.parameters {
        let refined = substitute_type_parameters(&parameter.type_ref, &substitutions);
        if refined != parameter.type_ref {
            *parameter = context.semantic_value_from_typed_type(&refined);
        }
    }
    let refined = substitute_type_parameters(&application.result.type_ref, &substitutions);
    if refined != application.result.type_ref {
        application.result = context.semantic_value_from_typed_type(&refined);
    }
    for constraint in application
        .constraints
        .iter_mut()
        .chain(&mut application.evidence_constraints)
    {
        for argument in &mut constraint.arguments {
            *argument = substitute_type_parameters(argument, &substitutions);
        }
    }
    application
        .resolved_type_parameters
        .extend(substitutions.into_keys());
}

/// The Action of `Html<Action>`, `Array<Html<Action>>` or
/// `List<Html<Action>>` children.
fn html_children_action(children: &TypedType) -> Option<&TypedType> {
    fn html_action(value: &TypedType) -> Option<&TypedType> {
        match value {
            TypedType::ExternalNamed {
                canonical,
                arguments,
                ..
            } if canonical == "std/web/html::Html" => match arguments.as_slice() {
                [action] => Some(action),
                _ => None,
            },
            _ => None,
        }
    }
    match children {
        TypedType::Named { name, arguments } if name == "Array" || name == "List" => {
            match arguments.as_slice() {
                [element] => html_action(element),
                _ => None,
            }
        }
        TypedType::ExternalNamed {
            canonical,
            arguments,
            ..
        } if canonical == "std/prelude::Array" || canonical == "std/prelude::List" => {
            match arguments.as_slice() {
                [element] => html_action(element),
                _ => None,
            }
        }
        _ => html_action(children),
    }
}

fn instantiate_explicit_signature(
    mut signature: TopLevelPureFunction,
    arguments: Option<&[TypeRef]>,
    callee: ByteSpan,
    context: &PureExpressionContext<'_>,
) -> (TopLevelPureFunction, Option<PureCallIssue>) {
    let Some(arguments) = arguments else {
        return (signature, None);
    };
    if arguments.len() != signature.type_parameters.len() {
        return (
            signature.clone(),
            Some(PureCallIssue::TypeArgumentArity {
                callee,
                expected: signature.type_parameters.len(),
                actual: arguments.len(),
            }),
        );
    }
    let substitutions = signature
        .type_parameters
        .iter()
        .zip(arguments)
        .map(|(parameter, argument)| {
            (
                parameter.name.clone(),
                context.semantic_value_from_type_ref(argument).type_ref,
            )
        })
        .collect::<BTreeMap<_, _>>();
    signature.parameters = signature
        .parameters
        .iter()
        .map(|parameter| {
            crate::typed::functions::substitute_type_parameters(parameter, &substitutions)
        })
        .collect();
    signature.result =
        crate::typed::functions::substitute_type_parameters(&signature.result, &substitutions);
    signature.constraints = signature
        .constraints
        .iter()
        .map(|constraint| crate::TypedConstraint {
            name: constraint.name.clone(),
            arguments: constraint
                .arguments
                .iter()
                .map(|argument| {
                    crate::typed::functions::substitute_type_parameters(argument, &substitutions)
                })
                .collect(),
        })
        .collect();
    signature.semantic_parameters = signature
        .parameters
        .iter()
        .map(|parameter| context.semantic_value_from_typed_type(parameter).key)
        .collect();
    signature.semantic_result = context
        .semantic_value_from_typed_type(&signature.result)
        .key;
    signature.type_parameters.clear();
    (signature, None)
}

/// The declared type of parameter `index`, counting on into a result that is
/// a function.
fn declared_parameter(signature: &TopLevelPureFunction, index: usize) -> Option<&TypedType> {
    if let Some(parameter) = signature.parameters.get(index) {
        return Some(parameter);
    }
    let mut result = &signature.result;
    for _ in signature.parameters.len()..index {
        let TypedType::Function { result: next, .. } = result else {
            return None;
        };
        result = next;
    }
    match result {
        TypedType::Function { parameter, .. } => Some(parameter),
        _ => None,
    }
}

/// The type parameters of `signature` that the call has not fixed. A fixed
/// one no longer occurs in the call's types, where its name can only mean a
/// type parameter around the call.
fn open_parameters(
    signature: &TopLevelPureFunction,
    application: &InstantiatedApplication,
) -> Vec<seseragi_syntax::TypeParameter> {
    signature
        .type_parameters
        .iter()
        .filter(|parameter| {
            !application
                .resolved_type_parameters
                .contains(&parameter.name)
        })
        .cloned()
        .collect()
}

// Like lambdas, operator sections need operand types from the other arguments
// before selecting their dictionary. This changes typing order, not execution order.
fn contains_type_parameter(
    type_ref: &TypedType,
    parameters: &[seseragi_syntax::TypeParameter],
) -> bool {
    match type_ref {
        TypedType::Named { name, arguments } => {
            parameters.iter().any(|parameter| parameter.name == *name)
                || arguments
                    .iter()
                    .any(|argument| contains_type_parameter(argument, parameters))
        }
        TypedType::ExternalNamed { arguments, .. } => arguments
            .iter()
            .any(|argument| contains_type_parameter(argument, parameters)),
        TypedType::Tuple { elements } => elements
            .iter()
            .any(|element| contains_type_parameter(element, parameters)),
        TypedType::Function { parameter, result } => {
            contains_type_parameter(parameter, parameters)
                || contains_type_parameter(result, parameters)
        }
        TypedType::Hole => true,
        _ => false,
    }
}

/// A constructor application or a bare constructor, such as `Right 7` or
/// `Nothing`, whose type arguments its own arguments may leave open.
fn waits_for_expected_type(expression: &SurfaceExpr, context: &PureExpressionContext<'_>) -> bool {
    if let SurfaceExpr::Grouped { value, .. } = expression {
        return waits_for_expected_type(value, context);
    }
    let (head, _) = flatten_application(expression);
    matches!(head, SurfaceExpr::Name { .. })
        && context
            .target(head.span())
            .is_some_and(|target| context.semantic_types().constructor(target).is_some())
}

/// An argument that a retype against the whole call's parameter can fix: a
/// constructor application, or a tuple or record literal holding one, as the
/// `Leaf` in `Node (Leaf, 1, Leaf)` whose type argument only the later `1`
/// decides.
fn retypes_against_expected(expression: &SurfaceExpr, context: &PureExpressionContext<'_>) -> bool {
    match expression {
        SurfaceExpr::Grouped { value, .. } => retypes_against_expected(value, context),
        SurfaceExpr::Tuple { elements, .. } => elements
            .iter()
            .any(|element| retypes_against_expected(element, context)),
        SurfaceExpr::Record { items, .. } => items
            .iter()
            .any(|item| retypes_against_expected(item.value(), context)),
        _ => waits_for_expected_type(expression, context),
    }
}

/// Adds what a later lambda's parameter annotations say about this argument,
/// as `\n: Int -> n + 1` says that the `Left "x"` mapped over holds an `Int`.
/// Typed on its own, `Left "x"` keeps the type parameter of `Left`, which the
/// annotation would not match.
///
/// Only an argument whose own parts may leave its type open takes the
/// annotation. It is typed once: typing it again after the lambda would double
/// the work at every level of nesting.
#[inline(never)]
fn fill_from_annotated_lambdas(
    expected: Option<SemanticValueType>,
    signature: &TopLevelPureFunction,
    index: usize,
    argument_nodes: &[&SurfaceExpr],
    typed_arguments: &[Option<SemanticValueType>],
    context: &PureExpressionContext<'_>,
) -> Option<SemanticValueType> {
    let argument = argument_nodes[index];
    if !leaves_type_open(argument, context) {
        return expected;
    }
    let mut annotated = BTreeMap::new();
    for (later, lambda) in argument_nodes.iter().enumerate() {
        if later != index && typed_arguments[later].is_none() {
            if let Some(template) = signature.parameters.get(later) {
                bind_annotations(lambda, template, signature, context, &mut annotated);
            }
        }
    }
    let Some(template) = signature
        .parameters
        .get(index)
        .filter(|_| !annotated.is_empty())
    else {
        return expected;
    };
    let resolved = annotated.keys().cloned().collect();
    // Masked before the annotations go in: an annotation may name a type
    // parameter of the caller that is spelled like one of this function's.
    let known = |template: &TypedType| {
        substitute_type_parameters(
            &mask_unresolved_type_parameters(template, &signature.type_parameters, &resolved),
            &annotated,
        )
    };
    let higher_kinded = matches!(template, TypedType::Named { name, arguments }
        if !arguments.is_empty()
            && signature.type_parameters.iter().any(|parameter| parameter.name == *name));
    let annotated_type = match template {
        // `F<A>` says nothing about `F`, so the value gives the constructor.
        TypedType::Named { arguments, .. } if higher_kinded => {
            let shape = expected
                .as_ref()
                .map(|expected| expected.type_ref.clone())
                .or_else(|| open_value_shape(argument, context));
            let Some(mut shape) = shape else {
                return expected;
            };
            let (TypedType::Named {
                arguments: slots, ..
            }
            | TypedType::ExternalNamed {
                arguments: slots, ..
            }) = &mut shape
            else {
                return expected;
            };
            let Some(offset) = slots.len().checked_sub(arguments.len()) else {
                return expected;
            };
            for (slot, argument) in slots[offset..].iter_mut().zip(arguments) {
                *slot = fill_holes(slot, &known(argument));
            }
            shape
        }
        template => known(template),
    };
    let filled = match &expected {
        Some(expected) => fill_holes(&expected.type_ref, &annotated_type),
        None => annotated_type,
    };
    if filled == TypedType::Hole
        || expected
            .as_ref()
            .is_some_and(|expected| expected.type_ref == filled)
    {
        return expected;
    }
    Some(context.semantic_value_from_typed_type(&filled))
}

/// Binds the type parameters that the annotations of a lambda given for
/// `template` fix, one parameter after another for a curried lambda.
fn bind_annotations(
    lambda: &SurfaceExpr,
    template: &TypedType,
    signature: &TopLevelPureFunction,
    context: &PureExpressionContext<'_>,
    bindings: &mut BTreeMap<String, TypedType>,
) {
    match (lambda, template) {
        (SurfaceExpr::Grouped { value, .. }, _) => {
            bind_annotations(value, template, signature, context, bindings);
        }
        (
            SurfaceExpr::Lambda {
                parameter, body, ..
            },
            TypedType::Function {
                parameter: expected,
                result,
            },
        ) => {
            if let Some(type_ref) = &parameter.type_ref {
                bind_expected(
                    expected,
                    &context.semantic_value_from_type_ref(type_ref).type_ref,
                    &signature.type_parameters,
                    bindings,
                );
            }
            bind_annotations(body, result, signature, context, bindings);
        }
        _ => {}
    }
}

/// The type constructor of a value that `leaves_type_open`, with every
/// argument a hole, as `Either<_, _>` for `Left "x"`. `None` when reading the
/// expression does not tell.
fn open_value_shape(
    expression: &SurfaceExpr,
    context: &PureExpressionContext<'_>,
) -> Option<TypedType> {
    let collection = |name: &str| TypedType::Named {
        name: name.to_owned(),
        arguments: vec![TypedType::Hole],
    };
    match expression {
        SurfaceExpr::Grouped { value, .. } => open_value_shape(value, context),
        SurfaceExpr::Array { .. } => Some(collection("Array")),
        SurfaceExpr::List { .. } => Some(collection("List")),
        SurfaceExpr::If {
            then_branch,
            else_branch,
            ..
        } => open_value_shape(then_branch, context)
            .or_else(|| open_value_shape(else_branch, context)),
        SurfaceExpr::Match { arms, .. } => arms
            .iter()
            .find_map(|arm| open_value_shape(&arm.body, context)),
        SurfaceExpr::Block { result, .. } => open_value_shape(result, context),
        SurfaceExpr::Struct {
            name, name_span, ..
        } => {
            let owner = context.type_target(*name_span)?;
            let structure = context.semantic_types().struct_type(owner)?;
            Some(TypedType::Named {
                name: name.clone(),
                arguments: vec![TypedType::Hole; structure.type_parameters.len()],
            })
        }
        _ if waits_for_expected_type(expression, context) => {
            let (head, arguments) = flatten_application(expression);
            let constructor = context.callable_value(context.target(head.span())?)?;
            (arguments.len() == constructor.parameters.len()).then(|| {
                mask_unresolved_type_parameters(
                    &constructor.result,
                    &constructor.type_parameters,
                    &Default::default(),
                )
            })
        }
        _ => None,
    }
}

/// A value whose own parts may not fix its whole type: a constructor such as
/// `Left "x"`, an empty array or list, or a form that holds or returns one.
fn leaves_type_open(expression: &SurfaceExpr, context: &PureExpressionContext<'_>) -> bool {
    match expression {
        SurfaceExpr::Grouped { value, .. } => leaves_type_open(value, context),
        SurfaceExpr::Array { elements, .. } | SurfaceExpr::List { elements, .. } => {
            elements.is_empty()
                || elements
                    .iter()
                    .any(|element| leaves_type_open(element, context))
        }
        SurfaceExpr::If {
            then_branch,
            else_branch,
            ..
        } => leaves_type_open(then_branch, context) || leaves_type_open(else_branch, context),
        SurfaceExpr::Match { arms, .. } => {
            arms.iter().any(|arm| leaves_type_open(&arm.body, context))
        }
        SurfaceExpr::Block { result, .. } => leaves_type_open(result, context),
        SurfaceExpr::Struct { items, .. } => items
            .iter()
            .any(|item| leaves_type_open(item.value(), context)),
        _ => retypes_against_expected(expression, context),
    }
}

pub(super) fn fill_holes(open: &TypedType, known: &TypedType) -> TypedType {
    match (open, known) {
        (TypedType::Hole, known) => known.clone(),
        (
            TypedType::Named { name, arguments },
            TypedType::Named {
                name: known_name,
                arguments: known_arguments,
            },
        ) if name == known_name && arguments.len() == known_arguments.len() => TypedType::Named {
            name: name.clone(),
            arguments: arguments
                .iter()
                .zip(known_arguments)
                .map(|(open, known)| fill_holes(open, known))
                .collect(),
        },
        (
            TypedType::ExternalNamed {
                name,
                canonical,
                arguments,
            },
            TypedType::ExternalNamed {
                canonical: known_canonical,
                arguments: known_arguments,
                ..
            },
        ) if canonical == known_canonical && arguments.len() == known_arguments.len() => {
            TypedType::ExternalNamed {
                name: name.clone(),
                canonical: canonical.clone(),
                arguments: arguments
                    .iter()
                    .zip(known_arguments)
                    .map(|(open, known)| fill_holes(open, known))
                    .collect(),
            }
        }
        (
            TypedType::Function { parameter, result },
            TypedType::Function {
                parameter: known_parameter,
                result: known_result,
            },
        ) => TypedType::Function {
            parameter: Box::new(fill_holes(parameter, known_parameter)),
            result: Box::new(fill_holes(result, known_result)),
        },
        (TypedType::Tuple { elements }, TypedType::Tuple { elements: known })
            if elements.len() == known.len() =>
        {
            TypedType::Tuple {
                elements: elements
                    .iter()
                    .zip(known)
                    .map(|(open, known)| fill_holes(open, known))
                    .collect(),
            }
        }
        (
            TypedType::Record { closed, fields },
            TypedType::Record {
                fields: known_fields,
                ..
            },
        ) => TypedType::Record {
            closed: *closed,
            fields: fields
                .iter()
                .map(|field| {
                    let known = known_fields.iter().find(|known| known.name == field.name);
                    crate::TypedRecordField {
                        type_ref: known.map_or_else(
                            || field.type_ref.clone(),
                            |known| fill_holes(&field.type_ref, &known.type_ref),
                        ),
                        ..field.clone()
                    }
                })
                .collect(),
        },
        (open, _) => open.clone(),
    }
}

fn requires_callable_context(
    expression: &SurfaceExpr,
    context: &PureExpressionContext<'_>,
) -> bool {
    if context
        .target(expression.span())
        .and_then(|target| context.callable_value(target))
        .is_some_and(|signature| !signature.type_parameters.is_empty())
    {
        return true;
    }
    if wraps_unannotated_lambda(expression, context) {
        return true;
    }
    match expression {
        SurfaceExpr::Lambda { .. } => true,
        SurfaceExpr::Name { name, .. } => {
            context.is_recursive_member(expression.span())
                || name == ":"
                || seseragi_syntax::standard_operator(name).is_some()
                || seseragi_syntax::standard_trait_operator(name).is_some()
        }
        SurfaceExpr::Grouped { value, .. } => requires_callable_context(value, context),
        _ => false,
    }
}

fn bind_expected(
    template: &TypedType,
    actual: &TypedType,
    parameters: &[seseragi_syntax::TypeParameter],
    bindings: &mut BTreeMap<String, TypedType>,
) {
    match (template, actual) {
        (_, TypedType::Hole) => {}
        (TypedType::Named { name, arguments }, _)
            if arguments.is_empty()
                && parameters
                    .iter()
                    .any(|parameter| parameter.arity == 0 && parameter.name == *name) =>
        {
            bindings
                .entry(name.clone())
                .or_insert_with(|| actual.clone());
        }
        // A higher-kinded parameter, as the `F<B>` of `map` against
        // `Maybe<(Int -> _)>`, binds its arguments.
        (TypedType::Named { name, arguments }, actual)
            if !arguments.is_empty()
                && parameters
                    .iter()
                    .any(|parameter| parameter.arity > 0 && parameter.name == *name) =>
        {
            if let Some((constructor, applied)) =
                crate::typed::functions::split_constructor_application(actual, arguments.len())
            {
                bindings.entry(name.clone()).or_insert(constructor);
                for (template, actual) in arguments.iter().zip(applied) {
                    bind_expected(template, actual, parameters, bindings);
                }
            }
        }
        (
            TypedType::Named { name, arguments },
            TypedType::Named {
                name: actual_name,
                arguments: actual_arguments,
            },
        ) if name == actual_name && arguments.len() == actual_arguments.len() => {
            for (template, actual) in arguments.iter().zip(actual_arguments) {
                bind_expected(template, actual, parameters, bindings);
            }
        }
        (
            TypedType::ExternalNamed {
                canonical,
                arguments,
                ..
            },
            TypedType::ExternalNamed {
                canonical: actual_canonical,
                arguments: actual_arguments,
                ..
            },
        ) if canonical == actual_canonical && arguments.len() == actual_arguments.len() => {
            for (template, actual) in arguments.iter().zip(actual_arguments) {
                bind_expected(template, actual, parameters, bindings);
            }
        }
        (
            TypedType::Function { parameter, result },
            TypedType::Function {
                parameter: actual_parameter,
                result: actual_result,
            },
        ) => {
            bind_expected(parameter, actual_parameter, parameters, bindings);
            bind_expected(result, actual_result, parameters, bindings);
        }
        (TypedType::Tuple { elements }, TypedType::Tuple { elements: actual })
            if elements.len() == actual.len() =>
        {
            for (template, actual) in elements.iter().zip(actual) {
                bind_expected(template, actual, parameters, bindings);
            }
        }
        _ => {}
    }
}

thread_local! {
    static PROBING_SERVICES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static PROBING_CALLBACK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Holds a flag while an expression is typed as a probe, so that the calls
/// nested in it are not probed again at every level.
struct Exclusive(&'static std::thread::LocalKey<std::cell::Cell<bool>>);

impl Exclusive {
    fn enter(flag: &'static std::thread::LocalKey<std::cell::Cell<bool>>) -> Option<Self> {
        (!flag.with(|flag| flag.replace(true))).then_some(Self(flag))
    }
}

impl Drop for Exclusive {
    fn drop(&mut self) {
        self.0.with(|flag| flag.set(false));
    }
}

fn is_probing_services() -> bool {
    PROBING_SERVICES.with(std::cell::Cell::get)
}

/// For each parameter of a lambda, such as `\x: Int -> \y -> x`, whether it has
/// a type annotation.
fn annotated_parameters(argument: &SurfaceExpr) -> Vec<bool> {
    let mut annotated = Vec::new();
    let mut expression = argument;
    loop {
        match expression {
            SurfaceExpr::Grouped { value, .. } => expression = value,
            SurfaceExpr::Lambda {
                parameter, body, ..
            } => {
                annotated.push(parameter.type_ref.is_some());
                expression = body;
            }
            _ => return annotated,
        }
    }
}

/// Whether an argument gets its type only from what the earlier arguments
/// need, as `env` in the callback `\_ -> service (\env -> env.console)`, or an
/// empty `[]`. Otherwise its own body decides its services.
fn needs_known_services(
    argument: &SurfaceExpr,
    open: &Option<SemanticValueType>,
    known: &SemanticValueType,
    context: &PureExpressionContext<'_>,
) -> bool {
    let Some(_probing) = Exclusive::enter(&PROBING_CALLBACK) else {
        return false;
    };
    let leaves_open = |expected: Option<SemanticValueType>| {
        leaves_services_open(&type_surface_expression(
            argument,
            &context.with_expected(expected),
        ))
    };
    leaves_open(open.clone()) && !leaves_open(Some(known.clone()))
}

/// Whether an argument failed to type, or its body did not decide which
/// services it needs.
fn leaves_services_open(analysis: &SurfaceExpressionAnalysis) -> bool {
    let mut result = &application_argument_type_from_expr(&analysis.value);
    while let TypedType::Function { result: next, .. } = result {
        result = next;
    }
    let decided = match result {
        TypedType::Named { arguments, .. } | TypedType::ExternalNamed { arguments, .. }
            if is_effect_or_stream(result) =>
        {
            matches!(arguments[0], TypedType::Record { .. })
                && !typed_type_contains_hole(&arguments[0])
        }
        _ => !typed_type_contains_hole(result),
    };
    analysis.has_issues() || !decided
}

/// Spec 5.5: an Effect that needs fewer services fits a parameter that offers
/// more, as `service (\env: { console: String } -> env.console)` given to
/// `provide { console: "fake", other: 1 }`. Pushed into such a call, the
/// parameter's wider record would reach the lambda and fail, so the call is
/// typed on its own when that alone fits.
///
/// When only other arguments decided the parameter (`offers_more`), the call
/// may also need services that they do not: the parameter then widens to both.
///
/// The probes type the call twice more, so a call nested in one being probed
/// is not probed again: otherwise each level of `wrap (wrap (...))` would
/// double the work below it.
fn needs_other_services(
    argument: &SurfaceExpr,
    expected: &SemanticValueType,
    offers_more: bool,
    context: &PureExpressionContext<'_>,
) -> bool {
    // The services, failure and success of an Effect or a Stream.
    fn channels(type_ref: &TypedType) -> Option<&[TypedType; 3]> {
        match type_ref {
            TypedType::Named { arguments, .. } | TypedType::ExternalNamed { arguments, .. }
                if is_effect_or_stream(type_ref) =>
            {
                arguments.as_slice().try_into().ok()
            }
            _ => None,
        }
    }
    if is_probing_services() {
        return false;
    }
    let mut call = argument;
    while let SurfaceExpr::Grouped { value, .. } = call {
        call = value;
    }
    let offers_services = channels(&expected.type_ref).is_some_and(
        |[services, ..]| matches!(services, TypedType::Record { fields, .. } if !fields.is_empty()),
    );
    if !offers_services || !matches!(call, SurfaceExpr::Application { .. }) {
        return false;
    }
    let Some(_probing) = Exclusive::enter(&PROBING_SERVICES) else {
        return false;
    };
    let against = type_surface_expression(call, &context.with_expected(Some(expected.clone())));
    if !against.has_issues() {
        return false;
    }
    let alone = type_surface_expression(call, &context.without_expected());
    if alone.has_issues() {
        return false;
    }
    let alone = application_argument_type_from_expr(&alone.value);
    let (
        Some([offered_services, offered_failure, offered_success]),
        Some([needed_services, needed_failure, needed_success]),
    ) = (channels(&expected.type_ref), channels(&alone))
    else {
        return false;
    };
    let (
        TypedType::Record {
            fields: offered_fields,
            ..
        },
        TypedType::Record {
            fields: needed_fields,
            ..
        },
    ) = (offered_services, needed_services)
    else {
        return false;
    };
    let open_or_same =
        |offered: &TypedType, needed: &TypedType| offered == needed || offered == &TypedType::Hole;
    needed_fields.iter().all(|needed| {
        match offered_fields
            .iter()
            .find(|offered| offered.name == needed.name)
        {
            Some(offered) => offered.type_ref == needed.type_ref,
            None => offers_more,
        }
    }) && (open_or_same(offered_failure, needed_failure)
        || *needed_failure == context.resolution.prelude_never())
        && open_or_same(offered_success, needed_success)
}

/// An expectation for an unannotated lambda, or a call that wraps one, may
/// leave a slot open that the expected result of the whole call fixes: in
/// `map (\x y -> x + y) (Just 2)` expected as `Maybe<(Int -> _)>`, `Just 2`
/// fixes `x` and the result fixes `y`.
fn fill_open_lambda_expectation(
    expected: crate::typed::semantic_types::SemanticValueType,
    signature: &TopLevelPureFunction,
    index: usize,
    argument: &SurfaceExpr,
    argument_count: usize,
    expected_application: Option<&crate::typed::semantic_types::SemanticValueType>,
    context: &PureExpressionContext<'_>,
) -> crate::typed::semantic_types::SemanticValueType {
    let lambda_like = {
        let mut value = argument;
        while let SurfaceExpr::Grouped { value: inner, .. } = value {
            value = inner;
        }
        matches!(value, SurfaceExpr::Lambda { parameter, .. } if parameter.type_ref.is_none())
            || wraps_unannotated_lambda(argument, context)
    };
    let Some(application) = expected_application else {
        return expected;
    };
    if !lambda_like
        || !typed_type_contains_hole(&expected.type_ref)
        || argument_count > signature.parameters.len()
    {
        return expected;
    }
    let remaining = crate::typed::functions::application_result_type_from(
        &signature.parameters,
        signature.result.clone(),
        argument_count,
    );
    let mut bindings = BTreeMap::new();
    bind_expected(
        &remaining,
        &application.type_ref,
        &signature.type_parameters,
        &mut bindings,
    );
    if bindings.is_empty() {
        return expected;
    }
    let resolved = bindings.keys().cloned().collect();
    let Some(parameter) = signature.parameters.get(index) else {
        return expected;
    };
    let known = mask_unresolved_type_parameters(
        &substitute_type_parameters(parameter, &bindings),
        &signature.type_parameters,
        &resolved,
    );
    let filled = fill_holes(&expected.type_ref, &known);
    if filled == expected.type_ref {
        return expected;
    }
    context.semantic_value_from_typed_type(&filled)
}

/// The expected Effect of an argument that succeeds with `success`, where
/// nothing else decided what it succeeds with.
fn expect_success(
    expected: Option<SemanticValueType>,
    success: &TypedType,
    context: &PureExpressionContext<'_>,
) -> SemanticValueType {
    let succeeds = TypedType::Named {
        name: "Effect".to_owned(),
        arguments: vec![TypedType::Hole, TypedType::Hole, success.clone()],
    };
    let Some(expected) = expected else {
        return context.semantic_value_from_typed_type(&succeeds);
    };
    let filled = fill_holes(&expected.type_ref, &succeeds);
    if filled == expected.type_ref {
        return expected;
    }
    context.semantic_value_from_typed_type(&filled)
}

/// An unannotated lambda whose parameter type the expected result fixes,
/// even when the result leaves other slots open: in `Just (\x -> x * 2)`
/// expected as `Maybe<(Int -> _)>`, `x` is an `Int`.
fn lambda_expectation_with_holes(
    signature: &TopLevelPureFunction,
    index: usize,
    argument: &SurfaceExpr,
    argument_count: usize,
    expected_application: Option<&crate::typed::semantic_types::SemanticValueType>,
    context: &PureExpressionContext<'_>,
) -> Option<crate::typed::semantic_types::SemanticValueType> {
    let mut lambda = argument;
    while let SurfaceExpr::Grouped { value, .. } = lambda {
        lambda = value;
    }
    if !matches!(lambda, SurfaceExpr::Lambda { parameter, .. } if parameter.type_ref.is_none())
        || argument_count > signature.parameters.len()
    {
        return None;
    }
    let expected = expected_application?;
    let remaining = crate::typed::functions::application_result_type_from(
        &signature.parameters,
        signature.result.clone(),
        argument_count,
    );
    let mut bindings = BTreeMap::new();
    bind_expected(
        &remaining,
        &expected.type_ref,
        &signature.type_parameters,
        &mut bindings,
    );
    let resolved = bindings.keys().cloned().collect();
    let parameter = mask_unresolved_type_parameters(
        &substitute_type_parameters(signature.parameters.get(index)?, &bindings),
        &signature.type_parameters,
        &resolved,
    );
    let TypedType::Function {
        parameter: lambda_parameter,
        ..
    } = &parameter
    else {
        return None;
    };
    (!typed_type_contains_hole(lambda_parameter))
        .then(|| context.semantic_value_from_typed_type(&parameter))
}

/// Whether `argument` is a call whose own type arguments its arguments and
/// expected type left open (`call.type-arguments-unresolved` at the call
/// itself, not at a call inside it).
fn has_open_type_arguments(analysis: &SurfaceExpressionAnalysis, argument: &SurfaceExpr) -> bool {
    let mut call = argument;
    while let SurfaceExpr::Grouped { value, .. } = call {
        call = value;
    }
    matches!(
        &analysis.pure_call_issue,
        Some(PureCallIssue::AmbiguousTypeArguments { call: span }) if *span == call.span()
    )
}

fn open_argument(
    arguments: &[SemanticValueType],
    context: &PureExpressionContext<'_>,
) -> Option<usize> {
    arguments
        .iter()
        .position(|argument| has_open_position(argument, context))
}

/// The type of argument `index` with the widening minimum in place of each
/// type parameter of `signature` that the arguments leave free and the result
/// has only as a requirement or a failure (spec 2.12). `None` without one.
#[inline(never)]
fn widening_minimum_argument(
    signature: &TopLevelPureFunction,
    arguments: &[&SemanticValueType],
    index: usize,
    context: &PureExpressionContext<'_>,
) -> Option<SemanticValueType> {
    let minimums =
        crate::typed::functions::result_widening_minimums(signature, &context.prelude_never());
    let opened = arguments
        .iter()
        .map(|argument| open_positions_as_holes(argument, context).type_ref)
        .collect::<Vec<_>>();
    let free = minimums
        .into_iter()
        .filter(|(name, _)| {
            signature
                .parameters
                .iter()
                .zip(&opened)
                .all(|(template, value)| leaves_free(template, value, name))
        })
        .collect::<BTreeMap<_, _>>();
    let filled = fill_free(signature.parameters.get(index)?, opened.get(index)?, &free);
    (filled != opened[index]).then(|| context.semantic_value_from_typed_type(&filled))
}

/// The type of an `Either` whose failure nothing fixes, with `Never` there.
pub(crate) fn either_without_failure(
    analysis: &SurfaceExpressionAnalysis,
    context: &PureExpressionContext<'_>,
) -> Option<SemanticValueType> {
    if analysis.has_issues() {
        return None;
    }
    let value = SemanticValueType {
        type_ref: application_argument_type_from_expr(&analysis.value),
        key: analysis.semantic_type.clone(),
    };
    let mut opened = open_positions_as_holes(&value, context).type_ref;
    let (TypedType::Named { arguments, .. } | TypedType::ExternalNamed { arguments, .. }) =
        &mut opened
    else {
        return None;
    };
    let [failure, _] = arguments.as_mut_slice() else {
        return None;
    };
    if *failure != TypedType::Hole {
        return None;
    }
    *failure = context.prelude_never();
    Some(context.semantic_value_from_typed_type(&opened))
}

/// Whether `value` has a hole wherever `template` names the parameter.
fn leaves_free(template: &TypedType, value: &TypedType, name: &str) -> bool {
    if matches!(template, TypedType::Named { name: parameter, arguments } if parameter == name && arguments.is_empty())
    {
        return *value == TypedType::Hole;
    }
    if !contains_type_parameter(template, &[seseragi_syntax::TypeParameter::value(name)]) {
        return true;
    }
    match (type_arguments(template), type_arguments(value)) {
        (Some(templates), Some(values)) if templates.len() == values.len() => templates
            .iter()
            .zip(values)
            .all(|(template, value)| leaves_free(template, value, name)),
        _ => false,
    }
}

fn fill_free(
    template: &TypedType,
    value: &TypedType,
    free: &BTreeMap<String, TypedType>,
) -> TypedType {
    if let TypedType::Named { name, arguments } = template {
        if let (true, Some(minimum)) = (arguments.is_empty(), free.get(name)) {
            return minimum.clone();
        }
    }
    let mut filled = value.clone();
    if let (
        Some(templates),
        TypedType::Named { arguments, .. } | TypedType::ExternalNamed { arguments, .. },
    ) = (type_arguments(template), &mut filled)
    {
        if templates.len() == arguments.len() {
            for (template, argument) in templates.iter().zip(arguments) {
                *argument = fill_free(template, argument, free);
            }
        }
    }
    filled
}

fn type_arguments(type_ref: &TypedType) -> Option<&[TypedType]> {
    match type_ref {
        TypedType::Named { arguments, .. } | TypedType::ExternalNamed { arguments, .. } => {
            Some(arguments)
        }
        _ => None,
    }
}

/// Whether the argument is a record literal for a type parameter that another
/// argument, a call, also mentions.
fn waits_for_calls(
    signature: &TopLevelPureFunction,
    arguments: &[&SurfaceExpr],
    index: usize,
) -> bool {
    let Some(TypedType::Named {
        name,
        arguments: applied,
    }) = signature.parameters.get(index)
    else {
        return false;
    };
    let Some(parameter) = signature
        .type_parameters
        .iter()
        .find(|parameter| parameter.name == *name && applied.is_empty())
    else {
        return false;
    };
    matches!(ungrouped(arguments[index]), SurfaceExpr::Record { .. })
        && arguments
            .iter()
            .zip(&signature.parameters)
            .any(|(argument, declared)| {
                matches!(ungrouped(argument), SurfaceExpr::Application { .. })
                    && contains_type_parameter(declared, std::slice::from_ref(parameter))
            })
}

pub(super) fn ungrouped(mut expression: &SurfaceExpr) -> &SurfaceExpr {
    while let SurfaceExpr::Grouped { value, .. } = expression {
        expression = value;
    }
    expression
}

/// A lambda without a parameter annotation, in parentheses or not.
fn is_unannotated_lambda(expression: &SurfaceExpr) -> bool {
    match expression {
        SurfaceExpr::Grouped { value, .. } => is_unannotated_lambda(value),
        SurfaceExpr::Lambda { parameter, .. } => parameter.type_ref.is_none(),
        _ => false,
    }
}

/// Whether nothing in the expression says which Applicative it is for, as in
/// `pure 3`, `map f (pure 3)` and `pure f <*> pure 3`.
fn leaves_applicative_open(expression: &SurfaceExpr, context: &PureExpressionContext<'_>) -> bool {
    match expression {
        SurfaceExpr::Grouped { value, .. } => leaves_applicative_open(value, context),
        SurfaceExpr::Application { .. } => {
            let (head, arguments) = flatten_application(expression);
            let method = context
                .target(head.span())
                .or_else(|| context.operator_target(head.span()))
                .and_then(|target| context.callable(target))
                .filter(|callable| {
                    matches!(
                        callable.trait_identity.as_deref(),
                        Some("std/prelude::Functor" | "std/prelude::Applicative")
                    )
                })
                .and_then(|callable| callable.trait_method.as_deref());
            let open = |argument: &&SurfaceExpr| leaves_applicative_open(argument, context);
            match method {
                Some("pure") => true,
                Some("map") => arguments.last().is_some_and(open),
                Some(_) => arguments.iter().all(open),
                None => false,
            }
        }
        _ => false,
    }
}

/// A constructor application or an array that holds a lambda without a
/// parameter annotation, such as `Just (\x -> x * 2)` on the left of `<*>`,
/// takes its parameter type from the other arguments, so it is typed after them.
fn wraps_unannotated_lambda(expression: &SurfaceExpr, context: &PureExpressionContext<'_>) -> bool {
    match expression {
        SurfaceExpr::Grouped { value, .. } => wraps_unannotated_lambda(value, context),
        SurfaceExpr::Array { elements, .. } | SurfaceExpr::List { elements, .. } => {
            elements.iter().any(is_unannotated_lambda)
        }
        SurfaceExpr::Application { .. } if waits_for_expected_type(expression, context) => {
            flatten_application(expression)
                .1
                .into_iter()
                .any(is_unannotated_lambda)
        }
        // The left side of an applicative chain, as the `(\x y -> x + y) <$>
        // Just 2` in `... <*> Just 3`: only the later operand fixes `y`.
        SurfaceExpr::Application { .. } => {
            let (head, arguments) = flatten_application(expression);
            let target = matches!(head, SurfaceExpr::Name { .. })
                .then(|| {
                    context
                        .target(head.span())
                        .or_else(|| context.operator_target(head.span()))
                })
                .flatten();
            let applicative = target
                .and_then(|target| context.callable(target))
                .is_some_and(|callable| {
                    matches!(
                        callable.trait_identity.as_deref(),
                        Some("std/prelude::Functor" | "std/prelude::Applicative")
                    )
                });
            // The Prelude `succeed` is the Effect spelling of `pure`.
            let succeed = target
                .and_then(|target| context.resolution.symbol(target))
                .is_some_and(|symbol| {
                    symbol.kind == crate::SymbolKind::Prelude && symbol.spelling == "succeed"
                });
            (applicative || succeed)
                && arguments.into_iter().any(|argument| {
                    is_unannotated_lambda(argument) || wraps_unannotated_lambda(argument, context)
                })
        }
        _ => false,
    }
}

// A computed callee is already a checked monomorphic function value. Capture it
// before typing the ordinary curried application, so its concrete result reaches
// enclosing trait selection and its source evaluation happens exactly once.
fn type_function_expression_application(
    callee: &SurfaceExpr,
    callee_analysis: SurfaceExpressionAnalysis,
    arguments: &[&SurfaceExpr],
    span: ByteSpan,
    explicit_type_arguments: Option<&[TypeRef]>,
    context: &PureExpressionContext<'_>,
    type_argument: &mut impl FnMut(
        &SurfaceExpr,
        &PureExpressionContext<'_>,
    ) -> SurfaceExpressionAnalysis,
) -> SurfaceExpressionAnalysis {
    let mut result_type = application_argument_type_from_expr(&callee_analysis.value);
    let mut parameters = Vec::new();
    while let TypedType::Function { parameter, result } = result_type {
        parameters.push(*parameter);
        result_type = *result;
    }
    debug_assert!(!parameters.is_empty());
    let (name, callee_span) = if let SurfaceExpr::Member { field_span, .. } = callee {
        (format!("__ssrg$field${}", callee.span().start), *field_span)
    } else {
        (
            format!("__ssrg$callee${}", callee.span().start),
            callee.span(),
        )
    };
    let signature = TopLevelPureFunction {
        symbol: name.clone(),
        trait_identity: None,
        trait_method: None,
        type_parameters: Vec::new(),
        constraints: Vec::new(),
        constraint_identities: Vec::new(),
        semantic_parameters: parameters
            .iter()
            .map(|parameter| context.semantic_value_from_typed_type(parameter).key)
            .collect(),
        parameters,
        semantic_result: context.semantic_value_from_typed_type(&result_type).key,
        result: result_type,
    };
    let mut call = type_known_application_with_explicit(
        signature,
        explicit_type_arguments,
        callee_span,
        arguments,
        span,
        context,
        type_argument,
    );
    let type_ref = application_argument_type_from_expr(&call.value);
    let callee_type = application_argument_type_from_expr(&callee_analysis.value);
    call.value = TypedExpr::Block {
        statements: vec![crate::TypedBlockStatement::Let {
            constraints: Vec::new(),
            constraint_identities: Vec::new(),
            type_parameters: Vec::new(),
            pattern: crate::TypedPattern::Binding {
                symbol: crate::SymbolId(u32::MAX),
                name,
                type_ref: callee_type,
                origin: callee.span(),
            },
            value: callee_analysis.value.clone(),
            origin: callee.span(),
        }],
        result: Box::new(call.value),
        type_ref,
        origin: span,
    };
    call.prioritize_computed_argument_issue = matches!(
        call.pure_call_issue,
        Some(PureCallIssue::ArgumentType { .. })
    );
    call.merge_issues_from(callee_analysis);
    call
}

fn type_unknown_application(
    callee: &SurfaceExpr,
    arguments: &[&SurfaceExpr],
    span: ByteSpan,
    context: &PureExpressionContext<'_>,
) -> SurfaceExpressionAnalysis {
    let child_context = context.without_expected();
    let mut checked_arguments = Vec::new();
    let expectation =
        operator_application_expectation(callee, arguments, context, &mut checked_arguments)
            .or_else(|| {
                applied_lambda_expectation(callee, arguments, context, &mut checked_arguments)
            });
    let callee_context = child_context.with_expected(expectation);
    let mut callee_analysis = type_surface_expression(callee, &callee_context);
    if matches!(
        application_argument_type_from_expr(&callee_analysis.value),
        TypedType::Function { .. }
    ) {
        return type_function_expression_application(
            callee,
            callee_analysis,
            arguments,
            span,
            None,
            context,
            &mut |argument, argument_context| {
                take_checked_argument(&mut checked_arguments, argument)
                    .unwrap_or_else(|| type_surface_expression(argument, argument_context))
            },
        );
    }
    for argument in arguments {
        let child = take_checked_argument(&mut checked_arguments, argument)
            .unwrap_or_else(|| type_surface_expression(argument, &child_context));
        callee_analysis.merge_issues_from(child);
    }
    callee_analysis.value = TypedExpr::Variable {
        callable_signature: None,
        name: String::new(),
        evidence: Vec::new(),
        type_ref: TypedType::Hole,
        origin: span,
    };
    callee_analysis.semantic_type = SemanticTypeKey::Invalid;
    callee_analysis
}

/// Arguments that were checked before their callee. Each is used once, so that
/// a chain of applications does not check its first argument again at every
/// step.
type CheckedArguments = Vec<(ByteSpan, SurfaceExpressionAnalysis)>;

fn take_checked_argument(
    checked: &mut CheckedArguments,
    argument: &SurfaceExpr,
) -> Option<SurfaceExpressionAnalysis> {
    let index = checked
        .iter()
        .position(|(span, _)| *span == argument.span())?;
    Some(checked.remove(index).1)
}

/// The type that the arguments give to a lambda applied in place, as in
/// `5 |> \n -> n + 1`. A parameter with an annotation keeps a hole, and so does
/// one whose argument leaves a part of its type open, such as `Nothing`.
fn applied_lambda_expectation(
    callee: &SurfaceExpr,
    arguments: &[&SurfaceExpr],
    context: &PureExpressionContext<'_>,
    checked: &mut CheckedArguments,
) -> Option<SemanticValueType> {
    let hole = || SemanticValueType {
        type_ref: TypedType::Hole,
        key: SemanticTypeKey::Invalid,
    };
    let mut parameters = Vec::new();
    let mut body = callee;
    let mut contextual = false;
    while parameters.len() < arguments.len() {
        match body {
            SurfaceExpr::Grouped { value, .. } => body = value,
            SurfaceExpr::Lambda {
                parameter,
                body: inner,
                ..
            } => {
                contextual |= parameter.type_ref.is_none();
                parameters.push(parameter.type_ref.is_none());
                body = inner;
            }
            _ => break,
        }
    }
    if !contextual {
        return None;
    }
    let parameters = parameters
        .into_iter()
        .zip(arguments)
        .map(|(unannotated, argument)| {
            if !unannotated {
                return hole();
            }
            let analysis = type_surface_expression(argument, &context.without_expected());
            let parameter = SemanticValueType {
                type_ref: application_argument_type_from_expr(&analysis.value),
                key: analysis.semantic_type.clone(),
            };
            checked.push((argument.span(), analysis));
            if typed_type_contains_hole(&parameter.type_ref)
                || has_open_position(&parameter, context)
            {
                return hole();
            }
            SemanticValueType {
                type_ref: context.evidence_type(&parameter),
                key: parameter.key,
            }
        })
        .collect::<Vec<_>>();
    let result = if parameters.len() == arguments.len() {
        context.expected().cloned().unwrap_or_else(hole)
    } else {
        hole()
    };
    Some(
        parameters
            .into_iter()
            .rev()
            .fold(result, |result, parameter| {
                SemanticValueType::function(parameter, result)
            }),
    )
}

fn operator_application_expectation(
    callee: &SurfaceExpr,
    arguments: &[&SurfaceExpr],
    context: &PureExpressionContext<'_>,
    checked: &mut CheckedArguments,
) -> Option<SemanticValueType> {
    let SurfaceExpr::Name { name, .. } = callee else {
        return None;
    };
    let operator = seseragi_syntax::standard_operator(name)?;
    let target = context.operator_target(callee.span())?;
    let symbol = context.resolution.symbol(target)?;
    if symbol.canonical.as_deref() != Some(format!("std/prelude::{}", operator.spelling).as_str()) {
        return None;
    }
    if arguments.len() != 1 {
        return None;
    }
    if operator.kind == seseragi_syntax::StandardOperatorKind::Arithmetic {
        let first = type_surface_expression(arguments[0], &context.without_expected());
        let parameter = SemanticValueType {
            type_ref: application_argument_type_from_expr(&first.value),
            key: first.semantic_type.clone(),
        };
        if typed_type_contains_hole(&parameter.type_ref) {
            return None;
        }
        let hole = || SemanticValueType {
            type_ref: TypedType::Hole,
            key: SemanticTypeKey::Invalid,
        };
        let remaining = context
            .expected()
            .filter(|value| value.function_parts().is_some())
            .cloned()
            .unwrap_or_else(|| SemanticValueType::function(hole(), hole()));
        let parameter = SemanticValueType {
            type_ref: context.evidence_type(&parameter),
            key: parameter.key,
        };
        // Reuse this checked argument; a nested operator section must not
        // recursively analyze its first argument twice.
        checked.push((arguments[0].span(), first));
        return Some(SemanticValueType::function(parameter, remaining));
    }
    if arguments.len() != 1
        || !matches!(
            operator.kind,
            seseragi_syntax::StandardOperatorKind::Equality
                | seseragi_syntax::StandardOperatorKind::Comparison
        )
    {
        return None;
    }
    // Eq and Ord have one checked operand type. The remaining function's
    // parameter therefore supplies the same expectation for the first source
    // operand. The existing operator selector still proves its dictionary,
    // and the ordinary application checker checks that source operand once.
    let remaining = context.expected()?.clone();
    let (parameter, _) = remaining.function_parts()?;
    let parameter = SemanticValueType {
        type_ref: context.evidence_type(&parameter),
        key: parameter.key,
    };
    Some(SemanticValueType::function(parameter, remaining))
}

/// The call with its type parameters fixed in another way, where the first way
/// does not fit every argument. A type parameter takes its type from the expected
/// result, then from the first argument that mentions it. Either may be wrong:
///
/// - With `step` of type `F -> Int -> F`, `reduce first step rows` gives an `F`,
///   which the caller may then use as a wider `W`.
/// - In `both readY readX value`, `readY` alone asks for fewer fields of `A`
///   than `readX` does.
///
/// So each argument is tried as the first one, with and without the expected
/// result. The arguments are not typed again.
#[inline(never)]
fn application_by_arguments(
    signature: &TopLevelPureFunction,
    application: &InstantiatedApplication,
    expected: Option<&SemanticValueType>,
    arguments: &[Option<SemanticValueType>],
    callee_span: ByteSpan,
    context: &PureExpressionContext<'_>,
) -> Option<InstantiatedApplication> {
    let arguments = arguments.iter().cloned().collect::<Option<Vec<_>>>()?;
    let fits = |application: &InstantiatedApplication| {
        arguments.len() <= application.parameters.len()
            && arguments
                .iter()
                .zip(&application.parameters)
                .all(|(argument, parameter)| semantic_values_are_compatible(parameter, argument))
    };
    if signature.type_parameters.is_empty()
        || arguments.len() > signature.parameters.len()
        || arguments.iter().any(|argument| {
            argument.key == SemanticTypeKey::Invalid || typed_type_contains_hole(&argument.type_ref)
        })
        || fits(application)
    {
        return None;
    }
    let indexed = arguments.iter().cloned().enumerate().collect::<Vec<_>>();
    let fixed_from = |first: usize, expected: Option<&SemanticValueType>| {
        let mut indexed = indexed.clone();
        indexed[..=first].rotate_right(1);
        let mut found = instantiated_application_indexed(
            signature,
            expected,
            arguments.len(),
            &indexed,
            &|value| context.evidence_type(value),
            &context.prelude_never(),
            &|value, other| fixed_by(value, other, context),
        );
        refine_collection_parameters(&mut found, signature, context);
        for parameter in &mut found.parameters {
            *parameter = context.hydrate_callable_parameter(parameter.clone(), callee_span);
        }
        found.result = context.hydrate_semantic_value(found.result);
        found
    };
    let result_fits = |found: &InstantiatedApplication| {
        expected.is_none_or(|expected| {
            let result = found
                .parameters
                .iter()
                .skip(arguments.len())
                .rev()
                .fold(found.result.clone(), |result, parameter| {
                    SemanticValueType::function(parameter.clone(), result)
                });
            semantic_values_are_compatible(expected, &result)
        })
    };
    let first_choices = |expected| (0..arguments.len()).map(move |first| (first, expected));
    expected
        .into_iter()
        .flat_map(|expected| first_choices(Some(expected)))
        .chain(first_choices(None))
        .map(|(first, expected)| fixed_from(first, expected))
        .find(|found| fits(found) && result_fits(found))
}

fn call_issue(
    callee: ByteSpan,
    parameter_count: usize,
    parameters: &[SemanticValueType],
    argument_nodes: &[&SurfaceExpr],
    arguments: &[TypedExpr],
    semantic_arguments: &[SemanticValueType],
) -> Option<PureCallIssue> {
    if arguments.len() > parameter_count {
        return Some(PureCallIssue::Arity {
            callee,
            expected: parameter_count,
            actual: arguments.len(),
        });
    }
    arguments
        .iter()
        .zip(semantic_arguments)
        .zip(parameters)
        .zip(argument_nodes)
        .enumerate()
        .find_map(
            |(index, (((argument, actual_semantic), expected), source))| {
                let actual = application_argument_type_from_expr(argument);
                (!typed_type_contains_hole(&actual)
                    && !semantic_values_are_compatible(expected, actual_semantic))
                .then(|| PureCallIssue::ArgumentType {
                    argument: source.span(),
                    index,
                    expected: expected.type_ref.clone(),
                    expected_by: ExpectedBy::Callee(callee),
                    explained: ExplainedTypes::new(
                        expected,
                        &SemanticValueType {
                            type_ref: actual.clone(),
                            key: actual_semantic.key.clone(),
                        },
                    ),
                    actual,
                })
            },
        )
}

pub(super) fn flatten_application(expression: &SurfaceExpr) -> (&SurfaceExpr, Vec<&SurfaceExpr>) {
    let mut callee = expression;
    let mut arguments = Vec::new();
    loop {
        match callee {
            SurfaceExpr::Application {
                function, argument, ..
            } => {
                arguments.push(argument.as_ref());
                callee = function.as_ref();
            }
            SurfaceExpr::Grouped { value, .. } => callee = value.as_ref(),
            _ => break,
        }
    }
    arguments.reverse();
    (callee, arguments)
}

fn is_unresolved_parameter_expectation(
    type_ref: &TypedType,
    parameters: &[seseragi_syntax::TypeParameter],
    resolved: &std::collections::BTreeSet<String>,
) -> bool {
    match type_ref {
        TypedType::Named { name, .. } => {
            parameters.iter().any(|parameter| parameter.name == *name) && !resolved.contains(name)
        }
        TypedType::Hole => true,
        TypedType::TypeFunction { .. }
        | TypedType::TypeFunctionParameter { .. }
        | TypedType::ExternalNamed { .. }
        | TypedType::Record { .. }
        | TypedType::Tuple { .. }
        | TypedType::Function { .. }
        | TypedType::RequirementMerge { .. } => false,
    }
}

fn mask_unresolved_semantic_type_parameters(
    value: &mut SemanticValueType,
    parameters: &[seseragi_syntax::TypeParameter],
    resolved: &std::collections::BTreeSet<String>,
) {
    let masked = mask_unresolved_type_parameters(&value.type_ref, parameters, resolved);
    if masked == value.type_ref {
        return;
    }
    if matches!(masked, TypedType::Hole) {
        // This is an inference slot, not an invalid source expression. An
        // Invalid key would survive after display inference fills the hole,
        // poisoning a partially known function returned by Applicative.apply.
        value.key = SemanticTypeKey::Other;
    } else {
        // Preserve checked owners and binders; only mask the unresolved slots.
        // Rebuilding the entire key from display names can recapture an owner.
        match &mut value.key {
            SemanticTypeKey::TypeFunction { body, .. } => {
                mask_unresolved_semantic_type_parameters(body, parameters, resolved);
            }
            SemanticTypeKey::Adt { arguments, .. }
            | SemanticTypeKey::Struct { arguments, .. }
            | SemanticTypeKey::ExternalNominal { arguments, .. }
            | SemanticTypeKey::NamedGeneric { arguments, .. } => {
                for argument in arguments {
                    mask_unresolved_semantic_type_parameters(argument, parameters, resolved);
                }
            }
            SemanticTypeKey::Application {
                constructor,
                arguments,
            } => {
                mask_unresolved_semantic_type_parameters(constructor, parameters, resolved);
                for argument in arguments {
                    mask_unresolved_semantic_type_parameters(argument, parameters, resolved);
                }
            }
            SemanticTypeKey::Function { parameter, result } => {
                mask_unresolved_semantic_type_parameters(parameter, parameters, resolved);
                mask_unresolved_semantic_type_parameters(result, parameters, resolved);
            }
            SemanticTypeKey::Record(fields) => {
                for field in fields.values_mut() {
                    mask_unresolved_semantic_type_parameters(field, parameters, resolved);
                }
            }
            SemanticTypeKey::Tuple(keys) => {
                if let TypedType::Tuple { elements } = &value.type_ref {
                    for (key, type_ref) in keys.iter_mut().zip(elements) {
                        let mut element = SemanticValueType {
                            type_ref: type_ref.clone(),
                            key: key.clone(),
                        };
                        mask_unresolved_semantic_type_parameters(
                            &mut element,
                            parameters,
                            resolved,
                        );
                        *key = element.key;
                    }
                }
            }
            _ => {}
        }
    }
    value.type_ref = masked;
}

fn mask_unresolved_type_parameters(
    type_ref: &TypedType,
    parameters: &[seseragi_syntax::TypeParameter],
    resolved: &std::collections::BTreeSet<String>,
) -> TypedType {
    match type_ref {
        TypedType::TypeFunction {
            parameter_kinds,
            body,
        } => TypedType::TypeFunction {
            parameter_kinds: parameter_kinds.clone(),
            body: Box::new(mask_unresolved_type_parameters(body, parameters, resolved)),
        },
        TypedType::TypeFunctionParameter { .. } => type_ref.clone(),
        TypedType::Named { name, .. }
            if parameters.iter().any(|parameter| parameter.name == *name)
                && !resolved.contains(name) =>
        {
            TypedType::Hole
        }
        TypedType::Named { name, arguments } => TypedType::Named {
            name: name.clone(),
            arguments: arguments
                .iter()
                .map(|argument| mask_unresolved_type_parameters(argument, parameters, resolved))
                .collect(),
        },
        TypedType::ExternalNamed {
            canonical,
            name,
            arguments,
        } => TypedType::ExternalNamed {
            canonical: canonical.clone(),
            name: name.clone(),
            arguments: arguments
                .iter()
                .map(|argument| mask_unresolved_type_parameters(argument, parameters, resolved))
                .collect(),
        },
        TypedType::Record { closed, fields } => TypedType::Record {
            closed: *closed,
            fields: fields
                .iter()
                .map(|field| crate::TypedRecordField {
                    name: field.name.clone(),
                    optional: field.optional,
                    type_ref: mask_unresolved_type_parameters(
                        &field.type_ref,
                        parameters,
                        resolved,
                    ),
                })
                .collect(),
        },
        TypedType::Tuple { elements } => TypedType::Tuple {
            elements: elements
                .iter()
                .map(|element| mask_unresolved_type_parameters(element, parameters, resolved))
                .collect(),
        },
        TypedType::Function { parameter, result } => TypedType::Function {
            parameter: Box::new(mask_unresolved_type_parameters(
                parameter, parameters, resolved,
            )),
            result: Box::new(mask_unresolved_type_parameters(
                result, parameters, resolved,
            )),
        },
        TypedType::RequirementMerge { operands } => {
            crate::typed::type_ref::normalize_requirement_merge(
                operands
                    .iter()
                    .map(|operand| mask_unresolved_type_parameters(operand, parameters, resolved))
                    .collect(),
            )
        }
        TypedType::Hole => TypedType::Hole,
    }
}

fn contains_unresolved_type_parameter(
    type_ref: &TypedType,
    parameters: &[seseragi_syntax::TypeParameter],
    resolved: &std::collections::BTreeSet<String>,
) -> bool {
    type_contains_unresolved(
        type_ref,
        &|name| {
            parameters.iter().any(|parameter| parameter.name == name) && !resolved.contains(name)
        },
        true,
    )
}

fn type_contains_unresolved(
    type_ref: &TypedType,
    is_unresolved_name: &impl Fn(&str) -> bool,
    include_holes: bool,
) -> bool {
    let contains =
        |child: &TypedType| type_contains_unresolved(child, is_unresolved_name, include_holes);
    match type_ref {
        TypedType::TypeFunction { body, .. } => contains(body),
        TypedType::TypeFunctionParameter { .. } => false,
        TypedType::Named { name, arguments } => {
            is_unresolved_name(name) || arguments.iter().any(&contains)
        }
        TypedType::ExternalNamed { arguments, .. } => arguments.iter().any(contains),
        TypedType::Record { fields, .. } => fields.iter().any(|field| contains(&field.type_ref)),
        TypedType::Tuple { elements } => elements.iter().any(contains),
        TypedType::Function { parameter, result } => contains(parameter) || contains(result),
        TypedType::RequirementMerge { operands } => operands.iter().any(contains),
        TypedType::Hole => include_holes,
    }
}

// Resolve the original declaration scheme, including imported/reexported generic
// foreign callables. An explicit instantiation may have cleared its local binder.
fn foreign_template<'a>(
    context: &'a PureExpressionContext<'_>,
    symbol: &str,
) -> Option<&'a TopLevelPureFunction> {
    let resolved = context.resolution.resolved();
    fn contains(members: &[seseragi_syntax::SurfaceForeignMember], origin: ByteSpan) -> bool {
        members.iter().any(|member| match member {
            seseragi_syntax::SurfaceForeignMember::Function {
                name_span,
                type_parameters,
                ..
            } => *name_span == origin && !type_parameters.is_empty(),
            seseragi_syntax::SurfaceForeignMember::Namespace { members, .. } => {
                contains(members, origin)
            }
            _ => false,
        })
    }
    let target = resolved.symbols_named(symbol).next()?;
    let foreign = resolved
        .foreign_modules
        .iter()
        .any(|module| contains(&module.members, target.origin))
        || resolved.imports.iter().any(|import| {
            import.export.symbol == symbol
                && import.export.declaration_kind.as_deref() == Some("generic-foreign-function")
        });
    foreign
        .then(|| context.resolution.callable(target.id))
        .flatten()
}
fn concrete_foreign_codec(value: &TypedType, context: &PureExpressionContext<'_>) -> bool {
    if let TypedType::ExternalNamed {
        name,
        canonical,
        arguments,
    } = value
    {
        return arguments.is_empty()
            && matches!(
                name.as_str(),
                "Unit" | "Bool" | "Char" | "String" | "Int" | "Float"
            )
            && canonical == &format!("std/prelude::{name}");
    }
    let TypedType::Named { name, arguments } = value else {
        return false;
    };
    arguments.is_empty()
        && matches!(
            name.as_str(),
            "Unit" | "Bool" | "Char" | "String" | "Int" | "Float"
        )
        && !context.lexical_type_parameters.contains_key(name)
        && matches!(
            context.semantic_value_from_typed_type(value).key,
            SemanticTypeKey::Other
        )
}

/// A constructor argument written with a `_` slot, as the base
/// `Effect<R, E, _>` of `EitherT<String, Effect<R, E, _>, Int>`, names the
/// same partly applied constructor as `Effect<R, E>`, the form the
/// constraint's evidence uses.
fn without_trailing_holes(argument: &TypedType) -> TypedType {
    let mut partial = argument.clone();
    if let TypedType::Named { arguments, .. } | TypedType::ExternalNamed { arguments, .. } =
        &mut partial
    {
        while matches!(arguments.last(), Some(TypedType::Hole)) {
            arguments.pop();
        }
    }
    partial
}
