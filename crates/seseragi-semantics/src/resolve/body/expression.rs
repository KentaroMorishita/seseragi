use super::Resolver;
use crate::{ScopeId, ScopeKind, SymbolNamespace};
use seseragi_syntax::{
    SurfaceBlockItem, SurfaceComprehensionClause, SurfaceDoItem, SurfaceExpr, SurfaceRecordItem,
    SurfaceTemplatePart,
};

use super::declarations::resolve_type_ref;
use super::pattern::resolve_pattern;

pub(super) fn resolve_expression(
    resolver: &mut Resolver,
    scope: ScopeId,
    expression: &SurfaceExpr,
) {
    match expression {
        SurfaceExpr::Name {
            name,
            type_arguments,
            span,
        } => {
            let namespace = if is_operator_reference(name) {
                SymbolNamespace::Operator
            } else {
                SymbolNamespace::Value
            };
            resolver.reference(scope, namespace, name, *span, true);
            for argument in type_arguments.iter().flatten() {
                resolve_type_ref(resolver, scope, argument);
            }
        }
        SurfaceExpr::Member {
            receiver,
            field,
            field_span,
            type_arguments,
            span,
            ..
        } => {
            if let Some(qualified) = qualified_module_member(resolver, scope, expression) {
                let mut handled = false;
                if matches!(receiver.as_ref(), SurfaceExpr::Member { .. })
                    && !resolver.has_namespace_member(scope, SymbolNamespace::Value, &qualified)
                {
                    if let Some(qualified_owner) =
                        qualified_module_member(resolver, scope, receiver)
                    {
                        if resolver.is_namespace_nullary_constructor(scope, &qualified_owner) {
                            resolve_expression(resolver, scope, receiver);
                            handled = true;
                        } else if resolver.has_namespace_member(
                            scope,
                            SymbolNamespace::Trait,
                            &qualified_owner,
                        ) {
                            if let Some(trait_id) = resolver.reference(
                                scope,
                                SymbolNamespace::Trait,
                                &qualified_owner,
                                receiver.span(),
                                false,
                            ) {
                                resolver.resolve_qualified_trait_method(
                                    trait_id,
                                    &qualified_owner,
                                    receiver.span(),
                                    false,
                                    field,
                                    *field_span,
                                    *span,
                                );
                                handled = true;
                            }
                        } else if resolver.has_namespace_member(
                            scope,
                            SymbolNamespace::Type,
                            &qualified_owner,
                        ) {
                            resolver.reference(
                                scope,
                                SymbolNamespace::Type,
                                &qualified_owner,
                                receiver.span(),
                                true,
                            );
                            handled = true;
                        }
                    }
                }
                if !handled {
                    resolver.reference(scope, SymbolNamespace::Value, &qualified, *span, true);
                }
            } else if let SurfaceExpr::Name {
                name,
                type_arguments: None,
                span: receiver_span,
            } = receiver.as_ref()
            {
                if resolver.resolve_js_member(scope, name, field, *span) {
                    // `Js.nullableToMaybe` names a Prelude function (spec 7.8).
                } else if let Some(trait_id) = resolver.resolve_direct_trait(scope, name) {
                    resolver.resolve_qualified_trait_method(
                        trait_id,
                        name,
                        *receiver_span,
                        true,
                        field,
                        *field_span,
                        *span,
                    );
                } else if resolver
                    .resolve_direct_type(scope, name, *receiver_span)
                    .is_none()
                {
                    resolve_expression(resolver, scope, receiver);
                }
            } else {
                resolve_expression(resolver, scope, receiver);
            }
            for argument in type_arguments.iter().flatten() {
                resolve_type_ref(resolver, scope, argument);
            }
        }
        SurfaceExpr::Index {
            receiver: function,
            index: argument,
            ..
        } => {
            resolve_expression(resolver, scope, function);
            resolve_expression(resolver, scope, argument);
        }
        SurfaceExpr::Application {
            function, argument, ..
        } => {
            let (callee, head) = match function.as_ref() {
                SurfaceExpr::Application {
                    function, argument, ..
                } => (Some(function.as_ref()), argument.as_ref()),
                head => (None, head),
            };
            let record_body = is_construction_record_body(argument);
            let construction = match head {
                SurfaceExpr::Member {
                    field,
                    type_arguments,
                    span,
                    ..
                } if field.chars().next().is_some_and(char::is_uppercase) && record_body => {
                    qualified_module_member(resolver, scope, head)
                        .filter(|name| {
                            resolver.namespace_construction_namespace(name) == SymbolNamespace::Type
                        })
                        .map(|name| (name, type_arguments, *span))
                }
                _ => None,
            };
            if let Some((name, type_arguments, span)) = construction {
                if let Some(callee) = callee {
                    resolve_expression(resolver, scope, callee);
                }
                resolver.reference(scope, SymbolNamespace::Type, &name, span, true);
                for argument in type_arguments.iter().flatten() {
                    resolve_type_ref(resolver, scope, argument);
                }
            } else {
                resolve_expression(resolver, scope, function);
            }
            resolve_expression(resolver, scope, argument);
        }
        SurfaceExpr::Prefix { operand, .. } => resolve_expression(resolver, scope, operand),
        SurfaceExpr::Assignment { target, value, .. } => {
            resolve_expression(resolver, scope, target);
            resolve_expression(resolver, scope, value);
        }
        SurfaceExpr::Lambda {
            parameter,
            body,
            span,
        } => {
            let lambda_scope = resolver.new_scope(scope, ScopeKind::Lambda, *span);
            if let Some(type_ref) = &parameter.type_ref {
                resolve_type_ref(resolver, lambda_scope, type_ref);
            }
            if parameter.name != "_" {
                resolver.register(
                    lambda_scope,
                    SymbolNamespace::Value,
                    crate::SymbolKind::Parameter,
                    &parameter.name,
                    None,
                    parameter.name_span,
                );
            }
            resolve_expression(resolver, lambda_scope, body);
        }
        SurfaceExpr::EffectfulFor {
            pattern,
            source,
            body,
            span,
        } => {
            resolve_expression(resolver, scope, source);
            let loop_scope = resolver.new_scope(scope, ScopeKind::Comprehension, *span);
            resolve_pattern(resolver, loop_scope, pattern);
            resolve_expression(resolver, loop_scope, body);
        }
        SurfaceExpr::Tuple { elements, .. }
        | SurfaceExpr::Array { elements, .. }
        | SurfaceExpr::List { elements, .. } => {
            for element in elements {
                resolve_expression(resolver, scope, element);
            }
        }
        SurfaceExpr::Record { items, .. } => {
            for item in items {
                if let SurfaceRecordItem::Field {
                    name_span,
                    value,
                    span,
                    ..
                } = item
                {
                    resolver.note_field(*name_span, value.span(), *span);
                }
                resolve_expression(resolver, scope, item.value());
            }
        }
        SurfaceExpr::Struct {
            name,
            name_span,
            type_arguments,
            items,
            ..
        } => {
            resolver.struct_reference(scope, name, *name_span);
            for argument in type_arguments.iter().flatten() {
                resolve_type_ref(resolver, scope, argument);
            }
            for item in items {
                if let SurfaceRecordItem::Field {
                    name_span,
                    value,
                    span,
                    ..
                } = item
                {
                    resolver.note_field(*name_span, value.span(), *span);
                }
                resolve_expression(resolver, scope, item.value());
            }
        }
        SurfaceExpr::Template { parts, .. } => {
            for part in parts {
                if let SurfaceTemplatePart::Interpolation { value, .. } = part {
                    resolve_expression(resolver, scope, value);
                }
            }
        }
        SurfaceExpr::ArrayComprehension {
            element,
            clauses,
            span: comprehension_span,
        }
        | SurfaceExpr::ListComprehension {
            element,
            clauses,
            span: comprehension_span,
        } => {
            let first_clause_start = clauses.first().map(|clause| match clause {
                SurfaceComprehensionClause::Generator { span, .. }
                | SurfaceComprehensionClause::Guard { span, .. } => span.start,
            });
            let mut clause_scope = scope;
            for clause in clauses {
                match clause {
                    SurfaceComprehensionClause::Generator {
                        pattern,
                        source,
                        span: _,
                    } => {
                        resolve_expression(resolver, clause_scope, source);
                        clause_scope = resolver.new_scope(
                            clause_scope,
                            ScopeKind::Comprehension,
                            *comprehension_span,
                        );
                        let source_span = source.span();
                        let exclude_start = first_clause_start
                            .map_or(source_span.start, |start| start.min(source_span.start));
                        resolver.exclude_from_scope(
                            clause_scope,
                            seseragi_syntax::ByteSpan {
                                start: exclude_start,
                                end: source_span.end,
                            },
                        );
                        resolve_pattern(resolver, clause_scope, pattern);
                    }
                    SurfaceComprehensionClause::Guard { condition, .. } => {
                        resolve_expression(resolver, clause_scope, condition);
                    }
                }
            }
            if clauses.is_empty() {
                clause_scope =
                    resolver.new_scope(scope, ScopeKind::Comprehension, *comprehension_span);
            }
            resolve_expression(resolver, clause_scope, element);
        }
        SurfaceExpr::Binary {
            operator,
            operator_span,
            left,
            right,
            ..
        } => {
            resolve_expression(resolver, scope, left);
            resolver.reference(
                scope,
                SymbolNamespace::Operator,
                operator,
                *operator_span,
                false,
            );
            resolve_expression(resolver, scope, right);
        }
        SurfaceExpr::InfixChain { first, steps, .. } => {
            // Normal project resolution associates these chains before this
            // walk. Keep the raw form lossless for recovery callers and make
            // sure it can never bypass operator-namespace resolution.
            resolve_expression(resolver, scope, first);
            for step in steps {
                resolver.reference(
                    scope,
                    SymbolNamespace::Operator,
                    &step.operator,
                    step.operator_span,
                    true,
                );
                resolve_expression(resolver, scope, &step.operand);
            }
        }
        SurfaceExpr::If {
            condition,
            then_branch,
            else_branch,
            ..
        } => {
            resolve_expression(resolver, scope, condition);
            resolve_expression(resolver, scope, then_branch);
            resolve_expression(resolver, scope, else_branch);
        }
        SurfaceExpr::Match {
            scrutinee, arms, ..
        } => {
            resolve_expression(resolver, scope, scrutinee);
            for arm in arms {
                let arm_scope = resolver.new_scope(scope, ScopeKind::MatchArm, arm.span);
                resolve_pattern(resolver, arm_scope, &arm.pattern);
                if let Some(guard) = &arm.guard {
                    resolve_expression(resolver, arm_scope, guard);
                }
                resolve_expression(resolver, arm_scope, &arm.body);
            }
        }
        SurfaceExpr::Block {
            items,
            result,
            span,
        } => {
            let mut block_scope = resolver.new_scope(scope, ScopeKind::Block, *span);
            let mut active_rec_group = None;
            for item in items {
                match item {
                    SurfaceBlockItem::Let {
                        pattern,
                        type_ref,
                        value,
                        ..
                    } => {
                        if let Some(type_ref) = type_ref {
                            resolve_type_ref(resolver, block_scope, type_ref);
                        }
                        resolve_expression(resolver, block_scope, value);
                        resolve_pattern(resolver, block_scope, pattern);
                    }
                    function @ SurfaceBlockItem::Function {
                        name,
                        name_span,
                        rec_group,
                        ..
                    } => {
                        if let Some(group) = rec_group {
                            if active_rec_group != Some(*group) {
                                block_scope = resolver.new_scope(
                                    block_scope,
                                    ScopeKind::Block,
                                    seseragi_syntax::ByteSpan {
                                        start: group.start,
                                        end: span.end,
                                    },
                                );
                                for member in items {
                                    if let SurfaceBlockItem::Function {
                                        name,
                                        name_span,
                                        rec_group: member_group,
                                        ..
                                    } = member
                                    {
                                        if member_group == rec_group {
                                            resolver.register(
                                                block_scope,
                                                SymbolNamespace::Value,
                                                crate::SymbolKind::Function,
                                                name,
                                                None,
                                                *name_span,
                                            );
                                        }
                                    }
                                }
                                active_rec_group = Some(*group);
                            }
                        } else {
                            active_rec_group = None;
                            if items.iter().any(|item| {
                                matches!(
                                    item,
                                    SurfaceBlockItem::Function {
                                        effect: Some(_),
                                        ..
                                    } | SurfaceBlockItem::Function {
                                        rec_group: Some(_),
                                        ..
                                    }
                                )
                            }) {
                                block_scope = resolver.new_scope(
                                    block_scope,
                                    ScopeKind::Block,
                                    seseragi_syntax::ByteSpan {
                                        start: name_span.start,
                                        end: span.end,
                                    },
                                );
                            }
                            resolver.register(
                                block_scope,
                                SymbolNamespace::Value,
                                crate::SymbolKind::Function,
                                name,
                                None,
                                *name_span,
                            );
                        }
                        super::declarations::resolve_local_function(
                            resolver,
                            block_scope,
                            function,
                        );
                    }
                }
            }
            resolve_expression(resolver, block_scope, result);
        }
        SurfaceExpr::Do {
            items,
            result,
            span,
        } => {
            let block_scope = resolver.new_scope(scope, ScopeKind::DoBlock, *span);
            for item in items {
                resolve_do_item(resolver, block_scope, item);
            }
            if let Some(result) = result {
                resolve_expression(resolver, block_scope, result);
            }
        }
        SurfaceExpr::Grouped { value, .. } => resolve_expression(resolver, scope, value),
        SurfaceExpr::Unit { .. }
        | SurfaceExpr::Integer { .. }
        | SurfaceExpr::Float { .. }
        | SurfaceExpr::String { .. }
        | SurfaceExpr::Char { .. }
        | SurfaceExpr::Boolean { .. }
        | SurfaceExpr::Error { .. } => {}
    }
}

fn is_construction_record_body(expression: &SurfaceExpr) -> bool {
    match expression {
        SurfaceExpr::Record { .. } => true,
        SurfaceExpr::Block { items, result, .. } => {
            items.is_empty()
                && matches!(
                    result.as_ref(),
                    SurfaceExpr::Name {
                        type_arguments: None,
                        ..
                    }
                )
        }
        SurfaceExpr::Member { receiver, .. } | SurfaceExpr::Index { receiver, .. } => {
            is_construction_record_body(receiver)
        }
        _ => false,
    }
}

fn qualified_module_member(
    resolver: &Resolver,
    scope: ScopeId,
    expression: &SurfaceExpr,
) -> Option<String> {
    let mut fields = Vec::new();
    let mut current = expression;
    loop {
        match current {
            SurfaceExpr::Member {
                receiver, field, ..
            } => {
                fields.push(field.as_str());
                current = receiver;
            }
            SurfaceExpr::Name { name, .. } if resolver.is_module_binding(scope, name) => {
                fields.push(name.as_str());
                fields.reverse();
                return Some(fields.join("."));
            }
            _ => return None,
        }
    }
}

fn is_operator_reference(name: &str) -> bool {
    !name.is_empty()
        && name.chars().all(|character| {
            matches!(
                character,
                '!' | '$'
                    | '%'
                    | '&'
                    | '*'
                    | '+'
                    | '-'
                    | '.'
                    | '/'
                    | ':'
                    | '<'
                    | '='
                    | '>'
                    | '?'
                    | '@'
                    | '^'
                    | '|'
                    | '~'
            )
        })
}

fn resolve_do_item(resolver: &mut Resolver, scope: ScopeId, item: &SurfaceDoItem) {
    match item {
        SurfaceDoItem::Bind { pattern, value, .. } => {
            resolve_expression(resolver, scope, value);
            resolve_pattern(resolver, scope, pattern);
        }
        SurfaceDoItem::Let {
            pattern,
            type_ref,
            value,
            ..
        } => {
            if let Some(type_ref) = type_ref {
                resolve_type_ref(resolver, scope, type_ref);
            }
            resolve_expression(resolver, scope, value);
            resolve_pattern(resolver, scope, pattern);
        }
        SurfaceDoItem::Expression { value, .. } => {
            resolve_expression(resolver, scope, value);
        }
    }
}
