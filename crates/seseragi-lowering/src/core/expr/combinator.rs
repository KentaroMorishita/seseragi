//! The function combinators of the Prelude (spec 9.1) have no runtime entry.
//! Each use becomes ordinary Core lets, calls and lambdas, so every backend
//! runs them without a runtime export:
//!
//! - `identity x` is `x`
//! - `const a b` is `a`
//! - `compose f g x` is `f (g x)`
//! - `flip f b a` is `f a b`
//!
//! The combinator's own arguments are bound in source order before the body
//! runs, so each is evaluated exactly once, as for any other call. Missing
//! arguments become lambdas. Arguments past the combinator's own arity are
//! applied to its result one stage at a time, and each stage runs before the
//! next argument is evaluated, as in an ordinary curried call.
use super::{CoreExpr, CoreParameter, CoreStatement};
use crate::failure::{core_error, Lowered};
use crate::{CoreType, SourceSpan};

pub(super) fn combinator_arity(name: &str) -> Option<usize> {
    match name {
        "std/prelude::identity" => Some(1),
        "std/prelude::const" => Some(2),
        "std/prelude::compose" | "std/prelude::flip" => Some(3),
        _ => None,
    }
}

/// Expands a checked combinator use. `full_type` is the curried type of the
/// combinator at this use, including the arrows of any extra arguments.
pub(super) fn lower_combinator(
    name: &str,
    arguments: Vec<CoreExpr>,
    full_type: CoreType,
    origin: &SourceSpan,
) -> Lowered<CoreExpr> {
    let arity = combinator_arity(name).expect("caller checked the combinator name");
    let prefix = format!("__ssrg$combinator${}_{}", origin.start, origin.end);
    let mut parameter_types = Vec::with_capacity(arity);
    let mut result_type = full_type;
    for _ in 0..arity {
        let CoreType::Function { parameter, result } = result_type else {
            return Err(core_error("checked combinator keeps its source arrows").at(origin));
        };
        parameter_types.push(*parameter);
        result_type = *result;
    }
    let names = (0..arity)
        .map(|index| format!("{prefix}$arg{index}"))
        .collect::<Vec<_>>();
    let values = names
        .iter()
        .zip(&parameter_types)
        .map(|(name, type_ref)| variable(name, type_ref, origin))
        .collect::<Vec<_>>();
    let body = match name {
        "std/prelude::identity" | "std/prelude::const" => values[0].clone(),
        "std/prelude::compose" => {
            let inner_type = function_result(&parameter_types[1], origin)?;
            let inner_name = format!("{prefix}$inner");
            sequence(
                vec![binding(
                    &inner_name,
                    &inner_type,
                    call(&names[1], values[2].clone(), inner_type.clone(), origin),
                    origin,
                )],
                call(
                    &names[0],
                    variable(&inner_name, &inner_type, origin),
                    result_type.clone(),
                    origin,
                ),
                origin,
            )
        }
        "std/prelude::flip" => {
            let partial_type = function_result(&parameter_types[0], origin)?;
            let partial_name = format!("{prefix}$partial");
            sequence(
                vec![binding(
                    &partial_name,
                    &partial_type,
                    call(&names[0], values[2].clone(), partial_type.clone(), origin),
                    origin,
                )],
                call(
                    &partial_name,
                    values[1].clone(),
                    result_type.clone(),
                    origin,
                ),
                origin,
            )
        }
        _ => unreachable!("combinator_arity names every combinator"),
    };

    let supplied = arguments.len().min(arity);
    let mut arguments = arguments.into_iter();
    let mut statements = Vec::new();
    for index in 0..supplied {
        let value = arguments.next().expect("supplied argument");
        statements.push(binding(
            &names[index],
            &parameter_types[index],
            value,
            origin,
        ));
    }
    let extra = arguments.collect::<Vec<_>>();

    // Wrap the missing source parameters around the body, innermost last.
    let mut expression = body;
    let mut lambda_type = result_type.clone();
    for index in (supplied..arity).rev() {
        lambda_type = CoreType::Function {
            parameter: Box::new(parameter_types[index].clone()),
            result: Box::new(lambda_type),
        };
        expression = CoreExpr::Lambda {
            parameter: CoreParameter {
                id: names[index].clone(),
                kind: "named".to_owned(),
                type_ref: parameter_types[index].clone(),
            },
            body: Box::new(expression),
            type_ref: lambda_type.clone(),
            origin: origin.clone(),
        };
    }

    // Apply the arguments past the combinator's arity to its result, one
    // stage at a time, as an ordinary curried call does: each stage is
    // applied before the next source argument is evaluated (spec 3.1).
    let mut stage_type = result_type;
    for (index, value) in extra.into_iter().enumerate() {
        let CoreType::Function { parameter, result } = stage_type else {
            return Err(
                core_error("checked combinator result takes the extra arguments").at(origin),
            );
        };
        let stage = format!("{prefix}$stage{index}");
        let argument = format!("{prefix}$extra{index}");
        let parameter = *parameter;
        let next_type = *result;
        statements.push(binding(
            &stage,
            &CoreType::Function {
                parameter: Box::new(parameter.clone()),
                result: Box::new(next_type.clone()),
            },
            expression,
            origin,
        ));
        statements.push(binding(&argument, &parameter, value, origin));
        expression = call(
            &stage,
            variable(&argument, &parameter, origin),
            next_type.clone(),
            origin,
        );
        stage_type = next_type;
    }

    Ok(if statements.is_empty() {
        expression
    } else {
        sequence(statements, expression, origin)
    })
}

fn function_result(type_ref: &CoreType, origin: &SourceSpan) -> Lowered<CoreType> {
    match type_ref {
        CoreType::Function { result, .. } => Ok(result.as_ref().clone()),
        _ => Err(core_error("checked combinator argument is a function").at(origin)),
    }
}

fn variable(name: &str, type_ref: &CoreType, origin: &SourceSpan) -> CoreExpr {
    CoreExpr::Variable {
        name: name.to_owned(),
        callable_signature: None,
        evidence: vec![],
        type_ref: type_ref.clone(),
        origin: origin.clone(),
    }
}

fn binding(name: &str, type_ref: &CoreType, value: CoreExpr, origin: &SourceSpan) -> CoreStatement {
    CoreStatement::PureLet {
        type_parameters: vec![],
        name: name.to_owned(),
        type_ref: type_ref.clone(),
        value,
        origin: origin.clone(),
    }
}

fn sequence(statements: Vec<CoreStatement>, result: CoreExpr, origin: &SourceSpan) -> CoreExpr {
    CoreExpr::Sequence {
        statements,
        result: Box::new(result),
        origin: origin.clone(),
    }
}

fn call(callee: &str, argument: CoreExpr, type_ref: CoreType, origin: &SourceSpan) -> CoreExpr {
    CoreExpr::Call {
        callee: callee.to_owned(),
        arguments: vec![argument],
        callee_signature: None,
        evidence: vec![],
        deferred_evidence_parameters: vec![],
        deferred_evidence_type_constructor_parameters: vec![],
        evidence_argument_index: None,
        trait_dispatch: None,
        type_ref,
        origin: origin.clone(),
    }
}
