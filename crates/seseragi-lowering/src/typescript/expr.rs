use crate::bytes_ops::runtime_bytes_operation;
use crate::collection_ops::{runtime_collection_operation, runtime_prelude_collection_operation};
use crate::effect_ops::runtime_effect_operation;
use crate::equality_ops::{
    javascript_operator_with_evidence, strict_equality_operator_with_evidence,
};
use crate::int_ops::{runtime_int_operation, runtime_int_operation_with_evidence};
use crate::iterator_ops::runtime_iterator_operation;
use crate::json_ops::{json_decoder_factory_arity, runtime_json_operation};
use crate::list_ops::runtime_list_literal_operation;
use crate::numeric_ops::runtime_numeric_operation;
use crate::provider_service_ops::{
    runtime_provider_service_operation, runtime_provider_service_value_operation,
};
use crate::range_ops::runtime_range_operation;
use crate::regex_ops::runtime_regex_operation;
use crate::signal_ops::{runtime_signal_distinct_operation, runtime_signal_operation};
use crate::standard_ops::runtime_standard_operation;
use crate::stream_ops::runtime_stream_operation;
use crate::sum_ops::runtime_sum_constructor;
use crate::text_ops::runtime_text_operation;
use crate::trait_method_ops::{runtime_trait_method_call_operation, RuntimeTraitMethodOperation};
use crate::typescript::types::TypeScriptTypeContext;
use crate::web_html_ops::runtime_web_html_operation;
use crate::{
    CoreExpr, CoreMonadDoStatement, CoreRecordValueItem, CoreStatement, CoreTemplatePart, CoreType,
};
use seseragi_syntax::{
    standard_operator, standard_trait_operator, StandardOperatorKind, StandardTraitOperator,
};
use std::collections::BTreeMap;

use super::closed_display::selected_dictionary_expression;
use super::decision::lower_core_decision;
use super::names::{local_name, safe_identifier, source_name};
use super::types::{
    lower_core_parameter_to_typescript, render_typescript_type, type_ref_from_core_expr,
    type_ref_from_core_type, type_ref_from_core_type_with_erasure,
};
use super::{TypeScriptExpr, TypeScriptRecordValueItem, TypeScriptStatement, TypeScriptType};
use crate::failure::{missing_evidence, missing_runtime, unexpected_shape, Lowered};

mod comprehension;

#[cfg(test)]
mod std_test_tests {
    use super::*;
    use crate::{CoreCallEvidence, CoreInstanceConstraint, CoreInstanceEvidence, SourceSpan};

    fn value(name: &str) -> CoreType {
        CoreType::Named {
            name: name.into(),
            arguments: vec![],
        }
    }
    fn evidence(name: &str, index: usize) -> CoreCallEvidence {
        CoreCallEvidence {
            constraint: CoreInstanceConstraint {
                name: name.into(),
                trait_identity: Some(format!("std/prelude::{name}")),
                arguments: vec![value("String")],
            },
            evidence: CoreInstanceEvidence::Parameter { index },
        }
    }
    #[test]
    fn std_test_effect_invocations_and_pure_calls_pass_the_same_selected_methods() {
        for name in ["std/test::equal", "std/test::notEqual"] {
            let origin = SourceSpan {
                source: "test.ssrg".into(),
                start: 0,
                end: 1,
            };
            let arguments = ["left", "right"]
                .map(|text| CoreExpr::String {
                    value: text.into(),
                    origin: origin.clone(),
                })
                .to_vec();
            let evidence = vec![evidence("Eq", 0), evidence("Debug", 1)];
            let requirements = CoreType::Record {
                closed: true,
                fields: vec![],
            };
            let failure = value("std/test::TestFailure");
            let success = value("Unit");
            let invoke = CoreExpr::EffectInvoke {
                callee: name.into(),
                callee_signature: None,
                arguments: arguments.clone(),
                evidence: evidence.clone(),
                requirements: requirements.clone(),
                failure: failure.clone(),
                success: success.clone(),
                origin: origin.clone(),
            };
            let call = CoreExpr::Call {
                callee: name.into(),
                callee_signature: None,
                arguments,
                evidence,
                deferred_evidence_parameters: vec![],
                deferred_evidence_type_constructor_parameters: vec![],
                evidence_argument_index: None,
                trait_dispatch: None,
                type_ref: CoreType::Named {
                    name: "std/prelude::Effect".into(),
                    arguments: vec![requirements, failure, success],
                },
                origin,
            };
            let imports = BTreeMap::new();
            let types = TypeScriptTypeContext::default();
            let invoke = lower_core_expr_to_typescript(invoke, &imports, &types).unwrap();
            assert_eq!(
                invoke,
                lower_core_expr_to_typescript(call, &imports, &types).unwrap()
            );
            let TypeScriptExpr::RuntimeCall { arguments, .. } = invoke else {
                panic!("runtime call")
            };
            assert_eq!(arguments.len(), 4);
            assert!(
                matches!(&arguments[2], TypeScriptExpr::DictionaryCall { method, arguments, .. } if method == "eq" && arguments.is_empty())
            );
            let TypeScriptExpr::Record {
                items,
                asserted_type: None,
            } = &arguments[3]
            else {
                panic!("structural Debug dictionary")
            };
            assert!(
                matches!(items.as_slice(), [TypeScriptRecordValueItem::Field { name, value: TypeScriptExpr::FieldAccess { field, .. } }] if name == "debug" && field == "debug")
            );
        }
    }
    #[test]
    fn std_test_dictionary_adaptation_does_not_change_user_effect_calls() {
        let evidence = vec![evidence("Eq", 0), evidence("Debug", 1)];
        let dictionaries = effect_call_dictionaries(
            "app::equal",
            &evidence,
            &BTreeMap::new(),
            &TypeScriptTypeContext::default(),
        )
        .unwrap();
        assert!(dictionaries
            .iter()
            .all(|value| matches!(value, TypeScriptExpr::Identifier { .. })));
    }
}

use comprehension::lower_array_comprehension;

/// The prefix of the flag that records that a top-level value is initialized.
pub(crate) const INITIALIZED: &str = "$ssrg$initialized$";
pub(crate) const UNINITIALIZED: &str = "$ssrg$uninitialized";
pub(crate) const OBSERVE_FOREIGN_TASK: &str = "_ssrg_foreign_observeTask";

pub(super) fn lower_core_expr_to_typescript(
    expr: CoreExpr,
    imported_values: &BTreeMap<String, String>,
    imported_types: &TypeScriptTypeContext,
) -> Lowered<TypeScriptExpr> {
    // Internal failures report the innermost expression that owns them.
    let origin = crate::core_expr_origin(&expr).clone();
    let imported_types = &imported_types.with_origin(&origin);
    let early = match &expr {
        CoreExpr::Variable { name, .. }
        | CoreExpr::Call { callee: name, .. }
        | CoreExpr::EffectInvoke { callee: name, .. }
            if imported_types.reads_before_initialization(name, &origin) =>
        {
            let emitted = imported_values.get(name).cloned();
            Some((name.clone(), emitted.unwrap_or_else(|| local_name(name))))
        }
        _ => None,
    };
    let value = lower_core_expr_with_source(expr, imported_values, imported_types)
        .map_err(|error| error.at(&origin))?;
    Ok(match early {
        Some((symbol, name)) => initialized_value(&symbol, &name, value, origin, imported_types),
        None => value,
    })
}

/// Uses `value`, which reads the top-level value `symbol`, only after it is
/// initialized. An earlier use is a Defect at the read.
fn initialized_value(
    symbol: &str,
    emitted_name: &str,
    value: TypeScriptExpr,
    origin: crate::SourceSpan,
    imported_types: &TypeScriptTypeContext,
) -> TypeScriptExpr {
    let mut arguments = vec![TypeScriptExpr::String {
        value: source_name(symbol).unwrap_or_else(|| emitted_name.to_owned()),
    }];
    if imported_types.retains_runtime_sources() {
        arguments.push(TypeScriptExpr::Identifier {
            name: imported_types.runtime_source(origin),
        });
    }
    TypeScriptExpr::Conditional {
        condition: Box::new(TypeScriptExpr::Identifier {
            name: format!("{INITIALIZED}{emitted_name}"),
        }),
        then_branch: Box::new(value),
        else_branch: Box::new(TypeScriptExpr::RuntimeCall {
            callee: UNINITIALIZED.to_owned(),
            arguments,
        }),
    }
}

fn lower_core_expr_with_source(
    expr: CoreExpr,
    imported_values: &BTreeMap<String, String>,
    imported_types: &TypeScriptTypeContext,
) -> Lowered<TypeScriptExpr> {
    if !imported_types.retains_runtime_sources() {
        return lower_core_expr_unlocated(expr, imported_values, imported_types);
    }
    let locate = matches!(
        expr,
        CoreExpr::Call { .. }
            | CoreExpr::Binary { .. }
            | CoreExpr::Unary { .. }
            | CoreExpr::EffectOperation { .. }
            | CoreExpr::EffectInvoke { .. }
    );
    let builds_a_value = matches!(
        &expr,
        CoreExpr::Call { callee, .. } if imported_types.only_builds_a_value(callee)
    );
    if !locate || builds_a_value {
        return lower_core_expr_unlocated(expr, imported_values, imported_types);
    }
    let origin = crate::core_expr_origin(&expr).clone();
    let effect = match &expr {
        CoreExpr::EffectOperation { .. } | CoreExpr::EffectInvoke { .. } => true,
        CoreExpr::Call { type_ref, .. } => {
            matches!(type_ref, CoreType::Named { name, .. } if name == "Effect")
        }
        _ => false,
    };
    let mut value = lower_core_expr_unlocated(expr, imported_values, imported_types)?;
    if typescript_expr_contains_await(&value) {
        return Ok(value);
    }
    if matches!(
        value,
        TypeScriptExpr::Binary { .. } | TypeScriptExpr::Unary { .. }
    ) {
        return Ok(value);
    }
    if is_infallible_runtime_call(&value) {
        return Ok(value);
    }
    let source = TypeScriptExpr::Identifier {
        name: imported_types.runtime_source(origin),
    };
    if let TypeScriptExpr::RuntimeCall { callee, arguments } = &mut value {
        if crate::int_ops::runtime_int_operation_for_local_name(callee).is_some()
            && arguments.len() == 2
        {
            arguments.push(source);
            return Ok(value);
        }
    }
    Ok(TypeScriptExpr::RuntimeCall {
        callee: "$ssrg$atSource".to_owned(),
        arguments: vec![
            source,
            TypeScriptExpr::Lambda {
                parameter: String::new(),
                body: Box::new(value),
            },
            TypeScriptExpr::Boolean { value: effect },
        ],
    })
}

fn is_infallible_runtime_call(expr: &TypeScriptExpr) -> bool {
    match expr {
        TypeScriptExpr::TypeApplicationCall { callee, .. } => {
            callee == crate::list_ops::runtime_list_cons_operation().local_name
        }
        TypeScriptExpr::RuntimeCall { callee, .. } => {
            callee == crate::collection_ops::runtime_array_index_local_name()
        }
        _ => false,
    }
}

fn lower_core_expr_unlocated(
    expr: CoreExpr,
    imported_values: &BTreeMap<String, String>,
    imported_types: &TypeScriptTypeContext,
) -> Lowered<TypeScriptExpr> {
    // Keep the large structural/callable handlers out of recursive arithmetic
    // frames even when the compiler is built without optimization.
    match expr {
        expr @ CoreExpr::Variable { .. } => lower_variable(expr, imported_values, imported_types),
        expr @ CoreExpr::Call { .. } => lower_call(expr, imported_values, imported_types),
        CoreExpr::Binary {
            operator,
            left,
            right,
            evidence,
            type_ref,
            ..
        } => lower_binary(
            operator,
            *left,
            *right,
            evidence,
            type_ref,
            imported_values,
            imported_types,
        ),
        expr => lower_structural_expr(expr, imported_values, imported_types),
    }
}

fn lower_structural_expr(
    expr: CoreExpr,
    imported_values: &BTreeMap<String, String>,
    imported_types: &TypeScriptTypeContext,
) -> Lowered<TypeScriptExpr> {
    Ok(match expr {
        CoreExpr::Variable { .. } | CoreExpr::Call { .. } | CoreExpr::Binary { .. } => {
            return Err(unexpected_shape(
                "variables, calls and binary expressions are dispatched separately",
            ));
        }
        CoreExpr::Unit { .. } => TypeScriptExpr::Undefined,
        CoreExpr::Integer { value, .. } => TypeScriptExpr::Number { value },
        CoreExpr::Float64 { value, .. } => TypeScriptExpr::Number { value },
        CoreExpr::String { value, .. } | CoreExpr::Char { value, .. } => {
            TypeScriptExpr::String { value }
        }
        CoreExpr::Template { parts, .. } => lower_template(parts, imported_values, imported_types)?,
        CoreExpr::Boolean { value, .. } => TypeScriptExpr::Boolean { value },
        CoreExpr::Lambda {
            parameter, body, ..
        } => {
            let parameter = lower_core_parameter_to_typescript(parameter, imported_types, &[])?;
            TypeScriptExpr::Lambda {
                parameter: format!("{}: {}", parameter.name, parameter.type_name),
                body: Box::new(lower_core_expr_to_typescript(
                    *body,
                    imported_values,
                    imported_types,
                )?),
            }
        }
        CoreExpr::Tuple { elements, .. } => TypeScriptExpr::Tuple {
            elements: lower_core_expressions(elements, imported_values, imported_types)?,
        },
        CoreExpr::FieldAccess {
            receiver,
            field,
            type_ref,
            ..
        } => {
            let public_type = type_ref_from_core_expr(&receiver, imported_types)?;
            let private_type =
                type_ref_from_core_expr(&receiver, &imported_types.with_private_representation())?;
            let receiver =
                lower_core_expr_to_typescript(*receiver, imported_values, imported_types)?;
            if private_type != public_type {
                TypeScriptExpr::CheckedResult {
                    value: Box::new(TypeScriptExpr::FieldAccess {
                        receiver: Box::new(super::types::assert_private_representation(
                            receiver,
                            private_type,
                        )),
                        field,
                    }),
                    type_ref: type_ref_from_core_type(&type_ref, imported_types)?,
                }
            } else {
                TypeScriptExpr::FieldAccess {
                    receiver: Box::new(receiver),
                    field,
                }
            }
        }
        CoreExpr::OptionalFieldAccess {
            receiver,
            field,
            type_ref,
            ..
        } => TypeScriptExpr::OptionalFieldAccess {
            receiver: Box::new(lower_core_expr_to_typescript(
                *receiver,
                imported_values,
                imported_types,
            )?),
            field,
            value_type: match type_ref_from_core_type(&type_ref, imported_types)? {
                super::TypeScriptType::Maybe { element } => *element,
                _ => return Err(unexpected_shape("optional field access must return Maybe")),
            },
            just_constructor: runtime_sum_constructor("std/prelude::Just")
                .ok_or_else(|| missing_runtime("standard Just constructor must exist"))?
                .local_name
                .to_owned(),
            nothing_constructor: runtime_sum_constructor("std/prelude::Nothing")
                .ok_or_else(|| missing_runtime("standard Nothing constructor must exist"))?
                .local_name
                .to_owned(),
        },
        CoreExpr::Record {
            items, type_ref, ..
        } => TypeScriptExpr::Record {
            items: items
                .into_iter()
                .map(|item| {
                    Ok(match item {
                        CoreRecordValueItem::Field { name, value, .. } => {
                            TypeScriptRecordValueItem::Field {
                                name,
                                value: lower_core_expr_to_typescript(
                                    value,
                                    imported_values,
                                    imported_types,
                                )?,
                            }
                        }
                        CoreRecordValueItem::Spread { value, visible, .. } => {
                            TypeScriptRecordValueItem::Spread {
                                visible: visible
                                    .map(|visible| {
                                        super::types::type_ref_from_core_type(
                                            &visible,
                                            &imported_types.erasing_unbound_names(),
                                        )
                                    })
                                    .transpose()?,
                                value: lower_core_expr_to_typescript(
                                    value,
                                    imported_values,
                                    imported_types,
                                )?,
                            }
                        }
                    })
                })
                .collect::<Lowered<_>>()?,
            // A struct built with an unfixed type argument (`Cell { v:
            // Nothing, n: 1 }`) keeps the declared parameter name in its
            // checked type. Outside a function that declares it, the name
            // means nothing, so the assertion writes `unknown` like a `let`
            // annotation does.
            asserted_type: (!matches!(type_ref, crate::CoreType::Record { .. }))
                .then(|| {
                    super::types::type_ref_from_core_type(
                        &type_ref,
                        &imported_types.erasing_unbound_names(),
                    )
                })
                .transpose()?,
        },
        CoreExpr::Array {
            elements, type_ref, ..
        } => TypeScriptExpr::Array {
            elements: lower_core_expressions(elements, imported_values, imported_types)?,
            element_type: match type_ref_from_core_type(&type_ref, imported_types)? {
                super::TypeScriptType::Array { element } => *element,
                _ => super::TypeScriptType::Unknown,
            },
        },
        CoreExpr::List {
            elements, type_ref, ..
        } => {
            let element_type = match &type_ref {
                CoreType::Named { name, arguments } if name == "List" && arguments.len() == 1 => {
                    type_ref_from_core_type(&arguments[0], imported_types)?
                }
                _ => super::TypeScriptType::Unknown,
            };
            let operation = runtime_list_literal_operation();
            TypeScriptExpr::RuntimeCall {
                callee: operation.local_name.to_owned(),
                arguments: vec![TypeScriptExpr::Array {
                    elements: lower_core_expressions(elements, imported_values, imported_types)?,
                    element_type,
                }],
            }
        }
        CoreExpr::ArrayComprehension {
            element, clauses, ..
        } => lower_array_comprehension(*element, clauses, imported_values, imported_types, 0)?,
        CoreExpr::ListComprehension {
            element, clauses, ..
        } => {
            let operation = runtime_list_literal_operation();
            TypeScriptExpr::RuntimeCall {
                callee: operation.local_name.to_owned(),
                arguments: vec![lower_array_comprehension(
                    *element,
                    clauses,
                    imported_values,
                    imported_types,
                    0,
                )?],
            }
        }
        CoreExpr::Unary {
            operator,
            operand,
            type_ref,
            ..
        } => {
            let operand = lower_core_expr_to_typescript(*operand, imported_values, imported_types)?;
            if operator == "-" && is_int_type(&type_ref) {
                let operation = runtime_int_operation("-")
                    .ok_or_else(|| missing_runtime("Int subtraction runtime is registered"))?;
                TypeScriptExpr::RuntimeCall {
                    callee: operation.local_name.to_owned(),
                    arguments: vec![
                        TypeScriptExpr::Number {
                            value: "0".to_owned(),
                        },
                        operand,
                    ],
                }
            } else {
                TypeScriptExpr::Unary {
                    operator,
                    operand: Box::new(operand),
                }
            }
        }
        CoreExpr::If {
            condition,
            then_branch,
            else_branch,
            ..
        } => TypeScriptExpr::Conditional {
            condition: Box::new(lower_core_expr_to_typescript(
                *condition,
                imported_values,
                imported_types,
            )?),
            then_branch: Box::new(lower_core_expr_to_typescript(
                *then_branch,
                imported_values,
                imported_types,
            )?),
            else_branch: Box::new(lower_core_expr_to_typescript(
                *else_branch,
                imported_values,
                imported_types,
            )?),
        },
        CoreExpr::Decision {
            scrutinee,
            scrutinee_type,
            branches,
            type_ref,
            ..
        } => lower_core_decision(
            *scrutinee,
            scrutinee_type,
            branches,
            type_ref,
            imported_values,
            imported_types,
        )?,
        CoreExpr::EffectOperation {
            operation,
            arguments,
            ..
        } => lower_effect_operation(operation, arguments, imported_values, imported_types)?,
        CoreExpr::EffectInvoke {
            callee,
            callee_signature,
            arguments,
            evidence,
            origin,
            success,
            ..
        } => {
            let mut arguments = lower_widened_arguments(
                &callee,
                callee_signature.as_ref(),
                false,
                arguments,
                imported_values,
                imported_types,
            )?;
            arguments.extend(effect_call_dictionaries(
                &callee,
                &evidence,
                imported_values,
                imported_types,
            )?);
            if let Some(operation) = runtime_effect_operation(&callee) {
                if matches!(
                    callee.as_str(),
                    "std/queue::bounded" | "std/queue::unbounded"
                ) {
                    let type_arguments =
                        ordinary_call_type_arguments(callee_signature.as_ref(), imported_types)?;
                    if !type_arguments.is_empty() {
                        return Ok(TypeScriptExpr::TypeApplicationCall {
                            callee: operation.local_name.to_owned(),
                            type_arguments,
                            arguments,
                        });
                    }
                }
                if callee == "std/deferred::make" {
                    let payloads = match &success {
                        CoreType::ExternalNamed {
                            canonical,
                            arguments,
                            ..
                        } if canonical == "std/deferred::Deferred" && arguments.len() == 2 => {
                            Some(arguments)
                        }
                        CoreType::Named { name, arguments }
                            if name == "std/deferred::Deferred" && arguments.len() == 2 =>
                        {
                            Some(arguments)
                        }
                        _ => None,
                    };
                    if let Some(payloads) = payloads {
                        return Ok(TypeScriptExpr::TypeApplicationCall {
                            callee: operation.local_name.to_owned(),
                            type_arguments: payloads
                                .iter()
                                .map(|ty| type_ref_from_core_type(ty, imported_types))
                                .collect::<Lowered<Vec<_>>>()?,
                            arguments,
                        });
                    }
                }
                TypeScriptExpr::RuntimeCall {
                    callee: operation.local_name.to_owned(),
                    arguments,
                }
            } else if let Some(operation) = runtime_stream_operation(&callee) {
                TypeScriptExpr::RuntimeCall {
                    callee: operation.local_name.to_owned(),
                    arguments,
                }
            } else if let Some(operation) = runtime_provider_service_operation(&callee) {
                TypeScriptExpr::RuntimeCall {
                    callee: operation.local_name.to_owned(),
                    arguments,
                }
            } else {
                let callee_name = imported_values
                    .get(&callee)
                    .cloned()
                    .unwrap_or_else(|| local_name(&callee));
                if imported_values.contains_key(&format!("__ssrg$foreign$task:{callee_name}")) {
                    TypeScriptExpr::ForeignTaskCall {
                        callee: callee_name,
                        arguments,
                        function: imported_types.function(),
                        module: imported_values
                            .get("__ssrg$foreign$module")
                            .cloned()
                            .unwrap_or_else(|| origin.source.clone()),
                        origin,
                    }
                } else {
                    TypeScriptExpr::Call {
                        callee: callee_name,
                        arguments,
                        type_arguments: ordinary_call_type_arguments(
                            callee_signature.as_ref(),
                            imported_types,
                        )?,
                        checked_callee_type: None,
                    }
                }
            }
        }
        CoreExpr::Sequence {
            statements, result, ..
        } => {
            let mut scoped = imported_types.clone();
            let mut lowered = Vec::with_capacity(statements.len());
            for statement in statements {
                let generic = match &statement {
                    CoreStatement::PureLet {
                        type_parameters,
                        name,
                        ..
                    } if !type_parameters.is_empty() => Some(name.clone()),
                    _ => None,
                };
                lowered.push(lower_core_statement_to_typescript(
                    statement,
                    imported_values,
                    &scoped,
                )?);
                if let Some(name) = generic {
                    scoped = scoped.with_polymorphic_bindings([local_name(&name), name]);
                }
            }
            TypeScriptExpr::Sequence {
                statements: lowered,
                result: Box::new(lower_core_expr_to_typescript(
                    *result,
                    imported_values,
                    &scoped,
                )?),
            }
        }
        CoreExpr::MonadDo {
            statements,
            result,
            evidence,
            type_ref,
            ..
        } => {
            // TypeScript infers a bind from its first curried argument alone,
            // so the payload of `do { x <- Just 1; Nothing }` becomes
            // `unknown`. The source checker has already proved this result.
            let checked_result = statements
                .iter()
                .any(|statement| !matches!(statement, CoreMonadDoStatement::PureLet { .. }))
                .then(|| {
                    type_ref_from_core_type(&type_ref, &imported_types.erasing_unbound_names())
                })
                .transpose()?;
            let dictionary = Box::new(
                selected_dictionary_expression(&evidence, imported_values, imported_types)?
                    .ok_or_else(|| {
                        missing_evidence("monad do requires materialized Monad evidence")
                    })?,
            );
            let mut scoped = imported_types.clone();
            let mut lowered = Vec::with_capacity(statements.len());
            // The name of the latest bind whose payload nothing fixes.
            let mut unfixed_value: Option<String> = None;
            for statement in statements {
                // A pattern such as `(a, b) <- Nothing` binds a temporary and
                // then takes each name from it. Nothing after that bind runs,
                // so each name with no type of its own is the temporary read
                // as `never`, as the temporary itself is below.
                if let (
                    Some(value),
                    CoreMonadDoStatement::PureLet {
                        type_parameters,
                        name,
                        type_ref: CoreType::Hole,
                        origin,
                        ..
                    },
                ) = (&unfixed_value, &statement)
                {
                    if type_parameters.is_empty() {
                        lowered.push(TypeScriptStatement::PureLet {
                            type_parameters: Vec::new(),
                            name: safe_identifier(name),
                            type_ref: TypeScriptType::Never,
                            initializer: TypeScriptExpr::CheckedResult {
                                value: Box::new(TypeScriptExpr::Identifier {
                                    name: value.clone(),
                                }),
                                type_ref: TypeScriptType::Never,
                            },
                            initializer_in_outer_scope: false,
                            origin: origin.clone(),
                        });
                        continue;
                    }
                }
                let generic = match &statement {
                    CoreMonadDoStatement::PureLet {
                        type_parameters,
                        constraints,
                        name,
                        ..
                    } if !type_parameters.is_empty() && constraints.is_empty() => {
                        Some(name.clone())
                    }
                    _ => None,
                };
                let unfixed = match &statement {
                    CoreMonadDoStatement::Bind {
                        name,
                        type_ref: CoreType::Hole,
                        origin,
                        ..
                    } => Some((safe_identifier(name), origin.clone())),
                    _ => None,
                };
                lowered.push(lower_monad_do_statement(
                    statement,
                    imported_values,
                    &scoped,
                )?);
                // A payload that nothing fixes, as in `n <- Nothing`, has no
                // value, so the statements after it never run. The bound
                // value keeps its `unknown` payload, and the name is read
                // again as `never` so that later statements may use it at
                // any type.
                if let Some((name, origin)) = unfixed {
                    unfixed_value = Some(name.clone());
                    lowered.push(TypeScriptStatement::PureLet {
                        type_parameters: Vec::new(),
                        name: name.clone(),
                        type_ref: TypeScriptType::Never,
                        initializer: TypeScriptExpr::CheckedResult {
                            value: Box::new(TypeScriptExpr::Identifier { name }),
                            type_ref: TypeScriptType::Never,
                        },
                        initializer_in_outer_scope: true,
                        origin,
                    });
                }
                if let Some(name) = generic {
                    scoped = scoped.with_polymorphic_bindings([local_name(&name), name]);
                }
            }
            let sequence = TypeScriptExpr::MonadDo {
                dictionary,
                statements: lowered,
                result: Box::new(lower_core_expr_to_typescript(
                    *result,
                    imported_values,
                    &scoped,
                )?),
            };
            match checked_result {
                Some(type_ref) => TypeScriptExpr::CheckedResult {
                    value: Box::new(sequence),
                    type_ref,
                },
                None => sequence,
            }
        }
    })
}

fn lower_variable(
    expr: CoreExpr,
    imported_values: &BTreeMap<String, String>,
    imported_types: &TypeScriptTypeContext,
) -> Lowered<TypeScriptExpr> {
    let CoreExpr::Variable {
        name,
        callable_signature,
        evidence,
        type_ref,
        origin,
    } = expr
    else {
        return Err(unexpected_shape(
            "variable lowering requires a variable expression",
        ));
    };
    if matches!(type_ref, CoreType::Function { .. }) {
        if runtime_prelude_collection_operation(&name, &evidence).is_some()
            || runtime_standard_operation(&name).is_some()
            || runtime_iterator_operation(&name).is_some()
            || matches!(
                name.as_str(),
                "std/test::equal"
                    | "std/test::notEqual"
                    | "std/test::expectFailure"
                    | "std/test::property"
            )
            || name == PRINT_VALUE
            || runtime_provider_service_operation(&name)
                .is_some_and(|operation| operation.source_arity.is_some_and(|arity| arity > 1))
            || runtime_stream_operation(&name).is_some()
        {
            // A bare function reference is a partial application with
            // no source arguments. Keep evidence and currying identical
            // to ordinary calls instead of emitting an unbound name.
            return Ok(lower_core_expr_to_typescript(
                CoreExpr::Call {
                    callee_signature: callable_signature,
                    callee: name,
                    arguments: Vec::new(),
                    evidence,
                    deferred_evidence_parameters: Vec::new(),
                    deferred_evidence_type_constructor_parameters: Vec::new(),
                    evidence_argument_index: None,
                    trait_dispatch: None,
                    type_ref,
                    origin,
                },
                imported_values,
                imported_types,
            )?);
        }
        if let Some(operation) = runtime_signal_distinct_operation(&name, &evidence) {
            let source = "_source".to_owned();
            let equals =
                equality_reference_from_evidence(&evidence, imported_values, imported_types)?
                    .ok_or_else(|| {
                        missing_evidence("Signal.distinct requires materialized Eq evidence")
                    })?;
            return Ok(TypeScriptExpr::Lambda {
                parameter: source.clone(),
                body: Box::new(TypeScriptExpr::RuntimeCall {
                    callee: operation.local_name.to_owned(),
                    arguments: vec![equals, TypeScriptExpr::Identifier { name: source }],
                }),
            });
        }
        if let Some(operation) = runtime_int_operation_with_evidence(&name, &evidence) {
            return Ok(checked_operator_reference(
                TypeScriptExpr::CurriedRuntimeReference {
                    name: operation.local_name.to_owned(),
                    arity: 2,
                },
                &type_ref,
                imported_types,
            )?);
        }
        if let Some(method) = operator_trait_method(&name) {
            if let Some(dictionary) = evidence
                .first()
                .map(|selected| {
                    selected_dictionary_expression(&selected, imported_values, imported_types)
                })
                .transpose()?
                .flatten()
            {
                return Ok(checked_operator_reference(
                    curried_dictionary_method_reference(dictionary, method),
                    &type_ref,
                    imported_types,
                )?);
            }
            if name == "+"
                && matches!(
                    evidence.first().map(|selected| &selected.evidence),
                    Some(crate::CoreInstanceEvidence::Standard { identity, .. })
                        if identity == "std/string::Add"
                )
            {
                return Ok(checked_operator_reference(
                    curried_binary_reference("+"),
                    &type_ref,
                    imported_types,
                )?);
            }
        }
        if standard_operator(&name)
            .is_some_and(|operator| operator.kind == StandardOperatorKind::Comparison)
        {
            let dictionary = evidence
                .first()
                .map(|selected| {
                    selected_dictionary_expression(&selected, imported_values, imported_types)
                })
                .transpose()?
                .flatten()
                .ok_or_else(|| {
                    missing_evidence("comparison reference requires materialized Ord evidence")
                })?;
            return Ok(lower_comparison_call(
                &name,
                dictionary,
                vec![],
                &type_ref,
                imported_types,
                origin,
            )?);
        }
        if matches!(
            standard_operator(&name).map(|operator| operator.kind),
            Some(StandardOperatorKind::Equality)
        ) {
            if let Some(dictionary) = evidence
                .first()
                .map(|selected| {
                    selected_dictionary_expression(&selected, imported_values, imported_types)
                })
                .transpose()?
                .flatten()
            {
                return Ok(checked_operator_reference(
                    if name == "!=" {
                        negated_equality_reference(dictionary, &type_ref, imported_types, origin)?
                    } else {
                        curried_dictionary_method_reference(dictionary, "eq")
                    },
                    &type_ref,
                    imported_types,
                )?);
            }
            if let Some(operator) = strict_equality_operator_with_evidence(&name, &evidence) {
                return Ok(checked_operator_reference(
                    curried_binary_reference(operator),
                    &type_ref,
                    imported_types,
                )?);
            }
        }
    }
    let value = runtime_signal_operation(&name)
        .map(|operation| TypeScriptExpr::RuntimeReference {
            name: operation.local_name.to_owned(),
        })
        .or_else(|| {
            runtime_provider_service_value_operation(&name, &type_ref).map(|operation| {
                TypeScriptExpr::RuntimeReference {
                    name: operation.local_name.to_owned(),
                }
            })
        })
        .or_else(|| {
            runtime_effect_operation(&name).map(|operation| {
                let arity = core_function_arity(&type_ref);
                if arity > 1 {
                    TypeScriptExpr::CurriedRuntimeReference {
                        name: operation.local_name.to_owned(),
                        arity,
                    }
                } else {
                    TypeScriptExpr::RuntimeReference {
                        name: operation.local_name.to_owned(),
                    }
                }
            })
        })
        .or_else(|| {
            runtime_stream_operation(&name).map(|operation| {
                let reference = TypeScriptExpr::RuntimeReference {
                    name: operation.local_name.to_owned(),
                };
                // `empty` is a `Stream<unknown, never, never>` value; give it
                // the checked Stream type, as calls do.
                match type_ref_from_core_type(&type_ref, imported_types) {
                    Ok(checked) if !matches!(type_ref, CoreType::Function { .. }) => {
                        TypeScriptExpr::CheckedResult {
                            value: Box::new(reference),
                            type_ref: checked,
                        }
                    }
                    _ => reference,
                }
            })
        })
        .or_else(|| {
            runtime_bytes_operation(&name)
                .or_else(|| runtime_text_operation(&name))
                .or_else(|| runtime_regex_operation(&name))
                .map(|operation| {
                    let arity = core_function_arity(&type_ref);
                    if arity > 1 {
                        TypeScriptExpr::CurriedRuntimeReference {
                            name: operation.local_name.to_owned(),
                            arity,
                        }
                    } else {
                        TypeScriptExpr::RuntimeReference {
                            name: operation.local_name.to_owned(),
                        }
                    }
                })
        })
        .or_else(|| {
            runtime_json_operation(&name).map(|operation| {
                let arity = json_decoder_factory_arity(&name)
                    .unwrap_or_else(|| core_function_arity(&type_ref));
                if arity > 1 {
                    TypeScriptExpr::CurriedRuntimeReference {
                        name: operation.local_name.to_owned(),
                        arity,
                    }
                } else {
                    TypeScriptExpr::RuntimeReference {
                        name: operation.local_name.to_owned(),
                    }
                }
            })
        })
        .or_else(|| {
            runtime_numeric_operation(&name).map(|operation| {
                let arity = core_function_arity(&type_ref);
                if arity > 1 {
                    TypeScriptExpr::CurriedRuntimeReference {
                        name: operation.local_name.to_owned(),
                        arity,
                    }
                } else {
                    TypeScriptExpr::RuntimeReference {
                        name: operation.local_name.to_owned(),
                    }
                }
            })
        })
        .or_else(|| {
            runtime_web_html_operation(&name).map(|operation| {
                // No HTML or DOM export returns a function, so every stage of
                // the checked type is a parameter of the uncurried export.
                let arity = core_function_arity(&type_ref);
                if arity > 1 {
                    TypeScriptExpr::CurriedRuntimeReference {
                        name: operation.local_name.to_owned(),
                        arity,
                    }
                } else {
                    TypeScriptExpr::RuntimeReference {
                        name: operation.local_name.to_owned(),
                    }
                }
            })
        })
        .or_else(|| {
            runtime_sum_constructor(&name).map(|constructor| TypeScriptExpr::RuntimeReference {
                name: constructor.local_name.to_owned(),
            })
        })
        .unwrap_or_else(|| TypeScriptExpr::Identifier {
            name: imported_values
                .get(&name)
                .cloned()
                .unwrap_or_else(|| local_name(&name)),
        });
    if imported_types.is_polymorphic_binding(&name)
        && !matches!(type_ref, CoreType::Function { .. })
    {
        // The initializer is checked under its quantifiers and stored
        // once. Restore this use's checked monotype after TS erasure. A
        // part of the value this use does not fix, such as `second` of
        // `row` in `orZero row.first` after
        // `let row = { first: Nothing, second: Nothing }`, keeps a
        // quantifier's name that means nothing here; it reads as unknown.
        return Ok(TypeScriptExpr::CheckedResult {
            value: Box::new(TypeScriptExpr::CheckedResult {
                value: Box::new(value),
                type_ref: super::TypeScriptType::Unknown,
            }),
            type_ref: type_ref_from_core_type(&type_ref, &imported_types.erasing_unbound_names())?,
        });
    }
    if matches!(value, TypeScriptExpr::CurriedRuntimeReference { .. }) {
        // A returned runtime function may have no surrounding TS
        // annotation. Its checked source type also types the generated
        // curried parameters without changing their runtime stages.
        return Ok(checked_operator_reference(
            value,
            &type_ref,
            imported_types,
        )?);
    }
    if let Some(signature) = callable_signature {
        let checked = type_ref_from_core_type(&type_ref, imported_types)?;
        if super::types::instantiated_hkt_callee(&signature, &[], &checked).is_some() {
            return Ok(TypeScriptExpr::CheckedResult {
                value: Box::new(value),
                type_ref: checked,
            });
        }
    }
    Ok(value)
}

fn lower_call(
    expr: CoreExpr,
    imported_values: &BTreeMap<String, String>,
    imported_types: &TypeScriptTypeContext,
) -> Lowered<TypeScriptExpr> {
    let CoreExpr::Call {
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
        return Err(unexpected_shape("call lowering requires a call expression"));
    };
    // A trait method leaves names unfixed the same way: the failure of
    // `Either` in `map f (Right 1)` keeps the name of its declaration.
    let generic = callee_signature
        .as_ref()
        .is_some_and(|signature| !signature.type_parameters.is_empty())
        || trait_dispatch.is_some()
        || !evidence.is_empty();
    let call_types;
    let imported_types = if generic {
        call_types = imported_types.erasing_unbound_names();
        &call_types
    } else {
        imported_types
    };
    // A zero-argument partial retains the unary runtime function.
    if arguments.is_empty() && evidence.is_empty() && core_function_arity(&type_ref) == 1 {
        if let Some(name) = runtime_effect_operation(&callee)
            .map(|operation| operation.local_name)
            .or_else(|| {
                runtime_provider_service_operation(&callee).map(|operation| operation.local_name)
            })
        {
            return Ok(TypeScriptExpr::RuntimeReference {
                name: name.to_owned(),
            });
        }
    }
    if imported_types.is_erased_newtype(&callee) && arguments.len() == 1 {
        let [payload]: [CoreExpr; 1] = arguments
            .try_into()
            .map_err(|_| unexpected_shape("erased newtype constructor requires one payload"))?;
        return Ok(super::types::assert_private_representation(
            lower_core_expr_to_typescript(payload, imported_values, imported_types)?,
            type_ref_from_core_type(&type_ref, imported_types)?,
        ));
    }
    let signal_operation = runtime_signal_operation(&callee);
    let checked_argument_types = arguments
        .iter()
        .map(|argument| type_ref_from_core_expr(argument, imported_types))
        .collect::<Lowered<Vec<_>>>()?;
    let signal_type_arguments = signal_operation
        .iter()
        .flat_map(|operation| operation.type_argument_sources)
        .map(|index| {
            let source = arguments.get(*index).ok_or_else(|| {
                unexpected_shape("runtime Signal type argument source must exist")
            })?;
            Ok(type_ref_from_core_expr(source, imported_types)?)
        })
        .collect::<Lowered<Vec<_>>>()?;
    let mut arguments = lower_widened_arguments(
        &callee,
        callee_signature.as_ref(),
        trait_dispatch.is_some(),
        arguments,
        imported_values,
        imported_types,
    )?;
    Ok(
        if standard_operator(&callee)
            .is_some_and(|operator| operator.kind == StandardOperatorKind::Comparison)
        {
            let dictionary = evidence
                .first()
                .map(|selected| {
                    selected_dictionary_expression(&selected, imported_values, imported_types)
                })
                .transpose()?
                .flatten()
                .ok_or_else(|| {
                    missing_evidence("comparison application requires materialized Ord evidence")
                })?;
            lower_comparison_call(
                &callee,
                dictionary,
                arguments,
                &type_ref,
                imported_types,
                origin,
            )?
        } else if let Some(operator) = standard_trait_operator(&callee) {
            let dispatch = trait_dispatch.as_ref().ok_or_else(|| {
                missing_evidence("standard trait operator requires typed trait dispatch")
            })?;
            if dispatch.method != operator.method_name {
                return Err(missing_evidence(
                    "standard trait operator dispatch must select its operator method",
                ));
            }
            let (selected, method_evidence) = evidence.split_first().ok_or_else(|| {
                missing_evidence("trait operator requires primary instance evidence")
            })?;
            let selected =
                selected_dictionary_expression(&selected, imported_values, imported_types)?
                    .ok_or_else(|| {
                        missing_evidence("trait operator requires materialized primary evidence")
                    })?;
            let method_evidence = method_evidence
                .iter()
                .map(|selected| {
                    selected_dictionary_expression(&selected, imported_values, imported_types)?
                        .ok_or_else(|| {
                            missing_evidence(
                                "trait operator method constraint requires materialized evidence",
                            )
                        })
                })
                .collect::<Lowered<Vec<_>>>()?;
            lower_trait_operator_call(selected, operator, arguments, method_evidence)?
        } else if let Some(dispatch) = trait_dispatch {
            if let Some(lowered) = lower_abi_trait_method_call(
                &dispatch.method,
                &evidence,
                arguments.clone(),
                &checked_argument_types,
                &type_ref,
                imported_types,
                &origin,
            )? {
                return Ok(lowered);
            }
            let (selected, method_evidence) = evidence.split_first().ok_or_else(|| {
                missing_evidence("trait dispatch requires primary instance evidence")
            })?;
            let selected =
                selected_dictionary_expression(&selected, imported_values, imported_types)?
                    .ok_or_else(|| {
                        missing_evidence(
                            "local trait dispatch requires materialized primary evidence",
                        )
                    })?;
            let method_evidence = method_evidence
                .iter()
                .map(|selected| {
                    selected_dictionary_expression(&selected, imported_values, imported_types)?
                        .ok_or_else(|| {
                            missing_evidence(
                                "trait method constraint requires materialized evidence",
                            )
                        })
                })
                .collect::<Lowered<Vec<_>>>()?;
            let mut deferred = Vec::new();
            let mut result_type = type_ref.clone();
            if arguments.is_empty()
                && dispatch
                    .method_contract
                    .as_ref()
                    .is_some_and(|contract| !contract.parameters.is_empty())
            {
                return Ok(TypeScriptExpr::CheckedResult {
                    value: Box::new(TypeScriptExpr::DictionaryCall {
                        dictionary: Box::new(selected),
                        method: crate::method_value_factory_name(&dispatch.method),
                        arguments: method_evidence,
                    }),
                    type_ref: type_ref_from_core_type(&type_ref, imported_types)?,
                });
            }
            let supplied = arguments.len();
            let index = if let Some(contract) = &dispatch.method_contract {
                for (index, parameter) in
                    contract.parameters.iter().enumerate().skip(arguments.len())
                {
                    let name = format!("__ssrg$method$partial${index}");
                    let parameter_type = type_ref_from_core_type(parameter, imported_types)?;
                    deferred.push((name, parameter_type));
                    let CoreType::Function { result, .. } = result_type else {
                        return Err(unexpected_shape(
                            "checked method partial has a function result",
                        ));
                    };
                    result_type = *result;
                }
                contract.parameters.len()
            } else {
                arguments.len()
            };
            // A type parameter the call leaves unfixed, as `A` in
            // `two 0 Nothing Nothing`, keeps its declared name in the checked
            // types. It names nothing at the call, so it is read as `unknown`.
            let cast_types = imported_types.erasing_unbound_names();
            let checked_parameters = dispatch
                .checked_parameters
                .iter()
                .map(|parameter| type_ref_from_core_type(parameter, &cast_types))
                .collect::<Lowered<Vec<_>>>()?;
            let evidence_count = method_evidence.len();
            if supplied < index {
                let stage_result = type_ref_from_core_type(&result_type, imported_types)?;
                let selected = if checked_parameters.is_empty() {
                    selected
                } else {
                    checked_method_dictionary(
                        selected,
                        &dispatch.method,
                        checked_parameters,
                        index,
                        evidence_count,
                        type_ref_from_core_type(&result_type, &cast_types)?,
                    )
                };
                let initializer = TypeScriptExpr::DictionaryCall {
                    dictionary: Box::new(selected),
                    method: dispatch.method,
                    arguments,
                };
                return Ok(stage_deferred_call(
                    initializer,
                    deferred,
                    method_evidence,
                    stage_result,
                    origin,
                ));
            }
            arguments.splice(index..index, method_evidence);
            let selected = if checked_parameters.is_empty() {
                selected
            } else {
                // Arguments past the declared parameters apply the method's
                // returned function; their checked types are their own.
                let declared = checked_parameters.len();
                let parameters = checked_parameters
                    .into_iter()
                    .take(supplied)
                    .chain(checked_argument_types.iter().skip(declared).cloned())
                    .collect();
                checked_method_dictionary(
                    selected,
                    &dispatch.method,
                    parameters,
                    index,
                    evidence_count,
                    type_ref_from_core_type(&result_type, &cast_types)?,
                )
            };
            // Dictionary methods can erase higher-kinded results. Restore
            // the instantiated result already proved by source evidence,
            // just as for ordinary constrained calls below.
            let value = TypeScriptExpr::CheckedResult {
                value: Box::new(TypeScriptExpr::DictionaryCall {
                    dictionary: Box::new(selected),
                    method: dispatch.method,
                    arguments,
                }),
                type_ref: type_ref_from_core_type(&result_type, imported_types)?,
            };
            deferred
                .into_iter()
                .rev()
                .fold(value, |body, (name, ty)| TypeScriptExpr::Lambda {
                    parameter: format!("{name}: {}", render_typescript_type(&ty)),
                    body: Box::new(body),
                })
        } else if let Some(operation) = runtime_prelude_collection_operation(&callee, &evidence)
            .or_else(|| runtime_standard_operation(&callee))
        {
            // Rank-polymorphic Iterable dictionaries do not let TypeScript
            // recover the element type from C. Preserve the types already
            // selected by Seseragi instead of accepting host `unknown`.
            let type_arguments = match (callee.as_str(), evidence.first()) {
                (name, _)
                    if name.starts_with("std/either::")
                        || name == "std/transformer/either::fromEither" =>
                {
                    checked_either_runtime_arguments(
                        name,
                        &checked_argument_types,
                        &type_ref,
                        imported_types,
                    )?
                }
                ("std/array::empty" | "std/array::append", _) => {
                    checked_array_result_element(&type_ref, imported_types)?
                        .into_iter()
                        .collect()
                }
                ("std/prelude:::", _) => {
                    vec![list_cons_element_type(&type_ref, imported_types)?]
                }
                ("std/map::fromEntries", Some(selected)) => {
                    let [collection, CoreType::Tuple { elements }] =
                        selected.constraint.arguments.as_slice()
                    else {
                        return Err(missing_evidence(
                            "Map constructor requires pair Iterable evidence",
                        ));
                    };
                    std::iter::once(collection)
                        .chain(elements.iter())
                        .map(|value| type_ref_from_core_type(value, imported_types))
                        .collect::<Lowered<Vec<_>>>()?
                }
                (
                    "std/set::fromIterable" | "std/array::fromIterable" | "std/list::fromIterable",
                    Some(selected),
                ) => selected
                    .constraint
                    .arguments
                    .iter()
                    .map(|value| type_ref_from_core_type(value, imported_types))
                    .collect::<Lowered<Vec<_>>>()?,
                _ => Vec::new(),
            };
            // Standard functions receive their canonical where
            // dictionaries before user arguments, in interface order.
            let dictionaries = if runtime_collection_operation(&callee, &evidence).is_some() {
                // Concrete reduce exports take only source arguments.
                Vec::new()
            } else {
                evidence
                    .iter()
                    .map(|selected| {
                        selected_dictionary_expression(selected, imported_values, imported_types)?
                            .ok_or_else(|| {
                                missing_evidence("collection call requires materialized evidence")
                            })
                    })
                    .collect::<Lowered<Vec<_>>>()?
            };
            let remaining_parameters = operation.source_arity.saturating_sub(arguments.len());
            let returned_arguments =
                arguments.split_off(arguments.len().min(operation.source_arity));
            let dictionary_count = dictionaries.len();
            arguments.splice(0..0, dictionaries);
            let result = lower_uncurried_runtime_call(
                operation.local_name.to_owned(),
                arguments,
                Vec::new(),
                &type_ref,
                imported_types,
                "collection",
                type_arguments,
                Some(remaining_parameters),
                checked_argument_types
                    .iter()
                    .take(operation.source_arity)
                    .cloned()
                    .enumerate()
                    .map(|(index, ty)| (index + dictionary_count, ty))
                    .collect(),
                origin.clone(),
            )?;
            let result = apply_returned_runtime_arguments(
                result,
                returned_arguments,
                &checked_argument_types[operation.source_arity.min(checked_argument_types.len())..],
                type_ref_from_core_type(&type_ref, imported_types)?,
                "collection",
                operation.result_erased,
                origin,
            );
            if operation.result_erased {
                TypeScriptExpr::CheckedResult {
                    value: Box::new(result),
                    type_ref: type_ref_from_core_type(&type_ref, imported_types)?,
                }
            } else {
                result
            }
        } else if let Some(operation) = runtime_stream_operation(&callee) {
            let dictionaries = if callee == "std/stream::fromIterable" {
                evidence
                    .iter()
                    .map(|selected| {
                        selected_dictionary_expression(&selected, imported_values, imported_types)?
                            .ok_or_else(|| {
                                missing_evidence(
                                    "Stream.fromIterable requires materialized Iterable evidence",
                                )
                            })
                    })
                    .collect::<Lowered<Vec<_>>>()?
            } else {
                Vec::new()
            };
            lower_uncurried_runtime_call(
                operation.local_name.to_owned(),
                arguments,
                dictionaries,
                &type_ref,
                imported_types,
                "stream",
                Vec::new(),
                None,
                checked_argument_types.iter().cloned().enumerate().collect(),
                origin,
            )?
        } else if callee == "std/prelude::reduce"
            && matches!(evidence.as_slice(), [selected] if selected.constraint.name == "Reducible")
        {
            let dictionary =
                selected_dictionary_expression(&evidence[0], imported_values, imported_types)?
                    .ok_or_else(|| {
                        missing_evidence(
                            "user Reducible call requires materialized dictionary evidence",
                        )
                    })?;
            TypeScriptExpr::DictionaryCall {
                dictionary: Box::new(dictionary),
                method: "reduce".to_owned(),
                arguments,
            }
        } else if let Some(operation) = runtime_iterator_operation(&callee) {
            let remaining = operation.source_arity.saturating_sub(arguments.len());
            lower_uncurried_runtime_call(
                operation.local_name.to_owned(),
                arguments,
                Vec::new(),
                &type_ref,
                imported_types,
                "iterator",
                Vec::new(),
                Some(remaining),
                checked_argument_types.iter().cloned().enumerate().collect(),
                origin,
            )?
        } else if let Some(operation) = runtime_bytes_operation(&callee)
            .or_else(|| runtime_text_operation(&callee))
            .or_else(|| runtime_regex_operation(&callee))
        {
            lower_uncurried_runtime_call(
                operation.local_name.to_owned(),
                arguments,
                Vec::new(),
                &type_ref,
                imported_types,
                "text_bytes",
                Vec::new(),
                None,
                checked_argument_types.iter().cloned().enumerate().collect(),
                origin,
            )?
        } else if let Some(operation) = runtime_json_operation(&callee) {
            let factory_arity = json_decoder_factory_arity(&callee);
            let supplied = arguments.len();
            let returned_arguments = factory_arity
                .filter(|arity| supplied > *arity)
                .map(|arity| arguments.split_off(arity))
                .unwrap_or_default();
            for selected in &evidence {
                arguments.push(
                    selected_dictionary_expression(selected, imported_values, imported_types)?
                        .ok_or_else(|| {
                            missing_evidence(
                                "JSON operation requires materializable codec evidence",
                            )
                        })?,
                );
            }
            if let Some(arity) = factory_arity {
                let call = lower_uncurried_runtime_call(
                    operation.local_name.to_owned(),
                    arguments,
                    Vec::new(),
                    &type_ref,
                    imported_types,
                    "json",
                    Vec::new(),
                    Some(arity.saturating_sub(supplied)),
                    checked_argument_types
                        .iter()
                        .take(supplied.min(arity))
                        .cloned()
                        .enumerate()
                        .collect(),
                    origin.clone(),
                )?;
                if returned_arguments.is_empty() {
                    call
                } else {
                    let name = "__ssrg$json$returned".to_owned();
                    let callable_type = checked_argument_types[arity..].iter().rev().fold(
                        type_ref_from_core_type(&type_ref, imported_types)?,
                        |result, parameter| super::TypeScriptType::Function {
                            parameter: Box::new(parameter.clone()),
                            result: Box::new(result),
                        },
                    );
                    TypeScriptExpr::Sequence {
                        statements: vec![TypeScriptStatement::PureLet {
                            type_parameters: Vec::new(),
                            name: name.clone(),
                            type_ref: callable_type,
                            initializer: call,
                            initializer_in_outer_scope: false,
                            origin,
                        }],
                        result: Box::new(TypeScriptExpr::Call {
                            callee: name,
                            arguments: returned_arguments,
                            type_arguments: Vec::new(),
                            checked_callee_type: None,
                        }),
                    }
                }
            } else {
                TypeScriptExpr::RuntimeCall {
                    callee: operation.local_name.to_owned(),
                    arguments,
                }
            }
        } else if let Some(operation) = runtime_numeric_operation(&callee) {
            lower_uncurried_runtime_call(
                operation.local_name.to_owned(),
                arguments,
                Vec::new(),
                &type_ref,
                imported_types,
                "numeric",
                Vec::new(),
                None,
                checked_argument_types.iter().cloned().enumerate().collect(),
                origin,
            )?
        } else if let Some(constructor) = runtime_sum_constructor(&callee) {
            let callee = constructor.local_name.to_owned();
            let type_arguments =
                sum_payload_type_arguments(callee_signature.as_ref(), &arguments, imported_types)?;
            if type_arguments.is_empty() {
                TypeScriptExpr::RuntimeCall { callee, arguments }
            } else {
                TypeScriptExpr::TypeApplicationCall {
                    callee,
                    type_arguments,
                    arguments,
                }
            }
        } else if let Some(operation) = runtime_web_html_operation(&callee) {
            if callee == "std/web/dom::DomFailure" {
                let type_arguments =
                    ordinary_call_type_arguments(callee_signature.as_ref(), imported_types)?;
                if !type_arguments.is_empty() {
                    return Ok(TypeScriptExpr::TypeApplicationCall {
                        callee: operation.local_name.to_owned(),
                        type_arguments,
                        arguments,
                    });
                }
            }
            // A runtime export takes every source parameter at once, and no
            // HTML or DOM export returns a function. A call whose checked
            // result is a function is a partial such as `html.custom tag`.
            if matches!(type_ref, CoreType::Function { .. }) {
                lower_uncurried_runtime_call(
                    operation.local_name.to_owned(),
                    arguments,
                    Vec::new(),
                    &type_ref,
                    imported_types,
                    "html",
                    Vec::new(),
                    None,
                    checked_argument_types.iter().cloned().enumerate().collect(),
                    origin,
                )?
            } else {
                TypeScriptExpr::RuntimeCall {
                    callee: operation.local_name.to_owned(),
                    arguments,
                }
            }
        } else if let Some(operation) = runtime_provider_service_operation(&callee) {
            if let Some(source_arity) = operation.source_arity {
                let dictionaries = if operation.canonical == PRINT_VALUE {
                    effect_call_dictionaries(&callee, &evidence, imported_values, imported_types)?
                } else {
                    Vec::new()
                };
                // The standard declaration fixes the source stages.
                // Apply extra arguments to the returned function only
                // after the runtime export has consumed its parameters.
                let remaining = source_arity.saturating_sub(arguments.len());
                let returned_arguments = arguments.split_off(arguments.len().min(source_arity));
                let result = lower_uncurried_runtime_call(
                    operation.local_name.to_owned(),
                    arguments,
                    dictionaries,
                    &type_ref,
                    imported_types,
                    "provider",
                    Vec::new(),
                    Some(remaining),
                    checked_argument_types
                        .iter()
                        .take(source_arity)
                        .cloned()
                        .enumerate()
                        .collect(),
                    origin.clone(),
                )?;
                apply_returned_runtime_arguments(
                    result,
                    returned_arguments,
                    &checked_argument_types[source_arity.min(checked_argument_types.len())..],
                    type_ref_from_core_type(&type_ref, imported_types)?,
                    "provider",
                    false,
                    origin,
                )
            } else if matches!(
                operation.canonical,
                "std/http/multipart::empty" | "std/http::emptyBody" | "std/http::bytesBody"
            ) && arguments.len() == 1
            {
                let (expected_name, expected_canonical) =
                    if operation.canonical == "std/http/multipart::empty" {
                        ("Multipart", "std/http/multipart::Multipart")
                    } else {
                        ("Body", "std/http::Body")
                    };
                let type_arguments = match &type_ref {
                    CoreType::Named {
                        name, arguments, ..
                    } if (name == expected_name || name == expected_canonical)
                        && arguments.len() == 2 =>
                    {
                        arguments.as_slice()
                    }
                    CoreType::ExternalNamed {
                        canonical,
                        arguments,
                        ..
                    } if canonical == expected_canonical && arguments.len() == 2 => {
                        arguments.as_slice()
                    }
                    _ => &[],
                };
                if type_arguments.is_empty() {
                    TypeScriptExpr::RuntimeCall {
                        callee: operation.local_name.to_owned(),
                        arguments,
                    }
                } else {
                    let context = imported_types.erasing_unbound_names();
                    TypeScriptExpr::TypeApplicationCall {
                        callee: operation.local_name.to_owned(),
                        type_arguments: type_arguments
                            .iter()
                            .map(|argument| type_ref_from_core_type(argument, &context))
                            .collect::<Lowered<Vec<_>>>()?,
                        arguments,
                    }
                }
            } else {
                TypeScriptExpr::RuntimeCall {
                    callee: operation.local_name.to_owned(),
                    arguments,
                }
            }
        } else if let Some(operation) = runtime_effect_operation(&callee) {
            let dictionary_arguments =
                effect_call_dictionaries(&callee, &evidence, imported_values, imported_types)?;
            let mut parameters = Vec::new();
            let mut remaining = &type_ref;
            while let CoreType::Function { parameter, result } = remaining {
                let name = format!("__ssrg$effect$partial${}", parameters.len());
                let type_name =
                    render_typescript_type(&type_ref_from_core_type(parameter, imported_types)?);
                arguments.push(TypeScriptExpr::Identifier { name: name.clone() });
                parameters.push((name, type_name));
                remaining = result;
            }
            arguments.extend(dictionary_arguments);
            parameters.into_iter().rev().fold(
                TypeScriptExpr::RuntimeCall {
                    callee: operation.local_name.to_owned(),
                    arguments,
                },
                |body, (name, type_name)| TypeScriptExpr::Lambda {
                    parameter: format!("{name}: {type_name}"),
                    body: Box::new(body),
                },
            )
        } else if let Some(operation) = runtime_signal_distinct_operation(&callee, &evidence) {
            let equals =
                equality_reference_from_evidence(&evidence, imported_values, imported_types)?
                    .ok_or_else(|| {
                        missing_evidence("Signal.distinct requires materialized Eq evidence")
                    })?;
            arguments.insert(0, equals);
            TypeScriptExpr::RuntimeCall {
                callee: operation.local_name.to_owned(),
                arguments,
            }
        } else if let Some(operation) = signal_operation {
            if signal_type_arguments.is_empty() {
                TypeScriptExpr::RuntimeCall {
                    callee: operation.local_name.to_owned(),
                    arguments,
                }
            } else {
                TypeScriptExpr::TypeApplicationCall {
                    callee: operation.local_name.to_owned(),
                    type_arguments: signal_type_arguments,
                    arguments,
                }
            }
        } else {
            let foreign_result = imported_types.foreign_scalar_result(
                &callee,
                arguments.len(),
                &type_ref,
                &evidence,
            );
            let evidence = evidence
                .iter()
                .map(|selected| {
                    selected_dictionary_expression(&selected, imported_values, imported_types)?
                        .ok_or_else(|| {
                            missing_evidence(
                                "constrained function call requires materializable evidence",
                            )
                        })
                })
                .collect::<Lowered<Vec<_>>>()?;
            let callee = imported_values
                .get(&callee)
                .cloned()
                .unwrap_or_else(|| local_name(&callee));
            if imported_values.contains_key(&format!("__ssrg$foreign$task:{callee}"))
                && evidence.is_empty()
                && deferred_evidence_parameters.is_empty()
                && deferred_evidence_type_constructor_parameters.is_empty()
            {
                TypeScriptExpr::ForeignTaskCall {
                    callee,
                    arguments,
                    function: imported_types.function(),
                    module: imported_values
                        .get("__ssrg$foreign$module")
                        .cloned()
                        .unwrap_or_else(|| origin.source.clone()),
                    origin,
                }
            } else {
                let has_evidence = !evidence.is_empty();
                let mut type_arguments =
                    ordinary_call_type_arguments(callee_signature.as_ref(), imported_types)?;
                if type_arguments.is_empty()
                    && !has_evidence
                    && imported_types.function().is_some_and(|current| {
                        super::names::source_name(&callee).as_deref() == Some(current.as_str())
                    })
                {
                    type_arguments = inferred_self_call_type_arguments(
                        callee_signature.as_ref(),
                        &type_ref,
                        imported_types,
                    )?;
                }
                let checked_result = type_ref_from_core_type_with_erasure(
                    foreign_result.as_ref().unwrap_or(&type_ref),
                    imported_types,
                    &deferred_evidence_type_constructor_parameters,
                )?;
                let check_curried_inference = has_evidence
                    && type_arguments.is_empty()
                    && deferred_evidence_parameters.is_empty()
                    && (needs_ordinary_call_annotation(callee_signature.as_ref())
                        || checked_argument_types.iter().skip(1).any(|argument| {
                            matches!(argument, super::TypeScriptType::Function { .. })
                        })
                        || checked_argument_types
                            .first()
                            .is_some_and(callback_returns_either));
                let hkt_callee = (!has_evidence)
                    .then(|| callee_signature.as_ref())
                    .flatten()
                    .filter(|signature| signature.argument_types.len() == arguments.len())
                    .map(|signature| {
                        let checked = signature
                            .argument_types
                            .iter()
                            .map(|ty| type_ref_from_core_type(ty, imported_types))
                            .collect::<Lowered<Vec<_>>>()?;
                        Ok(super::types::instantiated_hkt_callee(
                            signature,
                            &checked,
                            &checked_result,
                        ))
                    })
                    .transpose()?
                    .flatten();
                let evidence_count = evidence.len();
                let factory_callee = (has_evidence
                    && deferred_evidence_parameters.is_empty()
                    && evidence_argument_index == (!arguments.is_empty()).then_some(0))
                .then(|| callee_signature.as_ref())
                .flatten()
                .filter(|signature| {
                    signature.parameters.is_empty()
                        && signature.type_parameters.is_empty()
                        && signature.argument_types.len() == arguments.len()
                        && matches!(signature.result, CoreType::Function { .. })
                })
                .map(|signature| {
                    Ok((0..evidence_count).fold(
                        type_ref_from_core_type(&signature.result, imported_types)?,
                        |result, _| super::TypeScriptType::Function {
                            parameter: Box::new(super::TypeScriptType::Unknown),
                            result: Box::new(result),
                        },
                    ))
                })
                .transpose()?;
                // Typed HIR represents an imported effect reference as a
                // zero-argument partial Call. Preserve the callable value;
                // emitting f() would construct it before its argument exists.
                let mut call = if arguments.is_empty()
                    && evidence.is_empty()
                    && deferred_evidence_parameters.is_empty()
                    && matches!(type_ref, CoreType::Function { .. })
                {
                    TypeScriptExpr::Identifier { name: callee }
                } else {
                    lower_constrained_call(
                        callee,
                        arguments,
                        type_arguments,
                        evidence,
                        deferred_evidence_parameters,
                        deferred_evidence_type_constructor_parameters,
                        evidence_argument_index,
                        imported_types,
                        checked_result.clone(),
                        &checked_argument_types,
                        origin,
                    )?
                };
                if check_curried_inference {
                    // TypeScript fixes generic parameters at the first
                    // curried argument. The source checker used every
                    // argument and evidence; retain that instantiated
                    // callable type before applying dictionaries or callbacks. A
                    // returned source function follows the dictionaries;
                    // its arguments must not shift that checked boundary.
                    let mut parameters = checked_argument_types;
                    let index = evidence_argument_index.unwrap_or(parameters.len());
                    parameters.splice(
                        index..index,
                        std::iter::repeat_n(super::TypeScriptType::Unknown, evidence_count),
                    );
                    let instantiated = parameters.into_iter().rev().fold(
                        checked_result.clone(),
                        |result, parameter| super::TypeScriptType::Function {
                            parameter: Box::new(parameter),
                            result: Box::new(result),
                        },
                    );
                    if let TypeScriptExpr::Call {
                        checked_callee_type,
                        ..
                    } = &mut call
                    {
                        *checked_callee_type = Some(instantiated);
                    }
                }
                if let Some(instantiated) = factory_callee.or(hkt_callee) {
                    match &mut call {
                        TypeScriptExpr::Call {
                            checked_callee_type,
                            ..
                        } => *checked_callee_type = Some(instantiated),
                        TypeScriptExpr::Identifier { .. } => {
                            call = TypeScriptExpr::CheckedResult {
                                value: Box::new(call),
                                type_ref: checked_result.clone(),
                            };
                        }
                        _ => {}
                    }
                }
                if has_evidence {
                    // Host inference commits generics at the first curried
                    // argument, before erased dictionary parameters arrive.
                    // The source checker has already proved this result.
                    TypeScriptExpr::CheckedResult {
                        value: Box::new(call),
                        type_ref: checked_result,
                    }
                } else {
                    call
                }
            }
        },
    )
}

/// The dictionary of a trait method call whose method has type parameters of
/// its own, read as one whose method has the instantiation the source checker
/// proved. TypeScript would otherwise infer those parameters from the first
/// argument that mentions them, too narrowly for a later argument, as `Nothing`
/// is for `Just 3`. Dictionary arguments stay `unknown`, as they do for
/// ordinary constrained calls.
fn checked_method_dictionary(
    dictionary: TypeScriptExpr,
    method: &str,
    mut parameters: Vec<super::TypeScriptType>,
    evidence_index: usize,
    evidence_count: usize,
    result: super::TypeScriptType,
) -> TypeScriptExpr {
    let index = evidence_index.min(parameters.len());
    parameters.splice(
        index..index,
        std::iter::repeat_n(super::TypeScriptType::Unknown, evidence_count),
    );
    let method_type = parameters
        .into_iter()
        .rev()
        .fold(result, |result, parameter| {
            super::TypeScriptType::Function {
                parameter: Box::new(parameter),
                result: Box::new(result),
            }
        });
    TypeScriptExpr::CheckedResult {
        value: Box::new(TypeScriptExpr::CheckedResult {
            value: Box::new(dictionary),
            type_ref: super::TypeScriptType::Unknown,
        }),
        type_ref: super::TypeScriptType::Record {
            fields: vec![super::TypeScriptRecordTypeField {
                name: method.to_owned(),
                optional: false,
                type_ref: method_type,
            }],
        },
    }
}

fn lower_abi_trait_method_call(
    method: &str,
    evidence: &[crate::CoreCallEvidence],
    arguments: Vec<TypeScriptExpr>,
    argument_types: &[super::TypeScriptType],
    result_type: &CoreType,
    imported_types: &TypeScriptTypeContext,
    origin: &crate::SourceSpan,
) -> Lowered<Option<TypeScriptExpr>> {
    let Some(operation) = runtime_trait_method_call_operation(method, evidence, arguments.len())
    else {
        return Ok(None);
    };
    if let RuntimeTraitMethodOperation::Equality(dictionary) = operation {
        // The runtime method already has typed curried stages. Applying its
        // first operand now also preserves strict partial application.
        return Ok(Some(TypeScriptExpr::DictionaryCall {
            dictionary: Box::new(TypeScriptExpr::RuntimeReference {
                name: dictionary.local_name.to_owned(),
            }),
            method: method.to_owned(),
            arguments,
        }));
    }
    let binary = |left, right| match operation {
        RuntimeTraitMethodOperation::Int(operation) => TypeScriptExpr::RuntimeCall {
            callee: operation.local_name.to_owned(),
            arguments: vec![left, right],
        },
        RuntimeTraitMethodOperation::Native(operator) => TypeScriptExpr::Binary {
            operator: operator.to_owned(),
            left: Box::new(left),
            right: Box::new(right),
        },
        RuntimeTraitMethodOperation::Equality(_) => {
            // The equality variant returns its dictionary call before this closure.
            unreachable!("typed equality was lowered through its selected dictionary")
        }
    };
    Ok(match arguments.as_slice() {
        [left, right] => Some(binary(left.clone(), right.clone())),
        [left] => {
            let CoreType::Function { parameter, .. } = result_type else {
                return Err(unexpected_shape(
                    "checked operator partial has one remaining source stage",
                ));
            };
            let saved = "__ssrg$operator$saved0".to_owned();
            let right = "_argument1".to_owned();
            Some(TypeScriptExpr::Sequence {
                statements: vec![TypeScriptStatement::PureLet {
                    type_parameters: vec![],
                    name: saved.clone(),
                    type_ref: argument_types[0].clone(),
                    initializer: left.clone(),
                    initializer_in_outer_scope: false,
                    origin: origin.clone(),
                }],
                result: Box::new(TypeScriptExpr::Lambda {
                    parameter: format!(
                        "{right}: {}",
                        render_typescript_type(&type_ref_from_core_type(
                            parameter,
                            imported_types
                        )?)
                    ),
                    body: Box::new(binary(
                        TypeScriptExpr::Identifier { name: saved },
                        TypeScriptExpr::Identifier { name: right },
                    )),
                }),
            })
        }
        _ => None,
    })
}

fn lower_template(
    parts: Vec<CoreTemplatePart>,
    imported_values: &BTreeMap<String, String>,
    imported_types: &TypeScriptTypeContext,
) -> Lowered<TypeScriptExpr> {
    Ok(parts
        .into_iter()
        .map(|part| match part {
            CoreTemplatePart::Text { value, .. } => Ok(TypeScriptExpr::String { value }),
            CoreTemplatePart::Interpolation {
                value, evidence, ..
            } => {
                let evidence = evidence.ok_or_else(|| {
                    missing_evidence(
                        "template interpolation must select Show evidence before TypeScript lowering",
                    )
                })?;
                let dictionary =
                    selected_dictionary_expression(&evidence, imported_values, imported_types)?
                        .ok_or_else(|| {
                            missing_evidence(
                                "template interpolation requires materializable Show evidence",
                            )
                        })?;
                Ok(TypeScriptExpr::DictionaryCall {
                    dictionary: Box::new(dictionary),
                    method: "show".to_owned(),
                    arguments: vec![lower_core_expr_to_typescript(
                        value,
                        imported_values,
                        imported_types,
                    )?],
                })
            }
        }).collect::<Lowered<Vec<_>>>()?
        .into_iter()
        .reduce(|left, right| TypeScriptExpr::Binary {
            operator: "+".to_owned(),
            left: Box::new(left),
            right: Box::new(right),
        })
        .unwrap_or(TypeScriptExpr::String {
            value: String::new(),
        }))
}

fn callback_returns_either(type_ref: &super::TypeScriptType) -> bool {
    let mut result = type_ref;
    while let super::TypeScriptType::Function { result: next, .. } = result {
        result = next;
    }
    matches!(type_ref, super::TypeScriptType::Function { .. })
        && matches!(result, super::TypeScriptType::Either { .. })
}

fn lower_constrained_call(
    callee: String,
    mut arguments: Vec<TypeScriptExpr>,
    type_arguments: Vec<super::TypeScriptType>,
    evidence: Vec<TypeScriptExpr>,
    deferred_parameters: Vec<CoreType>,
    deferred_type_constructor_parameters: Vec<String>,
    evidence_argument_index: Option<usize>,
    imported_types: &TypeScriptTypeContext,
    mut result_type: super::TypeScriptType,
    supplied_types: &[super::TypeScriptType],
    origin: crate::SourceSpan,
) -> Lowered<TypeScriptExpr> {
    if deferred_parameters.is_empty() {
        let index = evidence_argument_index.unwrap_or(arguments.len());
        arguments.splice(index..index, evidence);
        return Ok(TypeScriptExpr::Call {
            callee,
            arguments,
            type_arguments,
            checked_callee_type: None,
        });
    }

    let parameters = deferred_parameters
        .into_iter()
        .enumerate()
        .map(|(index, type_ref)| {
            let name = format!("__ssrg$partial${index}");
            let parameter_type = type_ref_from_core_type_with_erasure(
                &type_ref,
                imported_types,
                &deferred_type_constructor_parameters,
            )?;
            let super::TypeScriptType::Function { result, .. } = &result_type else {
                return Err(unexpected_shape("checked partial source arity"));
            };
            result_type = (**result).clone();
            Ok((name, parameter_type))
        })
        .collect::<Lowered<Vec<_>>>()?;
    let initializer = if arguments.is_empty() {
        TypeScriptExpr::Identifier { name: callee }
    } else {
        // Check the supplied prefix before TS infers its generic parameters
        // from a callback's Either union. The remaining source parameters still
        // precede dictionaries, which precede any returned function's stages.
        let checked_callee_type = (type_arguments.is_empty()
            && supplied_types.iter().any(callback_returns_either))
        .then(|| {
            supplied_types
                .iter()
                .cloned()
                .chain(parameters.iter().map(|(_, ty)| ty.clone()))
                .chain(std::iter::repeat_n(
                    super::TypeScriptType::Unknown,
                    evidence.len(),
                ))
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .fold(result_type.clone(), |result, parameter| {
                    super::TypeScriptType::Function {
                        parameter: Box::new(parameter),
                        result: Box::new(result),
                    }
                })
        });
        TypeScriptExpr::Call {
            callee,
            arguments,
            type_arguments,
            checked_callee_type,
        }
    };
    Ok(stage_deferred_call(
        initializer,
        parameters,
        evidence,
        result_type,
        origin,
    ))
}

/// Evaluate the callee and the supplied source prefix now. Only the remaining
/// source stages and their following dictionaries belong inside the closure.
/// The stage type is the checked instantiation, never host inference from a
/// later argument or an extra source arrow inferred from a returned function.
fn stage_deferred_call(
    initializer: TypeScriptExpr,
    parameters: Vec<(String, super::TypeScriptType)>,
    evidence: Vec<TypeScriptExpr>,
    result_type: super::TypeScriptType,
    origin: crate::SourceSpan,
) -> TypeScriptExpr {
    let name = "__ssrg$partial$stage".to_owned();
    let mut stage_type = result_type;
    for _ in &evidence {
        stage_type = super::TypeScriptType::Function {
            parameter: Box::new(super::TypeScriptType::Unknown),
            result: Box::new(stage_type),
        };
    }
    for (_, parameter) in parameters.iter().rev() {
        stage_type = super::TypeScriptType::Function {
            parameter: Box::new(parameter.clone()),
            result: Box::new(stage_type),
        };
    }
    let arguments = parameters
        .iter()
        .map(|(name, _)| TypeScriptExpr::Identifier { name: name.clone() })
        .chain(evidence)
        .collect();
    let result = parameters.into_iter().rev().fold(
        TypeScriptExpr::Call {
            callee: name.clone(),
            arguments,
            type_arguments: Vec::new(),
            checked_callee_type: None,
        },
        |body, (parameter, ty)| TypeScriptExpr::Lambda {
            parameter: format!("{parameter}: {}", render_typescript_type(&ty)),
            body: Box::new(body),
        },
    );
    TypeScriptExpr::Sequence {
        statements: vec![TypeScriptStatement::PureLet {
            type_parameters: vec![],
            name,
            type_ref: stage_type.clone(),
            initializer: TypeScriptExpr::CheckedResult {
                value: Box::new(initializer),
                type_ref: stage_type,
            },
            initializer_in_outer_scope: false,
            origin,
        }],
        result: Box::new(result),
    }
}

fn core_function_arity(type_ref: &CoreType) -> usize {
    match type_ref {
        CoreType::Function { result, .. } => 1 + core_function_arity(result),
        _ => 0,
    }
}

fn apply_returned_runtime_arguments(
    initializer: TypeScriptExpr,
    arguments: Vec<TypeScriptExpr>,
    argument_types: &[super::TypeScriptType],
    result_type: super::TypeScriptType,
    parameter_scope: &str,
    result_erased: bool,
    origin: crate::SourceSpan,
) -> TypeScriptExpr {
    if arguments.is_empty() {
        return initializer;
    }
    let name = format!("__ssrg${parameter_scope}$returned");
    let callable_type = argument_types
        .iter()
        .rev()
        .fold(result_type, |result, parameter| {
            super::TypeScriptType::Function {
                parameter: Box::new(parameter.clone()),
                result: Box::new(result),
            }
        });
    let initializer = if result_erased {
        TypeScriptExpr::CheckedResult {
            value: Box::new(initializer),
            type_ref: callable_type.clone(),
        }
    } else {
        initializer
    };
    TypeScriptExpr::Sequence {
        statements: vec![TypeScriptStatement::PureLet {
            type_parameters: Vec::new(),
            name: name.clone(),
            type_ref: callable_type,
            initializer,
            initializer_in_outer_scope: false,
            origin,
        }],
        result: Box::new(TypeScriptExpr::Call {
            callee: name,
            arguments,
            type_arguments: Vec::new(),
            checked_callee_type: None,
        }),
    }
}

fn lower_uncurried_runtime_call(
    callee: String,
    mut arguments: Vec<TypeScriptExpr>,
    trailing_arguments: Vec<TypeScriptExpr>,
    result_type: &CoreType,
    imported_types: &TypeScriptTypeContext,
    parameter_scope: &str,
    type_arguments: Vec<super::TypeScriptType>,
    remaining_parameters: Option<usize>,
    supplied_types: Vec<(usize, super::TypeScriptType)>,
    origin: crate::SourceSpan,
) -> Lowered<TypeScriptExpr> {
    let supplied = arguments.len();
    let mut parameters = Vec::new();
    let mut remaining = result_type;
    while let CoreType::Function { parameter, result } = remaining {
        if remaining_parameters.is_some_and(|count| parameters.len() == count) {
            break;
        }
        let index = parameters.len();
        let name = format!("__ssrg${parameter_scope}$partial${index}");
        let type_name =
            render_typescript_type(&type_ref_from_core_type(parameter, imported_types)?);
        arguments.push(TypeScriptExpr::Identifier { name: name.clone() });
        parameters.push((name, type_name));
        remaining = result;
    }
    // A runtime export is uncurried, but its source partial is strict. Capture
    // only the supplied source values now, using their checked CoreIr types.
    // Implicit dictionaries keep the runtime ABI's existing placement.
    let mut statements = Vec::new();
    if !parameters.is_empty() {
        for (index, type_ref) in supplied_types {
            let argument = arguments
                .get_mut(index)
                .filter(|_| index < supplied)
                .ok_or_else(|| unexpected_shape("checked supplied runtime argument must exist"))?;
            let name = format!("__ssrg${parameter_scope}$saved{index}");
            let initializer =
                std::mem::replace(argument, TypeScriptExpr::Identifier { name: name.clone() });
            statements.push(TypeScriptStatement::PureLet {
                type_parameters: vec![],
                name,
                type_ref,
                initializer,
                initializer_in_outer_scope: false,
                origin: origin.clone(),
            });
        }
    }
    arguments.extend(trailing_arguments);
    let call = if type_arguments.is_empty() {
        TypeScriptExpr::RuntimeCall { callee, arguments }
    } else {
        TypeScriptExpr::TypeApplicationCall {
            callee,
            type_arguments,
            arguments,
        }
    };
    // A Stream source such as `fromArray` returns `Stream<unknown, never, A>`,
    // and the runtime Stream type is invariant in its environment. State the
    // checked Stream type so the value fits its Seseragi type.
    let call = if parameter_scope == "stream" {
        TypeScriptExpr::CheckedResult {
            value: Box::new(call),
            type_ref: type_ref_from_core_type(remaining, imported_types)?,
        }
    } else {
        call
    };
    let result = parameters
        .into_iter()
        .rev()
        .fold(call, |body, (name, type_name)| TypeScriptExpr::Lambda {
            parameter: format!("{name}: {type_name}"),
            body: Box::new(body),
        });
    Ok(if statements.is_empty() {
        result
    } else {
        TypeScriptExpr::Sequence {
            statements,
            result: Box::new(result),
        }
    })
}

pub(super) fn typescript_expr_contains_await(expr: &TypeScriptExpr) -> bool {
    match expr {
        TypeScriptExpr::Await { .. } => true,
        TypeScriptExpr::CheckedResult { value, .. } => typescript_expr_contains_await(value),
        TypeScriptExpr::Tuple { elements } | TypeScriptExpr::Array { elements, .. } => {
            elements.iter().any(typescript_expr_contains_await)
        }
        TypeScriptExpr::FieldAccess { receiver, .. }
        | TypeScriptExpr::OptionalFieldAccess { receiver, .. } => {
            typescript_expr_contains_await(receiver)
        }
        TypeScriptExpr::Record { items, .. } => items
            .iter()
            .any(|item| typescript_expr_contains_await(item.value())),
        TypeScriptExpr::Lambda { body, .. } => typescript_expr_contains_await(body),
        TypeScriptExpr::Binary { left, right, .. } => {
            typescript_expr_contains_await(left) || typescript_expr_contains_await(right)
        }
        TypeScriptExpr::Unary { operand, .. } => typescript_expr_contains_await(operand),
        TypeScriptExpr::Conditional {
            condition,
            then_branch,
            else_branch,
        } => {
            typescript_expr_contains_await(condition)
                || typescript_expr_contains_await(then_branch)
                || typescript_expr_contains_await(else_branch)
        }
        TypeScriptExpr::Decision {
            scrutinee,
            branches,
            ..
        } => {
            typescript_expr_contains_await(scrutinee)
                || branches.iter().any(|branch| {
                    branch
                        .guard
                        .as_ref()
                        .is_some_and(typescript_expr_contains_await)
                        || typescript_expr_contains_await(&branch.value)
                })
        }
        TypeScriptExpr::Call { arguments, .. }
        | TypeScriptExpr::ForeignTaskCall { arguments, .. }
        | TypeScriptExpr::TypeApplicationCall { arguments, .. }
        | TypeScriptExpr::RuntimeCall { arguments, .. } => {
            arguments.iter().any(typescript_expr_contains_await)
        }
        TypeScriptExpr::DictionaryCall {
            dictionary,
            arguments,
            ..
        } => {
            typescript_expr_contains_await(dictionary)
                || arguments.iter().any(typescript_expr_contains_await)
        }
        TypeScriptExpr::Sequence { statements, result } => {
            statements.iter().any(statement_contains_await)
                || typescript_expr_contains_await(result)
        }
        TypeScriptExpr::MonadDo {
            dictionary,
            statements,
            result,
        } => {
            typescript_expr_contains_await(dictionary)
                || statements.iter().any(statement_contains_await)
                || typescript_expr_contains_await(result)
        }
        TypeScriptExpr::Undefined
        | TypeScriptExpr::EmptyDictionary
        | TypeScriptExpr::Bigint { .. }
        | TypeScriptExpr::Number { .. }
        | TypeScriptExpr::String { .. }
        | TypeScriptExpr::Boolean { .. }
        | TypeScriptExpr::Identifier { .. }
        | TypeScriptExpr::RuntimeReference { .. }
        | TypeScriptExpr::CurriedRuntimeReference { .. } => false,
    }
}

fn lower_widened_arguments(
    callee: &str,
    signature: Option<&crate::CoreCallSignature>,
    is_method: bool,
    arguments: Vec<CoreExpr>,
    imported_values: &BTreeMap<String, String>,
    imported_types: &TypeScriptTypeContext,
) -> Lowered<Vec<TypeScriptExpr>> {
    let widened = widened_argument_types(
        callee,
        signature,
        is_method,
        arguments.len(),
        imported_types,
    )?;
    Ok(
        lower_core_expressions(arguments, imported_values, imported_types)?
            .into_iter()
            .zip(widened)
            .map(|(argument, widened)| match widened {
                Some(type_ref) => TypeScriptExpr::CheckedResult {
                    value: Box::new(argument),
                    type_ref,
                },
                None => argument,
            })
            .collect(),
    )
}

/// The types of the Effect and Stream arguments that widen to what another
/// argument of the same standard function or trait method needs. TypeScript
/// would take the services from one argument and reject the others. A call of a
/// source function names its type arguments instead.
fn widened_argument_types(
    callee: &str,
    signature: Option<&crate::CoreCallSignature>,
    is_method: bool,
    arguments: usize,
    imported_types: &TypeScriptTypeContext,
) -> Lowered<Vec<Option<TypeScriptType>>> {
    let Some(signature) = signature.filter(|signature| {
        (is_method || callee.starts_with("std/"))
            && signature.parameters.len() >= arguments
            && signature.argument_types.len() == arguments
            && signature.instantiated_type_arguments.len() == signature.type_parameters.len()
    }) else {
        return Ok(vec![None; arguments]);
    };
    let instantiated = |template: &CoreType| -> Option<CoreType> {
        signature
            .type_parameters
            .iter()
            .zip(&signature.instantiated_type_arguments)
            .find(|(parameter, _)| {
                matches!(template, CoreType::Named { name, arguments }
                    if arguments.is_empty() && *name == parameter.name)
            })
            .map(|(_, argument)| argument.clone())
            .or_else(|| {
                let is_open = signature
                    .type_parameters
                    .iter()
                    .any(|parameter| template.mentions_type_parameter(&parameter.name));
                (!is_open).then(|| template.clone())
            })
    };
    signature
        .argument_types
        .iter()
        .zip(&signature.parameters)
        .map(|(argument, parameter)| {
            let Some([services, failure, _]) = parameter.effect_or_stream_arguments() else {
                return Ok(None);
            };
            let Some([needed, raised, _]) = argument.effect_or_stream_arguments() else {
                return Ok(None);
            };
            let (Some(services), Some(failure)) = (instantiated(services), instantiated(failure))
            else {
                return Ok(None);
            };
            // TypeScript itself joins an Effect without services, and the
            // failures, when a function takes its arguments at once.
            let needs_services = !matches!(needed, CoreType::Record { fields, .. }
                if fields.is_empty());
            if (services == *needed || !is_method && !needs_services)
                && (failure == *raised || !is_method)
            {
                return Ok(None);
            }
            let mut widened = argument.clone();
            if let CoreType::Named { arguments, .. } | CoreType::ExternalNamed { arguments, .. } =
                &mut widened
            {
                arguments[0] = services;
                arguments[1] = failure;
            }
            type_ref_from_core_type(&widened, imported_types).map(Some)
        })
        .collect()
}

fn lower_core_expressions(
    expressions: Vec<CoreExpr>,
    imported_values: &BTreeMap<String, String>,
    imported_types: &TypeScriptTypeContext,
) -> Lowered<Vec<TypeScriptExpr>> {
    expressions
        .into_iter()
        .map(|expression| {
            lower_core_expr_to_typescript(expression, imported_values, imported_types)
        })
        .collect()
}

// Empty inputs cannot supply a host generic argument. Keep the element
// already selected by the source checker before TypeScript infers unknown.
fn checked_either_runtime_arguments(
    name: &str,
    supplied: &[super::TypeScriptType],
    result: &CoreType,
    imported_types: &TypeScriptTypeContext,
) -> Lowered<Vec<super::TypeScriptType>> {
    use super::TypeScriptType as Ty;
    let arity = runtime_standard_operation(name)
        .ok_or_else(|| missing_runtime("checked Either operation"))?
        .source_arity;
    let full = supplied.iter().rev().fold(
        type_ref_from_core_type(result, imported_types)?,
        |result, parameter| Ty::Function {
            parameter: Box::new(parameter.clone()),
            result: Box::new(result),
        },
    );
    let mut remaining = &full;
    let mut parameters = Vec::new();
    for _ in 0..arity {
        let Ty::Function { parameter, result } = remaining else {
            return Ok(Vec::new());
        };
        parameters.push(parameter.as_ref());
        remaining = result;
    }
    let arrow = |value: &Ty| match value {
        Ty::Function { parameter, result } => {
            Some((parameter.as_ref().clone(), result.as_ref().clone()))
        }
        _ => None,
    };
    let sum = |value: &Ty| match value {
        Ty::Either { error, value } => Some((error.as_ref().clone(), value.as_ref().clone())),
        _ => None,
    };
    let selected = (|| {
        Some(match name {
            "std/either::mapLeft" => {
                let (error, value) = sum(parameters[1])?;
                let (_, mapped) = arrow(parameters[0])?;
                vec![error, mapped, value]
            }
            "std/either::mapRight" => {
                let (error, value) = sum(parameters[1])?;
                let (_, mapped) = arrow(parameters[0])?;
                vec![error, value, mapped]
            }
            "std/either::bimap" => {
                let (error, value) = sum(parameters[2])?;
                let (_, mapped_error) = arrow(parameters[0])?;
                let (_, mapped_value) = arrow(parameters[1])?;
                vec![error, mapped_error, value, mapped_value]
            }
            "std/either::fold" => {
                let (error, value) = sum(parameters[2])?;
                vec![error, value, remaining.clone()]
            }
            "std/either::swap" | "std/transformer/either::fromEither" => {
                let (error, value) = sum(parameters[0])?;
                vec![error, value]
            }
            "std/either::traverse" => {
                let (input, output) = arrow(parameters[0])?;
                let (error, value) = sum(&output)?;
                vec![error, input, value]
            }
            _ => return None,
        })
    })();
    Ok(selected.unwrap_or_default())
}

fn checked_array_result_element(
    type_ref: &CoreType,
    imported_types: &TypeScriptTypeContext,
) -> Lowered<Option<super::TypeScriptType>> {
    let mut result = type_ref;
    while let CoreType::Function { result: next, .. } = result {
        result = next;
    }
    let arguments = match result {
        CoreType::Named { name, arguments }
            if matches!(name.as_str(), "Array" | "std/prelude::Array") =>
        {
            arguments
        }
        CoreType::ExternalNamed {
            canonical,
            arguments,
            ..
        } if canonical == "std/prelude::Array" => arguments,
        _ => return Ok(None),
    };
    let [element] = arguments.as_slice() else {
        return Ok(None);
    };
    (!matches!(element, CoreType::Hole))
        .then(|| type_ref_from_core_type(element, imported_types))
        .transpose()
}

fn list_cons_element_type(
    type_ref: &CoreType,
    imported_types: &TypeScriptTypeContext,
) -> Lowered<super::TypeScriptType> {
    let mut result = type_ref;
    while let CoreType::Function { result: next, .. } = result {
        result = next;
    }
    match result {
        CoreType::Named { name, arguments } if name == "List" && arguments.len() == 1 => {
            Ok(type_ref_from_core_type(&arguments[0], imported_types)?)
        }
        _ => Err(unexpected_shape("checked List cons must return a List")),
    }
}

/// Strict TypeScript rejects `===` between types that cannot overlap. Literals,
/// control-flow narrowing (`x ? x === false : ...`) and generic inference can
/// all give an operand a literal type, so the left operand is asserted to the
/// comparison's own type. The assertion has no runtime effect.
fn widen_equality_operand(
    operator: &str,
    left: TypeScriptExpr,
    evidence: &[crate::CoreCallEvidence],
) -> TypeScriptExpr {
    if !matches!(operator, "===" | "!==") || matches!(left, TypeScriptExpr::CheckedResult { .. }) {
        return left;
    }
    let [selected] = evidence else {
        return left;
    };
    let type_ref = match selected.constraint.arguments.as_slice() {
        [CoreType::Named { name, arguments }] if arguments.is_empty() => match name.as_str() {
            "Int" => TypeScriptType::Number,
            "Bool" => TypeScriptType::Boolean,
            "String" | "Char" => TypeScriptType::String,
            _ => return left,
        },
        _ => return left,
    };
    TypeScriptExpr::CheckedResult {
        value: Box::new(left),
        type_ref,
    }
}

fn lower_binary(
    operator: String,
    left: CoreExpr,
    right: CoreExpr,
    evidence: Vec<crate::CoreCallEvidence>,
    type_ref: CoreType,
    imported_values: &BTreeMap<String, String>,
    imported_types: &TypeScriptTypeContext,
) -> Lowered<TypeScriptExpr> {
    let left = lower_core_expr_to_typescript(left, imported_values, imported_types)?;
    let right = lower_core_expr_to_typescript(right, imported_values, imported_types)?;
    if operator == ":" {
        return Ok(TypeScriptExpr::TypeApplicationCall {
            callee: crate::list_ops::runtime_list_cons_operation()
                .local_name
                .to_owned(),
            type_arguments: vec![list_cons_element_type(&type_ref, imported_types)?],
            arguments: vec![left, right],
        });
    }
    if let Some(operation) = runtime_range_operation(&operator) {
        return Ok(TypeScriptExpr::RuntimeCall {
            callee: operation.local_name.to_owned(),
            arguments: vec![left, right],
        });
    }
    if is_int_type(&type_ref) {
        if let Some(operation) = runtime_int_operation_with_evidence(&operator, &evidence) {
            return Ok(TypeScriptExpr::RuntimeCall {
                callee: operation.local_name.to_owned(),
                arguments: vec![left, right],
            });
        }
    }
    if let Some(operator) = javascript_operator_with_evidence(&operator, &evidence) {
        let left = widen_equality_operand(operator, left, &evidence);
        return Ok(TypeScriptExpr::Binary {
            operator: operator.to_owned(),
            left: Box::new(left),
            right: Box::new(right),
        });
    }
    if standard_operator(&operator)
        .is_some_and(|operator| operator.kind == StandardOperatorKind::Comparison)
    {
        let dictionary = evidence
            .first()
            .map(|selected| {
                selected_dictionary_expression(&selected, imported_values, imported_types)
            })
            .transpose()?
            .flatten()
            .ok_or_else(|| missing_evidence("comparison requires materialized Ord evidence"))?;
        return Ok(comparison_result(&operator, dictionary, left, right)?);
    }
    if matches!(operator.as_str(), "==" | "!=") {
        if let Some(selected) = evidence
            .first()
            .map(|selected| {
                selected_dictionary_expression(&selected, imported_values, imported_types)
            })
            .transpose()?
            .flatten()
        {
            let equals = TypeScriptExpr::DictionaryCall {
                dictionary: Box::new(selected),
                method: "eq".to_owned(),
                arguments: vec![left, right],
            };
            return Ok(if operator == "==" {
                equals
            } else {
                TypeScriptExpr::Binary {
                    operator: "===".to_owned(),
                    left: Box::new(equals),
                    right: Box::new(TypeScriptExpr::Boolean { value: false }),
                }
            });
        }
    }
    if let Some(method) = operator_trait_method(&operator) {
        if let Some(selected) = evidence
            .first()
            .map(|selected| {
                selected_dictionary_expression(&selected, imported_values, imported_types)
            })
            .transpose()?
            .flatten()
        {
            return Ok(TypeScriptExpr::DictionaryCall {
                dictionary: Box::new(selected),
                method: method.to_owned(),
                arguments: vec![left, right],
            });
        }
    }
    Ok(TypeScriptExpr::Binary {
        operator: typescript_binary_operator(&operator).to_owned(),
        left: Box::new(left),
        right: Box::new(right),
    })
}

// Applying the first operand invokes the selected method's first stage now.
// Its body may run before the second operand, including for a saved section.
fn lower_comparison_call(
    operator: &str,
    dictionary: TypeScriptExpr,
    arguments: Vec<TypeScriptExpr>,
    result_type: &CoreType,
    imported_types: &TypeScriptTypeContext,
    origin: crate::SourceSpan,
) -> Lowered<TypeScriptExpr> {
    if arguments.len() == 2 {
        let [left, right]: [TypeScriptExpr; 2] = arguments
            .try_into()
            .map_err(|_| unexpected_shape("checked comparison requires two operands"))?;
        return comparison_result(operator, dictionary, left, right);
    }
    let CoreType::Function { parameter, result } = result_type else {
        return Err(unexpected_shape("checked comparison partial type"));
    };
    let parameter_type = type_ref_from_core_type(parameter, imported_types)?;
    if arguments.is_empty() {
        let left = "__ssrg$comparison$left".to_owned();
        return Ok(TypeScriptExpr::Lambda {
            parameter: format!("{left}: {}", render_typescript_type(&parameter_type)),
            body: Box::new(lower_comparison_call(
                operator,
                dictionary,
                vec![TypeScriptExpr::Identifier { name: left }],
                result,
                imported_types,
                origin,
            )?),
        });
    }
    let name = "__ssrg$comparison$stage".to_owned();
    let right = "__ssrg$comparison$right".to_owned();
    let stage_type = super::TypeScriptType::Function {
        parameter: Box::new(parameter_type.clone()),
        result: Box::new(super::TypeScriptType::Ordering),
    };
    Ok(TypeScriptExpr::Sequence {
        statements: vec![TypeScriptStatement::PureLet {
            type_parameters: vec![],
            name: name.clone(),
            type_ref: stage_type,
            initializer: TypeScriptExpr::DictionaryCall {
                dictionary: Box::new(dictionary),
                method: "compare".to_owned(),
                arguments,
            },
            initializer_in_outer_scope: false,
            origin,
        }],
        result: Box::new(TypeScriptExpr::Lambda {
            parameter: format!("{right}: {}", render_typescript_type(&parameter_type)),
            body: Box::new(comparison_ordering_result(
                operator,
                TypeScriptExpr::Call {
                    callee: name,
                    arguments: vec![TypeScriptExpr::Identifier { name: right }],
                    type_arguments: Vec::new(),
                    checked_callee_type: None,
                },
            )?),
        }),
    })
}

/// Inspect the canonical Ordering tag once; operands and compare each execute once.
fn comparison_result(
    operator: &str,
    dictionary: TypeScriptExpr,
    left: TypeScriptExpr,
    right: TypeScriptExpr,
) -> Lowered<TypeScriptExpr> {
    comparison_ordering_result(
        operator,
        TypeScriptExpr::DictionaryCall {
            dictionary: Box::new(dictionary),
            method: "compare".to_owned(),
            arguments: vec![left, right],
        },
    )
}

fn comparison_ordering_result(operator: &str, ordering: TypeScriptExpr) -> Lowered<TypeScriptExpr> {
    let (test, tag) = match operator {
        "<" => ("===", "Less"),
        "<=" => ("!==", "Greater"),
        ">" => ("===", "Greater"),
        ">=" => ("!==", "Less"),
        _ => {
            return Err(unexpected_shape(
                "comparison metadata must identify an Ord operator",
            ))
        }
    };
    Ok(TypeScriptExpr::Binary {
        operator: test.to_owned(),
        left: Box::new(TypeScriptExpr::FieldAccess {
            receiver: Box::new(ordering),
            field: "tag".to_owned(),
        }),
        right: Box::new(TypeScriptExpr::String {
            value: tag.to_owned(),
        }),
    })
}

// Preserve source-selected operand types when TypeScript has no contextual
// function type (returned sections) or would infer generics too early.
fn checked_operator_reference(
    value: TypeScriptExpr,
    type_ref: &CoreType,
    imported_types: &TypeScriptTypeContext,
) -> Lowered<TypeScriptExpr> {
    Ok(TypeScriptExpr::CheckedResult {
        value: Box::new(value),
        type_ref: type_ref_from_core_type(type_ref, imported_types)?,
    })
}

fn operator_trait_method(operator: &str) -> Option<&'static str> {
    standard_operator(operator)
        .filter(|operator| operator.kind == StandardOperatorKind::Arithmetic)
        .map(|operator| operator.method_name)
}

fn curried_dictionary_method_reference(dictionary: TypeScriptExpr, method: &str) -> TypeScriptExpr {
    // The selected method already has the language's curried stages. An
    // eta-expanded two-argument wrapper would delay a one-parameter method's
    // body until its returned function receives the second source operand.
    TypeScriptExpr::DictionaryCall {
        dictionary: Box::new(dictionary),
        method: method.to_owned(),
        arguments: vec![],
    }
}

fn equality_reference_from_evidence(
    evidence: &[crate::CoreCallEvidence],
    imported_values: &BTreeMap<String, String>,
    imported_types: &TypeScriptTypeContext,
) -> Lowered<Option<TypeScriptExpr>> {
    let [selected] = evidence else {
        return Ok(None);
    };
    if selected.constraint.name != "Eq" {
        return Ok(None);
    }
    if let Some(dictionary) =
        selected_dictionary_expression(&selected, imported_values, imported_types)?
    {
        return Ok(Some(curried_dictionary_method_reference(dictionary, "eq")));
    }
    Ok(strict_equality_operator_with_evidence("==", evidence).map(curried_binary_reference))
}

fn lower_trait_operator_call(
    dictionary: TypeScriptExpr,
    operator: &StandardTraitOperator,
    supplied_source_arguments: Vec<TypeScriptExpr>,
    method_evidence: Vec<TypeScriptExpr>,
) -> Lowered<TypeScriptExpr> {
    if supplied_source_arguments.len() > operator.method_operand_sources.len() {
        return Err(unexpected_shape(
            "trait operator receives at most its source operands",
        ));
    }
    let supplied_count = supplied_source_arguments.len();
    let mut source_arguments = [None, None];
    for (source_index, argument) in supplied_source_arguments.into_iter().enumerate() {
        source_arguments[source_index] = Some(argument);
    }
    for source_index in supplied_count..source_arguments.len() {
        source_arguments[source_index] = Some(TypeScriptExpr::Identifier {
            name: format!("__ssrg$operator$argument${source_index}"),
        });
    }
    let mut method_arguments = operator
        .method_operand_sources
        .iter()
        .map(|source_index| {
            source_arguments
                .get_mut(*source_index)
                .and_then(Option::take)
                .ok_or_else(|| unexpected_shape("trait operator order must be a permutation"))
        })
        .collect::<Lowered<Vec<_>>>()?;
    method_arguments.extend(method_evidence);
    let mut result = TypeScriptExpr::DictionaryCall {
        dictionary: Box::new(dictionary),
        method: operator.method_name.to_owned(),
        arguments: method_arguments,
    };
    for source_index in (supplied_count..source_arguments.len()).rev() {
        result = TypeScriptExpr::Lambda {
            parameter: format!("__ssrg$operator$argument${source_index}"),
            body: Box::new(result),
        };
    }
    Ok(result)
}

fn negated_equality_reference(
    dictionary: TypeScriptExpr,
    type_ref: &CoreType,
    imported_types: &TypeScriptTypeContext,
    origin: crate::SourceSpan,
) -> Lowered<TypeScriptExpr> {
    let CoreType::Function {
        parameter: left_type,
        result: stage_type,
    } = type_ref
    else {
        return Err(unexpected_shape(
            "checked equality reference must have two source operands",
        ));
    };
    let CoreType::Function {
        parameter: right_type,
        ..
    } = stage_type.as_ref()
    else {
        return Err(unexpected_shape(
            "checked equality reference must return its right source stage",
        ));
    };
    let method = "__ssrg$equality$method".to_owned();
    let stage = "__ssrg$equality$stage".to_owned();
    let left = "__ssrg$equality$left".to_owned();
    let right = "__ssrg$equality$right".to_owned();
    Ok(TypeScriptExpr::Sequence {
        statements: vec![TypeScriptStatement::PureLet {
            type_parameters: vec![],
            name: method.clone(),
            type_ref: type_ref_from_core_type(type_ref, imported_types)?,
            initializer: curried_dictionary_method_reference(dictionary, "eq"),
            initializer_in_outer_scope: false,
            origin: origin.clone(),
        }],
        result: Box::new(TypeScriptExpr::Lambda {
            parameter: format!(
                "{left}: {}",
                render_typescript_type(&type_ref_from_core_type(left_type, imported_types)?)
            ),
            body: Box::new(TypeScriptExpr::Sequence {
                statements: vec![TypeScriptStatement::PureLet {
                    type_parameters: vec![],
                    name: stage.clone(),
                    type_ref: type_ref_from_core_type(stage_type, imported_types)?,
                    initializer: TypeScriptExpr::Call {
                        callee: method,
                        arguments: vec![TypeScriptExpr::Identifier { name: left }],
                        type_arguments: Vec::new(),
                        checked_callee_type: None,
                    },
                    initializer_in_outer_scope: false,
                    origin,
                }],
                result: Box::new(TypeScriptExpr::Lambda {
                    parameter: format!(
                        "{right}: {}",
                        render_typescript_type(&type_ref_from_core_type(
                            right_type,
                            imported_types
                        )?)
                    ),
                    body: Box::new(TypeScriptExpr::Binary {
                        operator: "===".to_owned(),
                        left: Box::new(TypeScriptExpr::Call {
                            callee: stage,
                            arguments: vec![TypeScriptExpr::Identifier { name: right }],
                            type_arguments: Vec::new(),
                            checked_callee_type: None,
                        }),
                        right: Box::new(TypeScriptExpr::Boolean { value: false }),
                    }),
                }),
            }),
        }),
    })
}

fn curried_binary_reference(operator: &str) -> TypeScriptExpr {
    let left = "_argument0".to_owned();
    let right = "_argument1".to_owned();
    TypeScriptExpr::Lambda {
        parameter: left.clone(),
        body: Box::new(TypeScriptExpr::Lambda {
            parameter: right.clone(),
            body: Box::new(TypeScriptExpr::Binary {
                operator: operator.to_owned(),
                left: Box::new(TypeScriptExpr::Identifier { name: left }),
                right: Box::new(TypeScriptExpr::Identifier { name: right }),
            }),
        }),
    }
}

/// The one Console function that takes a dictionary, after its value.
const PRINT_VALUE: &str = "std/console::printValue";

fn effect_call_dictionaries(
    callee: &str,
    evidence: &[crate::CoreCallEvidence],
    imported_values: &BTreeMap<String, String>,
    imported_types: &TypeScriptTypeContext,
) -> Lowered<Vec<TypeScriptExpr>> {
    let assertion = matches!(callee, "std/test::equal" | "std/test::notEqual");
    let test = assertion || matches!(callee, "std/test::expectFailure" | "std/test::property");
    evidence
        .iter()
        .map(|selected| {
            if assertion && selected.constraint.trait_identity.as_deref() == Some("std/prelude::Eq")
            {
                return equality_reference_from_evidence(
                    std::slice::from_ref(selected),
                    imported_values,
                    imported_types,
                )?
                .ok_or_else(|| {
                    missing_evidence("std/test assertion requires selected Eq evidence")
                });
            }
            let dictionary =
                selected_dictionary_expression(selected, imported_values, imported_types)?
                    .ok_or_else(|| {
                        missing_evidence("constrained effect call requires materializable evidence")
                    })?;
            if test
                && selected.constraint.trait_identity.as_deref() == Some("std/prelude::Debug")
                && matches!(
                    selected.evidence,
                    crate::CoreInstanceEvidence::Parameter { .. }
                )
            {
                Ok(TypeScriptExpr::Record {
                    items: vec![TypeScriptRecordValueItem::Field {
                        name: "debug".into(),
                        value: TypeScriptExpr::FieldAccess {
                            receiver: Box::new(dictionary),
                            field: "debug".into(),
                        },
                    }],
                    asserted_type: None,
                })
            } else {
                Ok(dictionary)
            }
        })
        .collect()
}

fn lower_effect_operation(
    operation: String,
    arguments: Vec<CoreExpr>,
    imported_values: &BTreeMap<String, String>,
    imported_types: &TypeScriptTypeContext,
) -> Lowered<TypeScriptExpr> {
    let runtime_operation = runtime_effect_operation(&operation);
    let mut arguments = lower_core_expressions(arguments, imported_values, imported_types)?;
    if operation == "effect.succeed" && arguments.is_empty() {
        arguments.push(TypeScriptExpr::Undefined);
    }
    Ok(TypeScriptExpr::RuntimeCall {
        callee: runtime_operation
            .map(|operation| operation.local_name.to_owned())
            .unwrap_or_else(|| safe_identifier(&operation)),
        arguments,
    })
}

fn read_as_never(statement: TypeScriptStatement) -> TypeScriptStatement {
    let TypeScriptStatement::PureLet {
        type_parameters,
        name,
        initializer,
        initializer_in_outer_scope,
        origin,
        ..
    } = statement
    else {
        return statement;
    };
    TypeScriptStatement::PureLet {
        type_parameters,
        name,
        type_ref: TypeScriptType::Never,
        initializer: TypeScriptExpr::CheckedResult {
            value: Box::new(initializer),
            type_ref: TypeScriptType::Never,
        },
        initializer_in_outer_scope,
        origin,
    }
}

/// An action of a `do`. One that can fail with a `Js.Error` tells the runtime
/// where the `do` receives the failure.
fn lower_action(
    value: CoreExpr,
    observes_js_error: bool,
    imported_values: &BTreeMap<String, String>,
    imported_types: &TypeScriptTypeContext,
) -> Lowered<TypeScriptExpr> {
    let origin = crate::core_expr_origin(&value).clone();
    let value = lower_core_expr_to_typescript(value, imported_values, imported_types)?;
    if !observes_js_error || !imported_types.retains_runtime_sources() {
        return Ok(value);
    }
    Ok(TypeScriptExpr::RuntimeCall {
        callee: OBSERVE_FOREIGN_TASK.to_owned(),
        arguments: vec![
            value,
            TypeScriptExpr::Identifier {
                name: imported_types.runtime_source(origin),
            },
        ],
    })
}

fn lower_core_statement_to_typescript(
    statement: CoreStatement,
    imported_values: &BTreeMap<String, String>,
    imported_types: &TypeScriptTypeContext,
) -> Lowered<TypeScriptStatement> {
    let origin = match &statement {
        CoreStatement::Effect { value, .. } => crate::core_expr_origin(value).clone(),
        CoreStatement::PureLet { origin, .. }
        | CoreStatement::Bind { origin, .. }
        | CoreStatement::LocalFunction { origin, .. } => origin.clone(),
    };
    let imported_types = &imported_types.with_origin(&origin);
    (|| {
        Ok(match statement {
            CoreStatement::Effect {
                value,
                observes_js_error,
            } => TypeScriptStatement::Effect {
                value: lower_action(value, observes_js_error, imported_values, imported_types)?,
            },
            CoreStatement::PureLet {
                type_parameters,
                name,
                type_ref,
                value,
                origin,
            } => {
                // `let z = y` after `y <- Nothing` never runs, and `z` is read
                // as `never`, as `y` is, so that it fits any use.
                let unfixed = type_ref == CoreType::Hole && type_parameters.is_empty();
                let statement = TypeScriptStatement::PureLet {
                    // Non-recursive let initializers resolve before introducing the
                    // new binding. A JS const would otherwise capture outer references
                    // with the same name in its temporal dead zone, including lambdas.
                    initializer_in_outer_scope: crate::core_free_variables(&value).map_or(
                        true,
                        |free| {
                            free.names.iter().any(|reference| {
                                imported_values
                                    .get(reference)
                                    .cloned()
                                    .unwrap_or_else(|| local_name(reference))
                                    == safe_identifier(&name)
                            })
                        },
                    ),
                    type_ref: type_ref_from_core_type(
                        &type_ref,
                        &imported_types
                            .with_parameters(&type_parameters)
                            .erasing_unbound_names(),
                    )?,
                    initializer: {
                        let scoped_types = imported_types.with_parameters(&type_parameters);
                        let scoped_types = match &value {
                            CoreExpr::Lambda { .. } => scoped_types.in_function(&name),
                            _ => scoped_types,
                        };
                        lower_core_expr_to_typescript(value, imported_values, &scoped_types)?
                    },
                    type_parameters,
                    name: safe_identifier(&name),
                    origin,
                };
                if unfixed {
                    read_as_never(statement)
                } else {
                    statement
                }
            }
            CoreStatement::Bind {
                name,
                type_ref,
                value,
                origin,
                observes_js_error,
            } => TypeScriptStatement::Const {
                name: safe_identifier(&name),
                type_ref: type_ref_from_core_type(
                    &type_ref,
                    &imported_types.erasing_unbound_names(),
                )?,
                initializer: lower_action(
                    value,
                    observes_js_error,
                    imported_values,
                    imported_types,
                )?,
                origin,
            },
            CoreStatement::LocalFunction {
                initializer_in_outer_scope,
                rec_group,
                return_type,
                name,
                type_parameters,
                constraints,
                parameters,
                body,
                origin,
            } => {
                let scoped_types = imported_types
                    .with_parameters(&type_parameters)
                    .in_function(&name);
                let imported_types = &scoped_types;
                let type_constructor_parameters = type_parameters
                    .iter()
                    .filter(|parameter| parameter.is_constructor())
                    .map(|parameter| parameter.name.clone())
                    .collect::<Vec<_>>();
                let mut statement = TypeScriptStatement::LocalFunction {
                    initializer_in_outer_scope,
                    rec_group,
                    return_type: return_type
                        .as_ref()
                        .map(|ty| type_ref_from_core_type(ty, imported_types))
                        .transpose()?,
                    name: safe_identifier(&name),
                    type_parameters,
                    constraints: constraints
                        .into_iter()
                        .map(|constraint| {
                            Ok(super::TypeScriptInstanceConstraint {
                                name: constraint.name,
                                trait_identity: constraint.trait_identity,
                                arguments: constraint
                                    .arguments
                                    .iter()
                                    .map(|argument| {
                                        type_ref_from_core_type(argument, imported_types)
                                    })
                                    .collect::<Lowered<Vec<_>>>()?,
                            })
                        })
                        .collect::<Lowered<Vec<_>>>()?,
                    parameters: parameters
                        .into_iter()
                        .map(|parameter| {
                            lower_core_parameter_to_typescript(
                                parameter,
                                imported_types,
                                &type_constructor_parameters,
                            )
                        })
                        .collect::<Lowered<Vec<_>>>()?,
                    body: lower_core_expr_to_typescript(body, imported_values, imported_types)?,
                    origin,
                };
                if let TypeScriptStatement::LocalFunction {
                    initializer_in_outer_scope: false,
                    name,
                    constraints,
                    parameters,
                    body,
                    ..
                } = &mut statement
                {
                    let arity = parameters.len() + constraints.len();
                    crate::self_tail_sources::elide_self_tail_step_sources(
                        body, name, parameters, arity,
                    );
                }
                statement
            }
        })
    })()
    .map_err(|error: crate::LoweringInternalError| error.at(&origin))
}

fn lower_monad_do_statement(
    statement: CoreMonadDoStatement,
    imported_values: &BTreeMap<String, String>,
    imported_types: &TypeScriptTypeContext,
) -> Lowered<TypeScriptStatement> {
    let origin = match &statement {
        CoreMonadDoStatement::Expression { value } => crate::core_expr_origin(value).clone(),
        CoreMonadDoStatement::PureLet { origin, .. }
        | CoreMonadDoStatement::Bind { origin, .. } => origin.clone(),
    };
    let imported_types = &imported_types.with_origin(&origin);
    (|| {
        Ok(match statement {
            CoreMonadDoStatement::Expression { value } => TypeScriptStatement::Effect {
                value: lower_core_expr_to_typescript(value, imported_values, imported_types)?,
            },
            CoreMonadDoStatement::PureLet {
                type_parameters,
                constraints,
                name,
                type_ref,
                mut value,
                origin,
            } => {
                let statement = if constraints.is_empty() {
                    CoreStatement::PureLet {
                        type_parameters,
                        name,
                        type_ref,
                        value,
                        origin,
                    }
                } else {
                    let mut parameters = Vec::new();
                    while let CoreExpr::Lambda {
                        parameter, body, ..
                    } = value
                    {
                        parameters.push(parameter);
                        value = *body;
                    }
                    CoreStatement::LocalFunction {
                        initializer_in_outer_scope: true,
                        rec_group: None,
                        return_type: None,
                        name,
                        type_parameters,
                        constraints,
                        parameters,
                        body: value,
                        origin,
                    }
                };
                lower_core_statement_to_typescript(statement, imported_values, imported_types)?
            }
            CoreMonadDoStatement::Bind {
                name,
                type_ref,
                value,
                origin,
            } => TypeScriptStatement::Const {
                name: safe_identifier(&name),
                type_ref: type_ref_from_core_type(
                    &type_ref,
                    &imported_types.erasing_unbound_names(),
                )?,
                initializer: lower_core_expr_to_typescript(value, imported_values, imported_types)?,
                origin,
            },
        })
    })()
    .map_err(|error: crate::LoweringInternalError| error.at(&origin))
}

fn typescript_binary_operator(operator: &str) -> &str {
    match operator {
        "==" => "===",
        "!=" => "!==",
        _ => operator,
    }
}

fn is_int_type(type_ref: &CoreType) -> bool {
    matches!(type_ref, CoreType::Named { name, arguments } if name == "Int" && arguments.is_empty())
}

fn statement_contains_await(statement: &TypeScriptStatement) -> bool {
    match statement {
        TypeScriptStatement::Effect { value } => typescript_expr_contains_await(value),
        TypeScriptStatement::PureLet { initializer, .. }
        | TypeScriptStatement::Const { initializer, .. } => {
            typescript_expr_contains_await(initializer)
        }
        TypeScriptStatement::LocalFunction { body, .. } => typescript_expr_contains_await(body),
    }
}

pub(super) fn needs_ordinary_call_annotation(signature: Option<&crate::CoreCallSignature>) -> bool {
    signature.is_some_and(|signature| {
        !signature.type_parameters.is_empty()
            && signature
                .type_parameters
                .iter()
                .all(|p| !p.is_constructor())
            && signature.instantiated_type_arguments.len() != signature.type_parameters.len()
    })
}

// Reify a complete ordinary source instantiation at the first curried stage.
// TypeScript otherwise fixes parameters before later arguments and dictionaries
// can infer them. Higher-kinded calls retain their checked erasure path.
fn ordinary_call_type_arguments(
    signature: Option<&crate::CoreCallSignature>,
    imported_types: &TypeScriptTypeContext,
) -> Lowered<Vec<super::TypeScriptType>> {
    signature
        .filter(|signature| {
            !signature.type_parameters.is_empty()
                && signature
                    .type_parameters
                    .iter()
                    .all(|p| !p.is_constructor())
                && signature.instantiated_type_arguments.len() == signature.type_parameters.len()
        })
        .map(|signature| {
            signature
                .instantiated_type_arguments
                .iter()
                .map(|ty| type_ref_from_core_type(ty, imported_types))
                .collect::<Lowered<Vec<_>>>()
        })
        .transpose()
        .map(Option::unwrap_or_default)
}

fn inferred_self_call_type_arguments(
    signature: Option<&crate::CoreCallSignature>,
    result_type: &CoreType,
    imported_types: &TypeScriptTypeContext,
) -> Lowered<Vec<super::TypeScriptType>> {
    let Some(signature) = signature.filter(|signature| {
        !signature.type_parameters.is_empty()
            && signature
                .type_parameters
                .iter()
                .all(|parameter| !parameter.is_constructor())
            && signature.instantiated_type_arguments.is_empty()
            && signature.parameters.len() == signature.argument_types.len()
    }) else {
        return Ok(Vec::new());
    };
    let names = signature
        .type_parameters
        .iter()
        .map(|parameter| parameter.name.as_str())
        .collect::<std::collections::BTreeSet<_>>();
    let mut bindings = std::collections::BTreeMap::new();
    for (template, actual) in signature.parameters.iter().zip(&signature.argument_types) {
        match_core_type_parameters(template, actual, &names, &mut bindings);
    }
    match_core_type_parameters(&signature.result, result_type, &names, &mut bindings);
    let Some(selected) = signature
        .type_parameters
        .iter()
        .map(|parameter| bindings.get(&parameter.name).cloned())
        .collect::<Option<Vec<_>>>()
    else {
        return Ok(Vec::new());
    };
    if selected.iter().any(core_type_contains_hole) {
        return Ok(Vec::new());
    }
    selected
        .iter()
        .map(|ty| type_ref_from_core_type(ty, imported_types))
        .collect()
}

fn match_core_type_parameters(
    template: &CoreType,
    actual: &CoreType,
    names: &std::collections::BTreeSet<&str>,
    bindings: &mut std::collections::BTreeMap<String, CoreType>,
) {
    match (template, actual) {
        (CoreType::Named { name, arguments }, _)
            if arguments.is_empty() && names.contains(name.as_str()) =>
        {
            if !core_type_contains_hole(actual) {
                bindings
                    .entry(name.clone())
                    .or_insert_with(|| actual.clone());
            }
        }
        (
            CoreType::Named {
                name: template_name,
                arguments: template_args,
            },
            CoreType::Named {
                name: actual_name,
                arguments: actual_args,
            },
        ) if template_name == actual_name && template_args.len() == actual_args.len() => {
            for (template_arg, actual_arg) in template_args.iter().zip(actual_args) {
                match_core_type_parameters(template_arg, actual_arg, names, bindings);
            }
        }
        (
            CoreType::ExternalNamed {
                canonical: template_canonical,
                arguments: template_args,
                ..
            },
            CoreType::ExternalNamed {
                canonical: actual_canonical,
                arguments: actual_args,
                ..
            },
        ) if template_canonical == actual_canonical && template_args.len() == actual_args.len() => {
            for (template_arg, actual_arg) in template_args.iter().zip(actual_args) {
                match_core_type_parameters(template_arg, actual_arg, names, bindings);
            }
        }
        (
            CoreType::Function {
                parameter: tp,
                result: tr,
            },
            CoreType::Function {
                parameter: ap,
                result: ar,
            },
        ) => {
            match_core_type_parameters(tp, ap, names, bindings);
            match_core_type_parameters(tr, ar, names, bindings);
        }
        (
            CoreType::Tuple {
                elements: template_elements,
            },
            CoreType::Tuple {
                elements: actual_elements,
            },
        ) if template_elements.len() == actual_elements.len() => {
            for (te, ae) in template_elements.iter().zip(actual_elements) {
                match_core_type_parameters(te, ae, names, bindings);
            }
        }
        (
            CoreType::Record {
                fields: template_fields,
                ..
            },
            CoreType::Record {
                fields: actual_fields,
                ..
            },
        ) => {
            for template_field in template_fields {
                if let Some(actual_field) = actual_fields
                    .iter()
                    .find(|field| field.name == template_field.name)
                {
                    match_core_type_parameters(
                        &template_field.type_ref,
                        &actual_field.type_ref,
                        names,
                        bindings,
                    );
                }
            }
        }
        _ => {}
    }
}

fn core_type_contains_hole(ty: &CoreType) -> bool {
    match ty {
        CoreType::Hole => true,
        CoreType::Named { arguments, .. } | CoreType::ExternalNamed { arguments, .. } => {
            arguments.iter().any(core_type_contains_hole)
        }
        CoreType::Function { parameter, result } => {
            core_type_contains_hole(parameter) || core_type_contains_hole(result)
        }
        CoreType::Tuple { elements } => elements.iter().any(core_type_contains_hole),
        CoreType::Record { fields, .. } => fields
            .iter()
            .any(|field| core_type_contains_hole(&field.type_ref)),
        CoreType::RequirementMerge { operands } => operands.iter().any(core_type_contains_hole),
        CoreType::TypeFunction { body, .. } => core_type_contains_hole(body),
        CoreType::TypeFunctionParameter { .. } => false,
    }
}

/// The type argument of a standard sum constructor such as `Right`, whose
/// runtime function takes only the payload type. TypeScript would infer it from
/// the whole expected union, so `Right (f x)` at `Either<A, Int>` would get
/// `A | number`. A literal or a name has its own type and needs no argument.
fn sum_payload_type_arguments(
    signature: Option<&crate::CoreCallSignature>,
    arguments: &[TypeScriptExpr],
    imported_types: &TypeScriptTypeContext,
) -> Lowered<Vec<super::TypeScriptType>> {
    let (Some(signature), [payload]) = (signature, arguments) else {
        return Ok(Vec::new());
    };
    if matches!(
        payload,
        TypeScriptExpr::Undefined
            | TypeScriptExpr::Bigint { .. }
            | TypeScriptExpr::Number { .. }
            | TypeScriptExpr::String { .. }
            | TypeScriptExpr::Boolean { .. }
            | TypeScriptExpr::Identifier { .. }
            | TypeScriptExpr::RuntimeReference { .. }
    ) {
        return Ok(Vec::new());
    }
    let payload = signature.type_parameters.iter().position(|parameter| {
        matches!(signature.parameters.as_slice(), [CoreType::Named { name, arguments }]
            if arguments.is_empty() && *name == parameter.name)
    });
    let instantiated = ordinary_call_type_arguments(Some(signature), imported_types)?;
    Ok(payload
        .and_then(|index| instantiated.into_iter().nth(index))
        .into_iter()
        .collect())
}
