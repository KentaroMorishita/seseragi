use crate::{ResolvedModule, SymbolNamespace, TypedEffect, TypedExpr, TypedType};
use seseragi_syntax::{ByteSpan, InterfaceType, TypeRef};

use super::semantic_types::nominal_type_ref;

pub(crate) fn typed_type_from_interface_type(type_ref: InterfaceType) -> Option<TypedType> {
    match type_ref {
        InterfaceType::TypeFunction {
            parameter_kinds,
            body,
        } => Some(TypedType::TypeFunction {
            parameter_kinds,
            body: Box::new(typed_type_from_interface_type(*body)?),
        }),
        InterfaceType::TypeFunctionParameter { depth, index } => {
            Some(TypedType::TypeFunctionParameter { depth, index })
        }
        InterfaceType::Named { name, arguments } => Some(TypedType::Named {
            name,
            arguments: arguments
                .into_iter()
                .map(typed_type_from_interface_type)
                .collect::<Option<Vec<_>>>()?,
        }),
        InterfaceType::ExternalNamed {
            name,
            canonical,
            arguments,
            ..
        } => Some(TypedType::ExternalNamed {
            name,
            canonical,
            arguments: arguments
                .into_iter()
                .map(typed_type_from_interface_type)
                .collect::<Option<Vec<_>>>()?,
        }),
        InterfaceType::Hole => Some(TypedType::Hole),
        InterfaceType::Record { closed, fields } => Some(TypedType::Record {
            closed,
            fields: fields
                .into_iter()
                .map(|field| {
                    Some(crate::TypedRecordField {
                        name: field.name,
                        optional: field.optional,
                        type_ref: typed_type_from_interface_type(field.type_ref)?,
                    })
                })
                .collect::<Option<Vec<_>>>()?,
        }),
        InterfaceType::Tuple { elements } => Some(TypedType::Tuple {
            elements: elements
                .into_iter()
                .map(typed_type_from_interface_type)
                .collect::<Option<Vec<_>>>()?,
        }),
        InterfaceType::Function { parameter, result } => Some(TypedType::Function {
            parameter: Box::new(typed_type_from_interface_type(*parameter)?),
            result: Box::new(typed_type_from_interface_type(*result)?),
        }),
        InterfaceType::RequirementMerge { operands } => Some(normalize_requirement_merge(
            operands
                .into_iter()
                .map(typed_type_from_interface_type)
                .collect::<Option<Vec<_>>>()?,
        )),
        InterfaceType::TypeConstructor { .. } | InterfaceType::Apply { .. } => None,
    }
}

/// The arguments a type was given. A `_` written at the end, as in
/// `Either<E, _>`, is an argument the constructor still takes, so the type is
/// the same as `Either<E>`. Only written types are read this way: a hole in an
/// inferred type is a type that is not known yet, and a hole that `reported`
/// accepts stands for a type with an error of its own.
pub(crate) fn written_arguments(
    arguments: &[TypeRef],
    reported: impl Fn(ByteSpan) -> bool,
) -> &[TypeRef] {
    let written = arguments
        .iter()
        .rposition(|argument| !matches!(argument, TypeRef::Hole { span } if !reported(*span)))
        .map_or(0, |last| last + 1);
    &arguments[..written]
}

/// The type as written, without expanding aliases. A declared or imported type
/// that reuses a builtin spelling keeps its canonical owner.
pub(crate) fn typed_type_from_type_ref(resolved: &ResolvedModule, type_ref: &TypeRef) -> TypedType {
    let typed = |type_ref: &TypeRef| typed_type_from_type_ref(resolved, type_ref);
    match type_ref {
        TypeRef::Named {
            name,
            arguments,
            span,
        } => {
            let arguments = written_arguments(arguments, |_| false)
                .iter()
                .map(typed)
                .collect();
            let owner = resolved
                .references
                .iter()
                .find(|reference| {
                    reference.namespace == SymbolNamespace::Type && reference.origin == *span
                })
                .and_then(|reference| reference.target);
            match owner {
                Some(owner) => nominal_type_ref(resolved, owner, name, arguments),
                None => TypedType::Named {
                    name: name.clone(),
                    arguments,
                },
            }
        }
        TypeRef::Hole { .. } => TypedType::Hole,
        TypeRef::Record { closed, fields, .. } => TypedType::Record {
            closed: *closed,
            fields: fields
                .iter()
                .map(|field| crate::TypedRecordField {
                    name: field.name.clone(),
                    optional: field.optional,
                    type_ref: typed(&field.type_ref),
                })
                .collect(),
        },
        TypeRef::Tuple { elements, .. } => TypedType::Tuple {
            elements: elements.iter().map(typed).collect(),
        },
        TypeRef::Function {
            parameter, result, ..
        } => TypedType::Function {
            parameter: Box::new(typed(parameter)),
            result: Box::new(typed(result)),
        },
        TypeRef::RequirementMerge { operands, .. } => {
            normalize_requirement_merge(operands.iter().map(typed).collect())
        }
    }
}

pub(crate) fn inferred_type_from_expr(expr: &TypedExpr) -> TypedType {
    match expr {
        TypedExpr::Unit { type_ref, .. }
        | TypedExpr::Integer { type_ref, .. }
        | TypedExpr::Float { type_ref, .. }
        | TypedExpr::Char { type_ref, .. }
        | TypedExpr::String { type_ref, .. }
        | TypedExpr::Boolean { type_ref, .. }
        | TypedExpr::Variable { type_ref, .. }
        | TypedExpr::FieldAccess { type_ref, .. }
        | TypedExpr::OptionalFieldAccess { type_ref, .. }
        | TypedExpr::Template { type_ref, .. }
        | TypedExpr::Call { type_ref, .. }
        | TypedExpr::Tuple { type_ref, .. }
        | TypedExpr::Array { type_ref, .. }
        | TypedExpr::List { type_ref, .. }
        | TypedExpr::Record { type_ref, .. }
        | TypedExpr::ArrayComprehension { type_ref, .. }
        | TypedExpr::ListComprehension { type_ref, .. }
        | TypedExpr::Binary { type_ref, .. }
        | TypedExpr::Unary { type_ref, .. }
        | TypedExpr::If { type_ref, .. }
        | TypedExpr::Lambda { type_ref, .. }
        | TypedExpr::Match { type_ref, .. }
        | TypedExpr::Block { type_ref, .. } => type_ref.clone(),
        TypedExpr::EffectCall { effect, .. } | TypedExpr::EffectInvoke { effect, .. } => {
            effect.success.clone()
        }
        TypedExpr::DoBlock { result, .. } => inferred_type_from_expr(result),
        TypedExpr::MonadDo { type_ref, .. } => type_ref.clone(),
    }
}

pub(crate) fn application_argument_type_from_expr(expr: &TypedExpr) -> TypedType {
    match expr {
        TypedExpr::EffectCall { effect, .. } | TypedExpr::EffectInvoke { effect, .. } => {
            effect_value_type(effect)
        }
        TypedExpr::DoBlock { .. } => {
            effect_value_type(&crate::typed::effect::infer_compact_effect(expr))
        }
        _ => inferred_type_from_expr(expr),
    }
}

pub(crate) fn effect_from_value_type(type_ref: &TypedType) -> Option<TypedEffect> {
    let TypedType::Named { name, arguments } = type_ref else {
        return None;
    };
    let [environment, failure, success] = arguments.as_slice() else {
        return None;
    };
    (name == "Effect").then(|| TypedEffect {
        environment: environment.clone(),
        failure: failure.clone(),
        success: success.clone(),
    })
}

pub(crate) fn effect_success_type_from_expr(expr: &TypedExpr) -> TypedType {
    effect_from_value_type(&application_argument_type_from_expr(expr))
        .map(|effect| effect.success)
        .unwrap_or_else(|| inferred_type_from_expr(expr))
}

/// Whether a type is spelled as the Prelude `Never`: the bare name, or the
/// canonical owner that a module with its own `Never` type uses for it.
pub(crate) fn is_prelude_never(type_ref: &TypedType) -> bool {
    match type_ref {
        TypedType::Named { name, arguments } => name == "Never" && arguments.is_empty(),
        TypedType::ExternalNamed {
            canonical,
            arguments,
            ..
        } => canonical == "std/prelude::Never" && arguments.is_empty(),
        _ => false,
    }
}

pub(crate) fn effect_value_type(effect: &TypedEffect) -> TypedType {
    TypedType::Named {
        name: "Effect".to_owned(),
        arguments: vec![
            effect.environment.clone(),
            effect.failure.clone(),
            effect.success.clone(),
        ],
    }
}

pub(crate) fn typed_type_contains_hole(type_ref: &TypedType) -> bool {
    match type_ref {
        TypedType::TypeFunction { body, .. } => typed_type_contains_hole(body),
        TypedType::TypeFunctionParameter { .. } => false,
        TypedType::Hole => true,
        TypedType::Named { arguments, .. } | TypedType::ExternalNamed { arguments, .. } => {
            arguments.iter().any(typed_type_contains_hole)
        }
        TypedType::Record { fields, .. } => fields
            .iter()
            .any(|field| typed_type_contains_hole(&field.type_ref)),
        TypedType::RequirementMerge { operands } => operands.iter().any(typed_type_contains_hole),
        TypedType::Tuple { elements } => elements.iter().any(typed_type_contains_hole),
        TypedType::Function { parameter, result } => {
            typed_type_contains_hole(parameter) || typed_type_contains_hole(result)
        }
    }
}

/// A requirement row keeps one field per name when the types are the same
/// service. Two spellings of one canonical service collapse. A `Named` type
/// is not compared by spelling: it may be a type parameter or a local type.
/// An unresolved `with Clock` is hydrated to `std/clock::Clock` before this
/// merge, so that shorthand still meets the standard provider. Different
/// types stay side by side and remain a requirement conflict.
fn absorb_requirement_field(
    fields: &mut Vec<crate::TypedRecordField>,
    field: crate::TypedRecordField,
) {
    if fields.iter().any(|existing| {
        existing.name == field.name && requirement_types_match(&existing.type_ref, &field.type_ref)
    }) {
        return;
    }
    fields.push(field);
}

fn requirement_types_match(left: &TypedType, right: &TypedType) -> bool {
    if left == right {
        return true;
    }
    match (left, right) {
        (
            TypedType::ExternalNamed {
                canonical: left_canonical,
                arguments: left_arguments,
                ..
            },
            TypedType::ExternalNamed {
                canonical: right_canonical,
                arguments: right_arguments,
                ..
            },
        ) if left_canonical == right_canonical && left_arguments == right_arguments => true,
        _ => false,
    }
}

pub(crate) fn normalize_requirement_merge(operands: Vec<TypedType>) -> TypedType {
    let mut pending = operands;
    let mut flattened = Vec::new();
    while let Some(operand) = pending.pop() {
        match operand {
            TypedType::RequirementMerge { operands } => pending.extend(operands),
            operand => flattened.push(operand),
        }
    }
    flattened.reverse();

    let mut fields = Vec::new();
    let mut unresolved = Vec::new();
    for operand in flattened {
        match operand {
            TypedType::Record {
                closed: true,
                fields: operand_fields,
            } => {
                for field in operand_fields {
                    absorb_requirement_field(&mut fields, field);
                }
            }
            operand => unresolved.push(operand),
        }
    }
    fields.sort_by(|left, right| left.name.cmp(&right.name));
    unresolved.sort_by_key(|operand| {
        crate::TypeDocument::from_typed_type(operand).render(crate::TypeRenderOptions::default())
    });
    if !fields.is_empty() {
        unresolved.push(TypedType::Record {
            closed: true,
            fields,
        });
    }
    match unresolved.len() {
        0 => TypedType::Record {
            closed: true,
            fields: Vec::new(),
        },
        1 => unresolved.pop().expect("single requirement operand"),
        _ => TypedType::RequirementMerge {
            operands: unresolved,
        },
    }
}
