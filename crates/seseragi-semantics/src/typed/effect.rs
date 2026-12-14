use crate::{unit_type, TypedDoStatement, TypedEffect, TypedExpr, TypedRecordField, TypedType};
use seseragi_syntax::{SurfaceRequirement, TypeRef};

use super::semantic_types::{
    confuses_parameter_with_primitive, semantic_values_have_same_identity, SemanticTypeKey,
    SemanticValueType,
};
use super::type_ref::{
    application_argument_type_from_expr, effect_from_value_type, effect_success_type_from_expr,
    effect_value_type, inferred_type_from_expr, is_prelude_never,
};
use super::TypedResolution;

pub(crate) fn typed_effect_from_surface(
    return_type: &Option<TypeRef>,
    requirements: &[SurfaceRequirement],
    failure: Option<&TypeRef>,
    inferred_contract: bool,
    body: &TypedExpr,
    resolution: &TypedResolution<'_>,
) -> TypedEffect {
    if inferred_contract {
        return infer_compact_effect(body);
    }

    explicit_effect(return_type, requirements, failure, resolution)
}

/// The Effect that the contract of an `effect fn` spells out.
pub(crate) fn declared_effect_value(
    return_type: &Option<TypeRef>,
    requirements: &[SurfaceRequirement],
    failure: Option<&TypeRef>,
    inferred_contract: bool,
    resolution: &TypedResolution<'_>,
) -> Option<SemanticValueType> {
    (!inferred_contract).then(|| {
        let mut value = resolution.semantic_value_from_typed_type(&effect_value_type(
            &explicit_effect(return_type, requirements, failure, resolution),
        ));
        // The names in the contract decide whether a part is a builtin type or
        // a type parameter that reuses its name.
        if let SemanticTypeKey::NamedGeneric { arguments, .. } = &mut value.key {
            if let [services, failure_part, success] = arguments.as_mut_slice() {
                if let SemanticTypeKey::Record(services) = &mut services.key {
                    for requirement in requirements {
                        let name = explicit_environment_field(requirement, resolution).name;
                        if let Some(service) = services.get_mut(&name) {
                            service.key = resolution
                                .semantic_value_from_type_ref(&requirement.type_ref())
                                .key;
                        }
                    }
                }
                if let Some(type_ref) = failure {
                    failure_part.key = resolution.semantic_value_from_type_ref(type_ref).key;
                }
                if let Some(type_ref) = return_type {
                    success.key = resolution.semantic_value_from_type_ref(type_ref).key;
                }
            }
        }
        value
    })
}

fn explicit_effect(
    return_type: &Option<TypeRef>,
    requirements: &[SurfaceRequirement],
    failure: Option<&TypeRef>,
    resolution: &TypedResolution<'_>,
) -> TypedEffect {
    let success = return_type
        .as_ref()
        .map(|type_ref| resolution.semantic_value_from_type_ref(type_ref).type_ref)
        .unwrap_or_else(unit_type);

    TypedEffect {
        environment: explicit_environment(requirements, resolution),
        failure: failure
            .map(|type_ref| resolution.semantic_value_from_type_ref(type_ref).type_ref)
            .unwrap_or_else(|| resolution.prelude_never()),
        success,
    }
}

pub(super) fn explicit_environment(
    requirements: &[SurfaceRequirement],
    resolution: &TypedResolution<'_>,
) -> TypedType {
    TypedType::Record {
        closed: true,
        fields: requirements
            .iter()
            .map(|requirement| explicit_environment_field(requirement, resolution))
            .collect(),
    }
}

pub(crate) fn infer_compact_effect(body: &TypedExpr) -> TypedEffect {
    let success = if let TypedExpr::DoBlock { result, .. } = body {
        // A branch tail carries its complete Effect type. The do block also
        // executes its preceding statements, so that tail cannot summarize the
        // whole contract. Unwrap only the final execution's success value;
        // that value may itself be a cold Effect.
        effect_success_type_from_expr(result)
    } else {
        if let Some(effect) = effect_from_value_type(&inferred_type_from_expr(body)) {
            return effect;
        }
        inferred_type_from_expr(body)
    };
    let mut requirements = Vec::new();
    let mut failure = named_type("Never");

    collect_effect_contract(body, &mut requirements, &mut failure);

    TypedEffect {
        environment: TypedType::Record {
            closed: true,
            fields: requirements,
        },
        failure,
        success,
    }
}

fn collect_effect_contract(
    expr: &TypedExpr,
    requirements: &mut Vec<TypedRecordField>,
    failure: &mut TypedType,
) {
    if !matches!(expr, TypedExpr::DoBlock { .. }) {
        if let Some(effect) = effect_from_value_type(&application_argument_type_from_expr(expr)) {
            if let TypedType::Record { fields, .. } = effect.environment {
                for field in fields {
                    push_requirement_unique(requirements, field);
                }
            }
            widen_failure_from_never(failure, effect.failure);
            return;
        }
    }
    match expr {
        TypedExpr::DoBlock {
            statements, result, ..
        } => {
            for statement in statements {
                if let Some(value) = do_statement_effect(statement) {
                    collect_effect_contract(value, requirements, failure);
                }
            }
            collect_effect_contract(result, requirements, failure);
        }
        TypedExpr::Block {
            statements, result, ..
        } => {
            for statement in statements {
                let value = match statement {
                    crate::TypedBlockStatement::Let { value, .. } => value,
                    crate::TypedBlockStatement::Function { body, .. } => body,
                };
                collect_effect_contract(value, requirements, failure);
            }
            collect_effect_contract(result, requirements, failure);
        }
        TypedExpr::Match {
            scrutinee, arms, ..
        } => {
            collect_effect_contract(scrutinee, requirements, failure);
            for arm in arms {
                if let Some(guard) = &arm.guard {
                    collect_effect_contract(guard, requirements, failure);
                }
                collect_effect_contract(&arm.body, requirements, failure);
            }
        }
        TypedExpr::FieldAccess { receiver, .. }
        | TypedExpr::OptionalFieldAccess { receiver, .. }
        | TypedExpr::Unary {
            operand: receiver, ..
        } => {
            collect_effect_contract(receiver, requirements, failure);
        }
        TypedExpr::Lambda { body, .. } => {
            collect_effect_contract(body, requirements, failure);
        }
        TypedExpr::Record { items, .. } => {
            for item in items {
                collect_effect_contract(item.value(), requirements, failure);
            }
        }
        TypedExpr::Unit { .. }
        | TypedExpr::Integer { .. }
        | TypedExpr::Float { .. }
        | TypedExpr::String { .. }
        | TypedExpr::Char { .. }
        | TypedExpr::Template { .. }
        | TypedExpr::Boolean { .. }
        | TypedExpr::Variable { .. }
        | TypedExpr::Call { .. }
        | TypedExpr::EffectCall { .. }
        | TypedExpr::EffectInvoke { .. }
        | TypedExpr::Tuple { .. }
        | TypedExpr::Array { .. }
        | TypedExpr::List { .. }
        | TypedExpr::ArrayComprehension { .. }
        | TypedExpr::ListComprehension { .. }
        | TypedExpr::Binary { .. }
        | TypedExpr::If { .. }
        | TypedExpr::MonadDo { .. } => {}
    }
}

fn do_statement_effect(statement: &TypedDoStatement) -> Option<&TypedExpr> {
    match statement {
        TypedDoStatement::Effect { value } | TypedDoStatement::Bind { value, .. } => Some(value),
        TypedDoStatement::PureLet { .. } => None,
    }
}

fn push_requirement_unique(fields: &mut Vec<TypedRecordField>, candidate: TypedRecordField) {
    if fields.iter().any(|field| field.name == candidate.name) {
        return;
    }
    fields.push(candidate);
}

fn widen_failure_from_never(current: &mut TypedType, candidate: TypedType) {
    if is_prelude_never(current) {
        *current = candidate;
    }
}

fn explicit_environment_field(
    requirement: &SurfaceRequirement,
    resolution: &TypedResolution<'_>,
) -> TypedRecordField {
    resolution.explicit_requirement_field(requirement)
}

fn named_type(name: &str) -> TypedType {
    TypedType::Named {
        name: name.to_owned(),
        arguments: Vec::new(),
    }
}

/// Join lazy Effect branch contracts without inventing a union failure type.
/// Ordinary values retain the existing exact branch-type contract.
/// Channels are compared by semantic identity when both keys carry them, so
/// the two encodings of the Prelude `Never` in a module that shadows its
/// spelling still join.
pub(super) fn join_branch_types(
    left: &SemanticValueType,
    right: &SemanticValueType,
) -> Option<TypedType> {
    if confuses_parameter_with_primitive(left, right) {
        return None;
    }
    if left.type_ref == right.type_ref {
        return Some(left.type_ref.clone());
    }
    let left_effect = effect_from_value_type(&left.type_ref)?;
    let right_effect = effect_from_value_type(&right.type_ref)?;
    let left_channels = effect_channel_keys(left);
    let right_channels = effect_channel_keys(right);
    let same = |index: usize, left: &TypedType, right: &TypedType| {
        left == right
            || left_channels
                .zip(right_channels)
                .is_some_and(|(left_channels, right_channels)| {
                    semantic_values_have_same_identity(
                        &left_channels[index],
                        &right_channels[index],
                    )
                })
    };
    let join_channel = |index: usize, left: &TypedType, right: &TypedType| {
        if same(index, left, right) || is_prelude_never(right) {
            Some(left.clone())
        } else if is_prelude_never(left) {
            Some(right.clone())
        } else {
            None
        }
    };
    let failure = join_channel(1, &left_effect.failure, &right_effect.failure)?;
    let success = join_channel(2, &left_effect.success, &right_effect.success)?;
    let (
        TypedType::Record {
            closed: true,
            mut fields,
        },
        TypedType::Record {
            closed: true,
            fields: other,
        },
    ) = (left_effect.environment, right_effect.environment)
    else {
        return None;
    };
    for field in other {
        if let Some(existing) = fields.iter().find(|existing| existing.name == field.name) {
            if existing != &field {
                return None;
            }
        } else {
            fields.push(field);
        }
    }
    fields.sort_by(|left, right| left.name.cmp(&right.name));
    Some(super::type_ref::effect_value_type(&TypedEffect {
        environment: TypedType::Record {
            closed: true,
            fields,
        },
        failure,
        success,
    }))
}

/// The environment, failure and success keys of an Effect value, when its
/// key records them.
fn effect_channel_keys(value: &SemanticValueType) -> Option<&[SemanticValueType; 3]> {
    match &value.key {
        SemanticTypeKey::NamedGeneric { name, arguments } if name == "Effect" => {
            arguments.as_slice().try_into().ok()
        }
        _ => None,
    }
}
