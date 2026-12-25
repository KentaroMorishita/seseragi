use crate::failure::{core_error, Lowered};
use crate::{source_span, CoreType};
use seseragi_semantics::{
    TypedBlockStatement, TypedCallEvidence, TypedComprehensionClause, TypedDoStatement, TypedExpr,
    TypedModulePatternBinding, TypedMonadDoStatement, TypedParameter, TypedPattern,
    TypedRecordValueItem, TypedTemplatePart, TypedType,
};
use seseragi_syntax::{ByteSpan, Visibility};

use super::decision::{
    lower_match, lower_pattern_binding_plan, projection_expression, typed_expr_type,
    CoreDecisionBinding, CorePatternBindingPlan,
};
use super::types::lower_typed_type;
use super::{
    CoreBinding, CoreCallEvidence, CoreComprehensionClause, CoreExpr, CoreMonadDoStatement,
    CoreParameter, CorePattern, CoreRecordValueItem, CoreStatement, CoreTemplatePart,
};

mod combinator;
mod operator;

pub(super) fn lower_effect_body(source: &str, body: TypedExpr) -> Lowered<CoreExpr> {
    Ok(match body {
        TypedExpr::EffectCall {
            operation,
            effect,
            arguments,
            origin,
        } => CoreExpr::EffectOperation {
            operation: lower_effect_operation(&operation),
            requirements: lower_typed_type(effect.environment),
            failure: lower_typed_type(effect.failure),
            success: lower_typed_type(effect.success),
            arguments: lower_exprs(source, arguments)?,
            origin: source_span(source, origin),
        },
        TypedExpr::EffectInvoke {
            callee,
            callee_signature,
            effect,
            arguments,
            evidence,
            origin,
        } => CoreExpr::EffectInvoke {
            callee,
            callee_signature: callee_signature.map(lower_call_signature),
            requirements: lower_typed_type(effect.environment),
            failure: lower_typed_type(effect.failure),
            success: lower_typed_type(effect.success),
            arguments: lower_exprs(source, arguments)?,
            evidence: evidence.into_iter().map(lower_call_evidence).collect(),
            origin: source_span(source, origin),
        },
        TypedExpr::Block {
            statements,
            result,
            origin,
            ..
        } => CoreExpr::Sequence {
            statements: statements
                .into_iter()
                .map(|statement| lower_block_statement(source, statement))
                .collect::<Lowered<Vec<_>>>()?
                .into_iter()
                .flatten()
                .collect::<Vec<_>>(),
            result: Box::new(lower_expr(source, *result)?),
            origin: source_span(source, origin),
        },
        TypedExpr::DoBlock {
            statements,
            result,
            origin,
        } => {
            let statements = statements
                .into_iter()
                .map(|statement| lower_effect_statement(source, statement))
                .collect::<Lowered<Vec<_>>>()?
                .into_iter()
                .flatten()
                .collect::<Vec<_>>();
            if statements.is_empty() {
                lower_expr(source, *result)?
            } else {
                CoreExpr::Sequence {
                    statements,
                    result: Box::new(lower_expr(source, *result)?),
                    origin: source_span(source, origin),
                }
            }
        }
        expr => lower_expr(source, expr)?,
    })
}

fn lower_block_statement(
    source: &str,
    statement: TypedBlockStatement,
) -> Lowered<Vec<CoreStatement>> {
    Ok(match statement {
        TypedBlockStatement::Let {
            constraints,
            constraint_identities,
            type_parameters,
            pattern,
            value,
            origin,
        } => lower_let_pattern_statements(
            source,
            pattern,
            value,
            origin,
            type_parameters,
            constraints,
            constraint_identities,
        )?,
        TypedBlockStatement::Function {
            effect: _,
            rec_group,
            return_type,
            name,
            type_parameters,
            constraints,
            constraint_identities,
            parameters,
            body,
            origin,
        } => vec![CoreStatement::LocalFunction {
            initializer_in_outer_scope: false,
            rec_group: rec_group.map(|span| source_span(source, span)),
            return_type: return_type.map(lower_typed_type),
            name,
            type_parameters,
            constraints: constraints
                .into_iter()
                .enumerate()
                .map(|(index, constraint)| {
                    super::instances::lower_constraint_with_identity(
                        constraint,
                        constraint_identities.get(index).cloned().flatten(),
                    )
                })
                .collect(),
            parameters: parameters.iter().map(lower_parameter).collect(),
            body: lower_expr(source, body)?,
            origin: source_span(source, origin),
        }],
    })
}

pub(super) fn lower_expr(source: &str, expr: TypedExpr) -> Lowered<CoreExpr> {
    // Arithmetic chains must not retain the unrelated structural temporaries
    // from lower_structural_expr at every recursive step in debug builds.
    match expr {
        expr @ TypedExpr::Call { .. } => lower_call(source, expr),
        TypedExpr::Variable {
            name,
            type_ref,
            origin,
            ..
        } if combinator::combinator_arity(&name).is_some() => combinator::lower_combinator(
            &name,
            Vec::new(),
            lower_typed_type(type_ref),
            &source_span(source, origin),
        ),
        expr @ TypedExpr::Binary { .. } => lower_binary(source, expr),
        expr => lower_structural_expr(source, expr),
    }
}

fn lower_structural_expr(source: &str, expr: TypedExpr) -> Lowered<CoreExpr> {
    Ok(match expr {
        TypedExpr::Call { .. } | TypedExpr::Binary { .. } => {
            // lower_expr dispatches these variants before calling this helper.
            unreachable!("calls and binary expressions are dispatched separately")
        }
        TypedExpr::Unit { origin, .. } => CoreExpr::Unit {
            origin: source_span(source, origin),
        },
        TypedExpr::Integer { value, origin, .. } => CoreExpr::Integer {
            value,
            origin: source_span(source, origin),
        },
        TypedExpr::Float { value, origin, .. } => CoreExpr::Float64 {
            value,
            origin: source_span(source, origin),
        },
        TypedExpr::Char { value, origin, .. } => CoreExpr::Char {
            value,
            origin: source_span(source, origin),
        },
        TypedExpr::String { value, origin, .. } => CoreExpr::String {
            value,
            origin: source_span(source, origin),
        },
        TypedExpr::Template { parts, origin, .. } => CoreExpr::Template {
            parts: parts
                .into_iter()
                .map(|part| lower_template_part(source, part))
                .collect::<Lowered<Vec<_>>>()?,
            origin: source_span(source, origin),
        },
        TypedExpr::Boolean { value, origin, .. } => CoreExpr::Boolean {
            value,
            origin: source_span(source, origin),
        },
        TypedExpr::Variable {
            name,
            callable_signature,
            evidence,
            type_ref,
            origin,
        } => CoreExpr::Variable {
            name: canonical_prelude_reference(name),
            callable_signature: callable_signature.map(lower_call_signature),
            evidence: evidence.into_iter().map(lower_call_evidence).collect(),
            type_ref: lower_typed_type(type_ref),
            origin: source_span(source, origin),
        },
        TypedExpr::Lambda {
            parameter,
            body,
            type_ref,
            origin,
        } => CoreExpr::Lambda {
            parameter: lower_parameter(&parameter),
            body: Box::new(lower_expr(source, *body)?),
            type_ref: lower_typed_type(type_ref),
            origin: source_span(source, origin),
        },
        TypedExpr::Tuple {
            elements,
            type_ref,
            origin,
        } => CoreExpr::Tuple {
            elements: lower_exprs(source, elements)?,
            type_ref: lower_typed_type(type_ref),
            origin: source_span(source, origin),
        },
        TypedExpr::FieldAccess {
            receiver,
            field,
            type_ref,
            origin,
        } => CoreExpr::FieldAccess {
            receiver: Box::new(lower_expr(source, *receiver)?),
            field,
            type_ref: lower_typed_type(type_ref),
            origin: source_span(source, origin),
        },
        TypedExpr::OptionalFieldAccess {
            receiver,
            field,
            type_ref,
            origin,
        } => CoreExpr::OptionalFieldAccess {
            receiver: Box::new(lower_expr(source, *receiver)?),
            field,
            type_ref: lower_typed_type(type_ref),
            origin: source_span(source, origin),
        },
        TypedExpr::Record {
            items,
            type_ref,
            origin,
        } => CoreExpr::Record {
            items: items
                .into_iter()
                .map(|item| {
                    Ok(match item {
                        TypedRecordValueItem::Field {
                            name,
                            value,
                            origin,
                        } => CoreRecordValueItem::Field {
                            name,
                            value: lower_expr(source, value)?,
                            origin: source_span(source, origin),
                        },
                        TypedRecordValueItem::Spread { value, origin } => {
                            CoreRecordValueItem::Spread {
                                visible: visible_record_type(&value),
                                value: lower_expr(source, value)?,
                                origin: source_span(source, origin),
                            }
                        }
                    })
                })
                .collect::<Lowered<Vec<_>>>()?,
            type_ref: lower_typed_type(type_ref),
            origin: source_span(source, origin),
        },
        TypedExpr::Array {
            elements,
            type_ref,
            origin,
        } => CoreExpr::Array {
            elements: lower_exprs(source, elements)?,
            type_ref: lower_typed_type(type_ref),
            origin: source_span(source, origin),
        },
        TypedExpr::List {
            elements,
            type_ref,
            origin,
        } => CoreExpr::List {
            elements: lower_exprs(source, elements)?,
            type_ref: lower_typed_type(type_ref),
            origin: source_span(source, origin),
        },
        TypedExpr::ArrayComprehension {
            element,
            clauses,
            type_ref,
            origin,
        } => CoreExpr::ArrayComprehension {
            element: Box::new(lower_expr(source, *element)?),
            clauses: clauses
                .into_iter()
                .map(|clause| lower_comprehension_clause(source, clause))
                .collect::<Lowered<Vec<_>>>()?,
            type_ref: lower_typed_type(type_ref),
            origin: source_span(source, origin),
        },
        TypedExpr::ListComprehension {
            element,
            clauses,
            type_ref,
            origin,
        } => CoreExpr::ListComprehension {
            element: Box::new(lower_expr(source, *element)?),
            clauses: clauses
                .into_iter()
                .map(|clause| lower_comprehension_clause(source, clause))
                .collect::<Lowered<Vec<_>>>()?,
            type_ref: lower_typed_type(type_ref),
            origin: source_span(source, origin),
        },
        TypedExpr::Unary {
            operator,
            operand,
            type_ref,
            origin,
        } => CoreExpr::Unary {
            operator,
            operand: Box::new(lower_expr(source, *operand)?),
            type_ref: lower_typed_type(type_ref),
            origin: source_span(source, origin),
        },
        TypedExpr::If {
            condition,
            then_branch,
            else_branch,
            type_ref,
            origin,
        } => CoreExpr::If {
            condition: Box::new(lower_expr(source, *condition)?),
            then_branch: Box::new(lower_expr(source, *then_branch)?),
            else_branch: Box::new(lower_expr(source, *else_branch)?),
            type_ref: lower_typed_type(type_ref),
            origin: source_span(source, origin),
        },
        TypedExpr::Match {
            scrutinee,
            arms,
            exhaustive,
            type_ref,
            origin,
        } => lower_match(source, *scrutinee, arms, exhaustive, type_ref, origin)?,
        TypedExpr::EffectCall {
            operation,
            effect,
            arguments,
            origin,
        } => CoreExpr::EffectOperation {
            operation: lower_effect_operation(&operation),
            requirements: lower_typed_type(effect.environment),
            failure: lower_typed_type(effect.failure),
            success: lower_typed_type(effect.success),
            arguments: lower_exprs(source, arguments)?,
            origin: source_span(source, origin),
        },
        TypedExpr::EffectInvoke {
            callee,
            callee_signature,
            effect,
            arguments,
            evidence,
            origin,
        } => CoreExpr::EffectInvoke {
            callee,
            callee_signature: callee_signature.map(lower_call_signature),
            requirements: lower_typed_type(effect.environment),
            failure: lower_typed_type(effect.failure),
            success: lower_typed_type(effect.success),
            arguments: lower_exprs(source, arguments)?,
            evidence: evidence.into_iter().map(lower_call_evidence).collect(),
            origin: source_span(source, origin),
        },
        TypedExpr::Block {
            statements,
            result,
            origin,
            ..
        } => CoreExpr::Sequence {
            statements: statements
                .into_iter()
                .map(|statement| lower_block_statement(source, statement))
                .collect::<Lowered<Vec<_>>>()?
                .into_iter()
                .flatten()
                .collect::<Vec<_>>(),
            result: Box::new(lower_expr(source, *result)?),
            origin: source_span(source, origin),
        },
        TypedExpr::DoBlock {
            statements,
            result,
            origin,
        } => CoreExpr::Sequence {
            statements: statements
                .into_iter()
                .map(|statement| lower_expr_statement(source, statement))
                .collect::<Lowered<Vec<_>>>()?
                .into_iter()
                .flatten()
                .collect::<Vec<_>>(),
            result: Box::new(lower_expr(source, *result)?),
            origin: source_span(source, origin),
        },
        TypedExpr::MonadDo {
            statements,
            result,
            evidence,
            type_ref,
            origin,
        } => CoreExpr::MonadDo {
            statements: statements
                .into_iter()
                .map(|statement| lower_monad_do_statement(source, statement))
                .collect::<Lowered<Vec<_>>>()?
                .into_iter()
                .flatten()
                .collect::<Vec<_>>(),
            result: Box::new(lower_expr(source, *result)?),
            evidence: lower_call_evidence(evidence),
            type_ref: lower_typed_type(type_ref),
            origin: source_span(source, origin),
        },
    })
}

fn lower_call(source: &str, expr: TypedExpr) -> Lowered<CoreExpr> {
    let TypedExpr::Call {
        callee,
        arguments,
        callee_signature,
        evidence,
        deferred_evidence_parameters,
        deferred_evidence_type_constructor_parameters,
        evidence_argument_index,
        trait_dispatch,
        type_ref,
        origin,
    } = expr
    else {
        // lower_expr calls this helper only for TypedExpr::Call.
        unreachable!("call lowering requires a call expression")
    };
    let argument_types: Vec<_> = arguments
        .iter()
        .map(super::decision::typed_expr_type)
        .map(lower_typed_type)
        .collect();
    if combinator::combinator_arity(&callee).is_some() && trait_dispatch.is_none() {
        let full_type =
            argument_types
                .iter()
                .rev()
                .fold(lower_typed_type(type_ref), |result, parameter| {
                    CoreType::Function {
                        parameter: Box::new(parameter.clone()),
                        result: Box::new(result),
                    }
                });
        return combinator::lower_combinator(
            &callee,
            lower_exprs(source, arguments)?,
            full_type,
            &source_span(source, origin),
        );
    }
    let call = CoreExpr::Call {
        callee: canonical_prelude_reference(callee),
        arguments: lower_exprs(source, arguments)?,
        callee_signature: callee_signature.map(lower_call_signature),
        evidence: evidence.into_iter().map(lower_call_evidence).collect(),
        deferred_evidence_parameters: deferred_evidence_parameters
            .into_iter()
            .map(lower_typed_type)
            .collect(),
        deferred_evidence_type_constructor_parameters,
        evidence_argument_index,
        trait_dispatch: trait_dispatch.map(|dispatch| super::CoreTraitDispatch {
            trait_identity: dispatch.trait_identity,
            method: dispatch.method,
            method_contract: dispatch.method_contract.map(|contract| {
                super::CoreTraitMethodContract {
                    parameters: contract
                        .parameters
                        .into_iter()
                        .map(lower_typed_type)
                        .collect(),
                    constraints: contract
                        .constraints
                        .into_iter()
                        .enumerate()
                        .map(|(index, constraint)| {
                            super::instances::lower_constraint_with_identity(
                                constraint,
                                contract.constraint_identities.get(index).cloned().flatten(),
                            )
                        })
                        .collect(),
                }
            }),
            checked_parameters: dispatch
                .checked_parameters
                .into_iter()
                .map(lower_typed_type)
                .collect(),
        }),
        type_ref: lower_typed_type(type_ref),
        origin: source_span(source, origin),
    };
    operator::lower_trait_operator(call, argument_types)
}

fn lower_binary(source: &str, expr: TypedExpr) -> Lowered<CoreExpr> {
    let TypedExpr::Binary {
        operator,
        left,
        right,
        evidence,
        type_ref,
        origin,
    } = expr
    else {
        // lower_expr calls this helper only for TypedExpr::Binary.
        unreachable!("binary lowering requires a binary expression")
    };
    if operator == "??" {
        return super::decision::lower_fallback(source, *left, *right, type_ref, origin);
    }
    let origin = source_span(source, origin);
    let type_ref = lower_typed_type(type_ref);
    Ok(if matches!(operator.as_str(), "&&" | "||") {
        let left = Box::new(lower_expr(source, *left)?);
        let right = Box::new(lower_expr(source, *right)?);
        let (then_branch, else_branch) = if operator == "&&" {
            (
                right,
                Box::new(CoreExpr::Boolean {
                    value: false,
                    origin: origin.clone(),
                }),
            )
        } else {
            (
                Box::new(CoreExpr::Boolean {
                    value: true,
                    origin: origin.clone(),
                }),
                right,
            )
        };
        CoreExpr::If {
            condition: left,
            then_branch,
            else_branch,
            type_ref,
            origin,
        }
    } else {
        CoreExpr::Binary {
            operator,
            left: Box::new(lower_expr(source, *left)?),
            right: Box::new(lower_expr(source, *right)?),
            evidence: evidence.into_iter().map(lower_call_evidence).collect(),
            type_ref,
            origin,
        }
    })
}

fn lower_template_part(source: &str, part: TypedTemplatePart) -> Lowered<CoreTemplatePart> {
    Ok(match part {
        TypedTemplatePart::Text { value, origin } => CoreTemplatePart::Text {
            value,
            origin: source_span(source, origin),
        },
        TypedTemplatePart::Interpolation {
            value,
            evidence,
            trait_identity,
            origin,
        } => CoreTemplatePart::Interpolation {
            value: lower_expr(source, *value)?,
            evidence: evidence.map(lower_call_evidence),
            trait_identity,
            origin: source_span(source, origin),
        },
    })
}

fn lower_comprehension_clause(
    source: &str,
    clause: TypedComprehensionClause,
) -> Lowered<CoreComprehensionClause> {
    Ok(match clause {
        TypedComprehensionClause::Generator {
            pattern,
            source: values,
            evidence,
            origin,
        } => CoreComprehensionClause::Generator {
            pattern: lower_pattern(source, pattern),
            source: lower_expr(source, values)?,
            evidence: lower_call_evidence(evidence),
            origin: source_span(source, origin),
        },
        TypedComprehensionClause::Guard { condition, origin } => CoreComprehensionClause::Guard {
            condition: lower_expr(source, condition)?,
            origin: source_span(source, origin),
        },
    })
}

fn lower_pattern(source: &str, pattern: TypedPattern) -> CorePattern {
    match pattern {
        TypedPattern::Integer {
            value,
            type_ref,
            origin,
        } => CorePattern::Integer {
            value,
            type_ref: lower_typed_type(type_ref),
            origin: source_span(source, origin),
        },
        TypedPattern::Char {
            value,
            type_ref,
            origin,
        } => CorePattern::Char {
            value,
            type_ref: lower_typed_type(type_ref),
            origin: source_span(source, origin),
        },
        TypedPattern::String {
            value,
            type_ref,
            origin,
        } => CorePattern::String {
            value,
            type_ref: lower_typed_type(type_ref),
            origin: source_span(source, origin),
        },
        TypedPattern::Boolean {
            value,
            type_ref,
            origin,
        } => CorePattern::Boolean {
            value,
            type_ref: lower_typed_type(type_ref),
            origin: source_span(source, origin),
        },
        TypedPattern::Binding {
            name,
            type_ref,
            origin,
            ..
        } => CorePattern::Binding {
            name,
            type_ref: lower_typed_type(type_ref),
            origin: source_span(source, origin),
        },
        TypedPattern::Wildcard { type_ref, origin } => CorePattern::Wildcard {
            type_ref: lower_typed_type(type_ref),
            origin: source_span(source, origin),
        },
        TypedPattern::Constructor {
            symbol,
            argument,
            type_ref,
            origin,
        } => CorePattern::Constructor {
            symbol,
            argument: argument.map(|argument| Box::new(lower_pattern(source, *argument))),
            type_ref: lower_typed_type(type_ref),
            origin: source_span(source, origin),
        },
        TypedPattern::Tuple {
            elements,
            type_ref,
            origin,
        } => CorePattern::Tuple {
            elements: elements
                .into_iter()
                .map(|element| lower_pattern(source, element))
                .collect(),
            type_ref: lower_typed_type(type_ref),
            origin: source_span(source, origin),
        },
        TypedPattern::Array {
            elements,
            rest,
            type_ref,
            origin,
        } => CorePattern::Array {
            elements: elements
                .into_iter()
                .map(|element| lower_pattern(source, element))
                .collect(),
            rest: rest.map(|rest| Box::new(lower_pattern(source, *rest))),
            type_ref: lower_typed_type(type_ref),
            origin: source_span(source, origin),
        },
        TypedPattern::List {
            elements,
            rest,
            type_ref,
            origin,
        } => CorePattern::List {
            elements: elements
                .into_iter()
                .map(|element| lower_pattern(source, element))
                .collect(),
            rest: rest.map(|rest| Box::new(lower_pattern(source, *rest))),
            type_ref: lower_typed_type(type_ref),
            origin: source_span(source, origin),
        },
        TypedPattern::Record {
            fields,
            type_ref,
            origin,
        } => CorePattern::Record {
            fields: fields
                .into_iter()
                .map(|field| super::CoreRecordPatternField {
                    name: field.name,
                    optional: field.optional,
                    pattern: lower_pattern(source, field.pattern),
                    origin: source_span(source, field.origin),
                })
                .collect(),
            type_ref: lower_typed_type(type_ref),
            origin: source_span(source, origin),
        },
        TypedPattern::Invalid { origin } => CorePattern::Invalid {
            origin: source_span(source, origin),
        },
    }
}

fn lower_call_evidence(evidence: TypedCallEvidence) -> CoreCallEvidence {
    CoreCallEvidence {
        constraint: super::instances::lower_constraint_with_identity(
            evidence.constraint,
            evidence.trait_identity,
        ),
        evidence: super::instances::lower_instance_evidence(evidence.evidence),
    }
}

fn lower_call_signature(
    signature: seseragi_semantics::TypedCallSignature,
) -> super::CoreCallSignature {
    super::CoreCallSignature {
        type_parameters: signature.type_parameters,
        parameters: signature
            .parameters
            .into_iter()
            .map(lower_typed_type)
            .collect(),
        result: lower_typed_type(signature.result),
        instantiated_type_arguments: signature
            .instantiated_type_arguments
            .into_iter()
            .map(lower_typed_type)
            .collect(),
        argument_types: signature
            .argument_types
            .into_iter()
            .map(lower_typed_type)
            .collect(),
    }
}

pub(super) fn lower_parameter(parameter: &TypedParameter) -> CoreParameter {
    match parameter {
        TypedParameter::ImplicitUnit { type_ref } => CoreParameter {
            // Source identifiers cannot contain `$`.
            id: "$ssrg$unit".to_owned(),
            kind: "implicit".to_owned(),
            type_ref: lower_typed_type(type_ref.clone()),
        },
        TypedParameter::Named { name, type_ref, .. } => CoreParameter {
            id: name.clone(),
            kind: "named".to_owned(),
            type_ref: lower_typed_type(type_ref.clone()),
        },
    }
}

fn lower_exprs(source: &str, expressions: Vec<TypedExpr>) -> Lowered<Vec<CoreExpr>> {
    expressions
        .into_iter()
        .map(|expression| lower_expr(source, expression))
        .collect()
}

pub(super) fn peel_lambdas(mut value: TypedExpr) -> (Vec<TypedParameter>, TypedExpr) {
    let mut parameters = Vec::new();
    while let TypedExpr::Lambda {
        parameter, body, ..
    } = value
    {
        parameters.push(parameter);
        value = *body;
    }
    (parameters, value)
}

fn lower_let_pattern_statements(
    source: &str,
    pattern: TypedPattern,
    value: TypedExpr,
    origin: ByteSpan,
    type_parameters: Vec<seseragi_syntax::TypeParameter>,
    constraints: Vec<seseragi_semantics::TypedConstraint>,
    constraint_identities: Vec<Option<String>>,
) -> Lowered<Vec<CoreStatement>> {
    if constraints.is_empty() {
        return lower_pure_pattern_statements(source, pattern, value, origin, type_parameters);
    }
    let TypedPattern::Binding { name, .. } = pattern else {
        return Err(
            core_error("generalized lambda must have one binding").at(&source_span(
                source,
                super::decision::typed_pattern_origin(&pattern),
            )),
        );
    };
    let (parameters, body) = peel_lambdas(value);
    Ok(vec![CoreStatement::LocalFunction {
        initializer_in_outer_scope: true,
        rec_group: None,
        return_type: None,
        name,
        type_parameters,
        constraints: constraints
            .into_iter()
            .enumerate()
            .map(|(index, constraint)| {
                super::instances::lower_constraint_with_identity(
                    constraint,
                    constraint_identities.get(index).cloned().flatten(),
                )
            })
            .collect(),
        parameters: parameters.iter().map(lower_parameter).collect(),
        body: lower_expr(source, body)?,
        origin: source_span(source, origin),
    }])
}

fn lower_pure_pattern_statements(
    source: &str,
    pattern: TypedPattern,
    value: TypedExpr,
    origin: ByteSpan,
    type_parameters: Vec<seseragi_syntax::TypeParameter>,
) -> Lowered<Vec<CoreStatement>> {
    let mut statements = lower_core_pattern_statements(
        source,
        pattern,
        lower_expr(source, value)?,
        origin,
        false,
        &type_parameters,
    );
    if let [CoreStatement::PureLet {
        type_parameters: parameters,
        ..
    }] = statements.as_mut_slice()
    {
        *parameters = type_parameters;
    }
    Ok(statements)
}

/// A destructured generalized let, such as `let (p, q) = (Nothing, Nothing)`,
/// gives the temporary every parameter of the value and each name only those
/// its own type mentions. The projection for one name binds that name alone
/// and reads the other parts at an unknown type, so its initializer names no
/// parameter the name does not introduce.
fn generic_projection(
    temporary: &str,
    plan: &CorePatternBindingPlan,
    binding: &CoreDecisionBinding,
    type_parameters: &[seseragi_syntax::TypeParameter],
) -> (Vec<seseragi_syntax::TypeParameter>, CoreExpr) {
    let (own, erased): (Vec<_>, Vec<_>) = type_parameters
        .iter()
        .cloned()
        .partition(|parameter| binding.type_ref.mentions_type_parameter(&parameter.name));
    if type_parameters.is_empty() {
        return (own, projection_expression(temporary, plan, binding));
    }
    let erased = erased
        .iter()
        .map(|parameter| parameter.name.as_str())
        .collect::<Vec<_>>();
    let plan = CorePatternBindingPlan {
        input_type: plan.input_type.erase_type_parameters(&erased),
        tests: plan.tests.clone(),
        bindings: vec![binding.clone()],
        origin: plan.origin.clone(),
    };
    let value = projection_expression(temporary, &plan, binding);
    (own, value)
}

fn lower_bind_pattern_statements(
    source: &str,
    pattern: TypedPattern,
    value: CoreExpr,
    origin: ByteSpan,
    fails_with_js_error: bool,
) -> Vec<CoreStatement> {
    let mut statements = lower_core_pattern_statements(source, pattern, value, origin, true, &[]);
    if let Some(CoreStatement::Bind {
        observes_js_error, ..
    }) = statements.first_mut()
    {
        *observes_js_error = fails_with_js_error;
    }
    statements
}

fn fails_with_js_error(action: &TypedExpr) -> bool {
    let (TypedType::Named { name, arguments }
    | TypedType::ExternalNamed {
        name, arguments, ..
    }) = typed_expr_type(action)
    else {
        return false;
    };
    name == "Effect"
        && match arguments.get(1) {
            Some(TypedType::Named { name, .. }) => name == "Js.Error",
            Some(TypedType::ExternalNamed { canonical, .. }) => {
                canonical == "std/prelude::Js.Error"
            }
            _ => false,
        }
}

fn lower_core_pattern_statements(
    source: &str,
    pattern: TypedPattern,
    value: CoreExpr,
    origin: ByteSpan,
    bind: bool,
    type_parameters: &[seseragi_syntax::TypeParameter],
) -> Vec<CoreStatement> {
    let plan = lower_pattern_binding_plan(source, pattern);
    let lowered_origin = source_span(source, origin);
    if let Some(binding) = direct_binding(&plan) {
        return vec![if bind {
            CoreStatement::Bind {
                name: binding.name.clone(),
                type_ref: binding.type_ref.clone(),
                value,
                origin: lowered_origin,
                observes_js_error: false,
            }
        } else {
            CoreStatement::PureLet {
                type_parameters: Vec::new(),
                name: binding.name.clone(),
                type_ref: binding.type_ref.clone(),
                value,
                origin: lowered_origin,
            }
        }];
    }

    let temporary = pattern_temporary(origin);
    let mut statements = vec![if bind {
        CoreStatement::Bind {
            name: temporary.clone(),
            type_ref: plan.input_type.clone(),
            value,
            origin: lowered_origin.clone(),
            observes_js_error: false,
        }
    } else {
        CoreStatement::PureLet {
            type_parameters: type_parameters.to_vec(),
            name: temporary.clone(),
            type_ref: plan.input_type.clone(),
            value,
            origin: lowered_origin.clone(),
        }
    }];
    statements.extend(plan.bindings.iter().map(|binding| {
        let (type_parameters, value) =
            generic_projection(&temporary, &plan, binding, type_parameters);
        CoreStatement::PureLet {
            type_parameters,
            name: binding.name.clone(),
            type_ref: binding.type_ref.clone(),
            value,
            origin: binding.origin.clone(),
        }
    }));
    statements
}

fn lower_monad_pattern_statements(
    source: &str,
    pattern: TypedPattern,
    value: TypedExpr,
    origin: ByteSpan,
    bind: bool,
    type_parameters: &[seseragi_syntax::TypeParameter],
) -> Lowered<Vec<CoreMonadDoStatement>> {
    let plan = lower_pattern_binding_plan(source, pattern);
    let value = lower_expr(source, value)?;
    let lowered_origin = source_span(source, origin);
    if let Some(binding) = direct_binding(&plan) {
        return Ok(vec![if bind {
            CoreMonadDoStatement::Bind {
                name: binding.name.clone(),
                type_ref: binding.type_ref.clone(),
                value,
                origin: lowered_origin,
            }
        } else {
            CoreMonadDoStatement::PureLet {
                type_parameters: Vec::new(),
                constraints: Vec::new(),
                name: binding.name.clone(),
                type_ref: binding.type_ref.clone(),
                value,
                origin: lowered_origin,
            }
        }]);
    }

    let temporary = pattern_temporary(origin);
    let mut statements = vec![if bind {
        CoreMonadDoStatement::Bind {
            name: temporary.clone(),
            type_ref: plan.input_type.clone(),
            value,
            origin: lowered_origin,
        }
    } else {
        CoreMonadDoStatement::PureLet {
            type_parameters: type_parameters.to_vec(),
            constraints: Vec::new(),
            name: temporary.clone(),
            type_ref: plan.input_type.clone(),
            value,
            origin: lowered_origin,
        }
    }];
    statements.extend(plan.bindings.iter().map(|binding| {
        let (type_parameters, value) =
            generic_projection(&temporary, &plan, binding, type_parameters);
        CoreMonadDoStatement::PureLet {
            type_parameters,
            constraints: Vec::new(),
            name: binding.name.clone(),
            type_ref: binding.type_ref.clone(),
            value,
            origin: binding.origin.clone(),
        }
    }));
    Ok(statements)
}

fn direct_binding(plan: &CorePatternBindingPlan) -> Option<&super::CoreDecisionBinding> {
    let [binding] = plan.bindings.as_slice() else {
        return None;
    };
    (plan.tests.is_empty() && binding.path.is_empty()).then_some(binding)
}

fn pattern_temporary(origin: ByteSpan) -> String {
    format!("__ssrg$pattern${}", origin.start)
}

pub(super) fn lower_top_level_pattern_binding(
    source: &str,
    module: &str,
    bindings: Vec<TypedModulePatternBinding>,
    pattern: TypedPattern,
    value: TypedExpr,
    visibility: Visibility,
    origin: ByteSpan,
    type_parameters: Vec<seseragi_syntax::TypeParameter>,
) -> Lowered<Vec<CoreBinding>> {
    let plan = lower_pattern_binding_plan(source, pattern);
    if let (true, [binding]) = (direct_binding(&plan).is_some(), bindings.as_slice()) {
        return Ok(vec![CoreBinding {
            type_parameters,
            symbol: binding.symbol.clone(),
            visibility,
            origin: source_span(source, origin),
            value: lower_expr(source, value)?,
        }]);
    }

    let temporary = pattern_temporary(origin);
    // As a local destructured `let` does, the temporary keeps every parameter
    // of the value and each name only those its own type mentions.
    let mut lowered = vec![CoreBinding {
        type_parameters: type_parameters.clone(),
        symbol: format!("{module}::{temporary}"),
        visibility: Visibility::Private,
        origin: source_span(source, origin),
        value: lower_expr(source, value)?,
    }];
    for binding in bindings {
        let Some(projection) = plan
            .bindings
            .iter()
            .find(|candidate| candidate.name == binding.name)
        else {
            continue;
        };
        let (type_parameters, value) =
            generic_projection(&temporary, &plan, projection, &type_parameters);
        lowered.push(CoreBinding {
            type_parameters,
            symbol: binding.symbol,
            visibility,
            origin: source_span(source, binding.origin),
            value,
        });
    }
    Ok(lowered)
}

fn lower_effect_statement(
    source: &str,
    statement: TypedDoStatement,
) -> Lowered<Vec<CoreStatement>> {
    Ok(match statement {
        TypedDoStatement::Effect { value } => vec![CoreStatement::Effect {
            observes_js_error: fails_with_js_error(&value),
            value: lower_effect_body(source, value)?,
        }],
        TypedDoStatement::PureLet {
            constraints,
            constraint_identities,
            type_parameters,
            pattern,
            value,
            origin,
        } => lower_let_pattern_statements(
            source,
            pattern,
            value,
            origin,
            type_parameters,
            constraints,
            constraint_identities,
        )?,
        TypedDoStatement::Bind {
            pattern,
            value,
            origin,
        } => {
            let fails = fails_with_js_error(&value);
            let value = lower_effect_body(source, value)?;
            lower_bind_pattern_statements(source, pattern, value, origin, fails)
        }
    })
}

fn lower_expr_statement(source: &str, statement: TypedDoStatement) -> Lowered<Vec<CoreStatement>> {
    Ok(match statement {
        TypedDoStatement::Effect { value } => vec![CoreStatement::Effect {
            observes_js_error: fails_with_js_error(&value),
            value: lower_expr(source, value)?,
        }],
        TypedDoStatement::PureLet {
            constraints,
            constraint_identities,
            type_parameters,
            pattern,
            value,
            origin,
        } => lower_let_pattern_statements(
            source,
            pattern,
            value,
            origin,
            type_parameters,
            constraints,
            constraint_identities,
        )?,
        TypedDoStatement::Bind {
            pattern,
            value,
            origin,
        } => {
            let fails = fails_with_js_error(&value);
            let value = lower_expr(source, value)?;
            lower_bind_pattern_statements(source, pattern, value, origin, fails)
        }
    })
}

fn lower_monad_do_statement(
    source: &str,
    statement: TypedMonadDoStatement,
) -> Lowered<Vec<CoreMonadDoStatement>> {
    Ok(match statement {
        TypedMonadDoStatement::Expression { value } => vec![CoreMonadDoStatement::Expression {
            value: lower_expr(source, value)?,
        }],
        TypedMonadDoStatement::PureLet {
            type_parameters,
            constraints,
            constraint_identities,
            pattern,
            value,
            origin,
        } => {
            // A destructured let splits only a plain value scheme; one with
            // dictionaries binds a single name (see the semantics' pattern
            // binding analysis).
            let destructured = if constraints.is_empty() {
                type_parameters.as_slice()
            } else {
                &[]
            };
            let mut statements = lower_monad_pattern_statements(
                source,
                pattern,
                value,
                origin,
                false,
                destructured,
            )?;
            if let [CoreMonadDoStatement::PureLet {
                type_parameters: parameters,
                constraints: required,
                ..
            }] = statements.as_mut_slice()
            {
                *parameters = type_parameters;
                *required = constraints
                    .into_iter()
                    .enumerate()
                    .map(|(index, constraint)| {
                        super::instances::lower_constraint_with_identity(
                            constraint,
                            constraint_identities.get(index).cloned().flatten(),
                        )
                    })
                    .collect();
            }
            statements
        }
        TypedMonadDoStatement::Bind {
            pattern,
            value,
            origin,
        } => lower_monad_pattern_statements(source, pattern, value, origin, true, &[])?,
    })
}

/// Prelude re-exports `succeed` and `fail` from `std/effect`; targets know
/// only the owning module's operation.
fn canonical_prelude_reference(name: String) -> String {
    match name.as_str() {
        "std/prelude::succeed" => "std/effect::succeed".to_owned(),
        "std/prelude::fail" => "std/effect::fail".to_owned(),
        _ => name,
    }
}

fn lower_effect_operation(operation: &str) -> String {
    match operation {
        "std/prelude::readLine" => "stdin.readLine".to_owned(),
        "std/prelude::print" => "console.print".to_owned(),
        "std/prelude::println" => "console.println".to_owned(),
        "std/effect::succeed" => "effect.succeed".to_owned(),
        "std/effect::fail" => "effect.fail".to_owned(),
        "std/effect::die" => "effect.die".to_owned(),
        "std/effect::mapError" => "effect.mapError".to_owned(),
        "std/effect::fromEither" => "effect.fromEither".to_owned(),
        other => other.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::lower_effect_operation;

    #[test]
    fn lowers_canonical_from_either_operation_name() {
        assert_eq!(
            lower_effect_operation("std/effect::fromEither"),
            "effect.fromEither"
        );
    }
}

/// The fields that a spread of `value` copies. A record literal holds exactly
/// the fields of its type, so it needs no selection.
fn visible_record_type(value: &TypedExpr) -> Option<crate::CoreType> {
    if matches!(value, TypedExpr::Record { .. }) {
        return None;
    }
    match seseragi_semantics::expression_value_type(value) {
        record @ seseragi_semantics::TypedType::Record { .. } => Some(lower_typed_type(record)),
        _ => None,
    }
}
