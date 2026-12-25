use crate::{
    CoreComprehensionClause, CoreExpr, CorePattern, CoreStatement, CoreTemplatePart, CoreType,
};
use seseragi_semantics::ExternalTypeBinding;

use super::super::expr::needs_ordinary_call_annotation;
use super::super::TypeScriptTypeImport;
use super::collect_type_imports;

/// Top-level bindings have an explicit annotation even when a list expression
/// would otherwise infer its result from the runtime constructor.
pub(super) fn collect_binding_type_imports(
    expr: &CoreExpr,
    bindings: &[ExternalTypeBinding],
    requirements: &mut Vec<String>,
    imports: &mut Vec<TypeScriptTypeImport>,
) {
    match expr {
        CoreExpr::List { type_ref, .. } | CoreExpr::ListComprehension { type_ref, .. } => {
            collect_type_imports(type_ref, bindings, requirements, imports);
        }
        CoreExpr::Sequence { result, .. } => {
            collect_binding_type_imports(result, bindings, requirements, imports);
        }
        _ => {}
    }
}

pub(super) fn collect_expr_type_imports(
    expr: &CoreExpr,
    bindings: &[ExternalTypeBinding],
    requirements: &mut Vec<String>,
    imports: &mut Vec<TypeScriptTypeImport>,
) {
    if let CoreExpr::Call {
        callee_signature: Some(signature),
        ..
    }
    | CoreExpr::EffectInvoke {
        callee_signature: Some(signature),
        ..
    } = expr
    {
        for argument in &signature.instantiated_type_arguments {
            collect_type_imports(argument, bindings, requirements, imports);
        }
    }
    if let CoreExpr::Call {
        callee_signature: Some(signature),
        evidence,
        deferred_evidence_parameters,
        ..
    } = expr
    {
        if !evidence.is_empty()
            && deferred_evidence_parameters.is_empty()
            && needs_ordinary_call_annotation(Some(signature))
        {
            // The checked callable annotation also names its argument types,
            // including types otherwise inferred from collection literals.
            for argument in &signature.argument_types {
                collect_type_imports(argument, bindings, requirements, imports);
            }
        }
    }
    match expr {
        CoreExpr::Unit { .. }
        | CoreExpr::Integer { .. }
        | CoreExpr::Float64 { .. }
        | CoreExpr::String { .. }
        | CoreExpr::Char { .. }
        | CoreExpr::Boolean { .. } => {}
        CoreExpr::Template { parts, .. } => {
            for part in parts {
                if let CoreTemplatePart::Interpolation { value, .. } = part {
                    collect_expr_type_imports(value, bindings, requirements, imports);
                }
            }
        }
        CoreExpr::Variable { type_ref, .. } => {
            collect_type_imports(type_ref, bindings, requirements, imports);
        }
        CoreExpr::Call {
            arguments,
            type_ref,
            ..
        } => {
            collect_type_imports(type_ref, bindings, requirements, imports);
            collect_exprs(arguments, bindings, requirements, imports);
        }
        CoreExpr::Lambda {
            parameter,
            body,
            type_ref,
            ..
        } => {
            collect_type_imports(&parameter.type_ref, bindings, requirements, imports);
            collect_type_imports(type_ref, bindings, requirements, imports);
            collect_expr_type_imports(body, bindings, requirements, imports);
        }
        CoreExpr::Tuple {
            elements, type_ref, ..
        }
        | CoreExpr::Array {
            elements, type_ref, ..
        } => {
            collect_type_imports(type_ref, bindings, requirements, imports);
            collect_exprs(elements, bindings, requirements, imports);
        }
        CoreExpr::FieldAccess {
            receiver, type_ref, ..
        }
        | CoreExpr::OptionalFieldAccess {
            receiver, type_ref, ..
        } => {
            collect_type_imports(type_ref, bindings, requirements, imports);
            collect_expr_type_imports(receiver, bindings, requirements, imports);
        }
        CoreExpr::Record {
            items, type_ref, ..
        } => {
            collect_type_imports(type_ref, bindings, requirements, imports);
            for item in items {
                collect_expr_type_imports(item.value(), bindings, requirements, imports);
            }
        }
        CoreExpr::List {
            elements, type_ref, ..
        } => {
            // Empty lists annotate the constructor's array argument with its element type.
            if let CoreType::Named { name, arguments } = type_ref {
                if elements.is_empty() && name == "List" && arguments.len() == 1 {
                    collect_type_imports(&arguments[0], bindings, requirements, imports);
                }
            }
            collect_exprs(elements, bindings, requirements, imports);
        }
        CoreExpr::ArrayComprehension {
            element,
            clauses,
            type_ref,
            ..
        } => {
            collect_type_imports(type_ref, bindings, requirements, imports);
            collect_expr_type_imports(element, bindings, requirements, imports);
            for clause in clauses {
                match clause {
                    CoreComprehensionClause::Generator {
                        pattern, source, ..
                    } => {
                        collect_pattern_type_imports(pattern, bindings, requirements, imports);
                        collect_expr_type_imports(source, bindings, requirements, imports);
                    }
                    CoreComprehensionClause::Guard { condition, .. } => {
                        collect_expr_type_imports(condition, bindings, requirements, imports);
                    }
                }
            }
        }
        CoreExpr::ListComprehension {
            element, clauses, ..
        } => {
            collect_expr_type_imports(element, bindings, requirements, imports);
            for clause in clauses {
                match clause {
                    CoreComprehensionClause::Generator {
                        pattern, source, ..
                    } => {
                        collect_pattern_type_imports(pattern, bindings, requirements, imports);
                        collect_expr_type_imports(source, bindings, requirements, imports);
                    }
                    CoreComprehensionClause::Guard { condition, .. } => {
                        collect_expr_type_imports(condition, bindings, requirements, imports);
                    }
                }
            }
        }
        CoreExpr::Binary {
            left,
            right,
            type_ref,
            ..
        } => {
            collect_type_imports(type_ref, bindings, requirements, imports);
            collect_expr_type_imports(left, bindings, requirements, imports);
            collect_expr_type_imports(right, bindings, requirements, imports);
        }
        CoreExpr::Unary {
            operand, type_ref, ..
        } => {
            collect_type_imports(type_ref, bindings, requirements, imports);
            collect_expr_type_imports(operand, bindings, requirements, imports);
        }
        CoreExpr::If {
            condition,
            then_branch,
            else_branch,
            type_ref,
            ..
        } => {
            collect_type_imports(type_ref, bindings, requirements, imports);
            collect_expr_type_imports(condition, bindings, requirements, imports);
            collect_expr_type_imports(then_branch, bindings, requirements, imports);
            collect_expr_type_imports(else_branch, bindings, requirements, imports);
        }
        CoreExpr::Decision {
            scrutinee,
            scrutinee_type,
            branches,
            type_ref,
            ..
        } => {
            collect_type_imports(scrutinee_type, bindings, requirements, imports);
            collect_type_imports(type_ref, bindings, requirements, imports);
            collect_expr_type_imports(scrutinee, bindings, requirements, imports);
            for branch in branches {
                for binding in &branch.bindings {
                    collect_type_imports(&binding.type_ref, bindings, requirements, imports);
                }
                if let Some(guard) = &branch.guard {
                    collect_expr_type_imports(guard, bindings, requirements, imports);
                }
                collect_expr_type_imports(&branch.value, bindings, requirements, imports);
            }
        }
        CoreExpr::EffectOperation {
            arguments, success, ..
        }
        | CoreExpr::EffectInvoke {
            arguments, success, ..
        } => {
            collect_type_imports(success, bindings, requirements, imports);
            collect_exprs(arguments, bindings, requirements, imports);
        }
        CoreExpr::Sequence {
            statements, result, ..
        } => {
            for statement in statements {
                let value = match statement {
                    CoreStatement::Effect { value, .. } => value,
                    CoreStatement::PureLet {
                        type_ref, value, ..
                    }
                    | CoreStatement::Bind {
                        type_ref, value, ..
                    } => {
                        collect_type_imports(type_ref, bindings, requirements, imports);
                        value
                    }
                    CoreStatement::LocalFunction {
                        return_type,
                        constraints,
                        parameters,
                        body,
                        ..
                    } => {
                        if let Some(return_type) = return_type {
                            collect_type_imports(return_type, bindings, requirements, imports);
                        }
                        for constraint in constraints {
                            for argument in &constraint.arguments {
                                collect_type_imports(argument, bindings, requirements, imports);
                            }
                        }
                        for parameter in parameters {
                            collect_type_imports(
                                &parameter.type_ref,
                                bindings,
                                requirements,
                                imports,
                            );
                        }
                        body
                    }
                };
                collect_expr_type_imports(value, bindings, requirements, imports);
            }
            collect_expr_type_imports(result, bindings, requirements, imports);
        }
        CoreExpr::MonadDo {
            statements,
            result,
            type_ref,
            ..
        } => {
            collect_type_imports(type_ref, bindings, requirements, imports);
            for statement in statements {
                let value = match statement {
                    crate::CoreMonadDoStatement::Expression { value } => value,
                    crate::CoreMonadDoStatement::PureLet {
                        type_ref, value, ..
                    }
                    | crate::CoreMonadDoStatement::Bind {
                        type_ref, value, ..
                    } => {
                        collect_type_imports(type_ref, bindings, requirements, imports);
                        value
                    }
                };
                collect_expr_type_imports(value, bindings, requirements, imports);
            }
            collect_expr_type_imports(result, bindings, requirements, imports);
        }
    }
}

fn collect_pattern_type_imports(
    pattern: &CorePattern,
    bindings: &[ExternalTypeBinding],
    requirements: &mut Vec<String>,
    imports: &mut Vec<TypeScriptTypeImport>,
) {
    match pattern {
        CorePattern::Integer { .. }
        | CorePattern::String { .. }
        | CorePattern::Char { .. }
        | CorePattern::Boolean { .. }
        | CorePattern::Wildcard { .. }
        | CorePattern::Invalid { .. } => {}
        CorePattern::Binding { type_ref, .. } => {
            collect_type_imports(type_ref, bindings, requirements, imports);
        }
        CorePattern::Constructor {
            argument, type_ref, ..
        } => {
            collect_type_imports(type_ref, bindings, requirements, imports);
            if let Some(argument) = argument {
                collect_pattern_type_imports(argument, bindings, requirements, imports);
            }
        }
        CorePattern::Tuple { elements, .. } => {
            for element in elements {
                collect_pattern_type_imports(element, bindings, requirements, imports);
            }
        }
        CorePattern::Array {
            elements,
            rest,
            type_ref,
            ..
        }
        | CorePattern::List {
            elements,
            rest,
            type_ref,
            ..
        } => {
            collect_type_imports(type_ref, bindings, requirements, imports);
            for element in elements {
                collect_pattern_type_imports(element, bindings, requirements, imports);
            }
            if let Some(rest) = rest {
                collect_pattern_type_imports(rest, bindings, requirements, imports);
            }
        }
        CorePattern::Record {
            fields, type_ref, ..
        } => {
            collect_type_imports(type_ref, bindings, requirements, imports);
            for field in fields {
                collect_pattern_type_imports(&field.pattern, bindings, requirements, imports);
            }
        }
    }
}

fn collect_exprs(
    expressions: &[CoreExpr],
    bindings: &[ExternalTypeBinding],
    requirements: &mut Vec<String>,
    imports: &mut Vec<TypeScriptTypeImport>,
) {
    for expression in expressions {
        collect_expr_type_imports(expression, bindings, requirements, imports);
    }
}
