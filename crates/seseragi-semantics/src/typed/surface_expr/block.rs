use std::collections::{BTreeMap, BTreeSet};

use crate::{
    SymbolId, SymbolKind, SymbolNamespace, TypedBlockStatement, TypedConstraint, TypedExpr,
    TypedType,
};
use seseragi_syntax::{ByteSpan, SurfaceBlockItem, SurfaceExpr, SurfaceParameter};

use super::pattern::type_pattern_binding;
use super::{type_surface_expression, PureExpressionContext, SurfaceExpressionAnalysis};
use crate::typed::effect_analysis::contracts::type_ref_span;
use crate::typed::functions::typed_parameters_from_surface;
use crate::typed::pure_issues::PureCallIssue;
use crate::typed::semantic_types::{
    semantic_values_are_compatible, SemanticTypeKey, SemanticValueType,
};
use crate::typed::type_ref::{
    application_argument_type_from_expr, inferred_type_from_expr, typed_type_contains_hole,
};

pub(super) fn type_block(
    items: &[SurfaceBlockItem],
    result: &SurfaceExpr,
    origin: ByteSpan,
    base_context: &PureExpressionContext<'_>,
) -> SurfaceExpressionAnalysis {
    type_block_with(
        items,
        result,
        origin,
        base_context,
        super::Reader::Let,
        type_surface_expression,
    )
}

pub(crate) fn type_block_with(
    items: &[SurfaceBlockItem],
    result: &SurfaceExpr,
    origin: ByteSpan,
    base_context: &PureExpressionContext<'_>,
    reader: super::Reader,
    mut type_body: impl FnMut(&SurfaceExpr, &PureExpressionContext<'_>) -> SurfaceExpressionAnalysis,
) -> SurfaceExpressionAnalysis {
    let mut locals = base_context.scoped_locals();
    let mut inferred_callables = base_context.scoped_callables();
    let mut extended_callables = BTreeSet::new();
    let mut statements = Vec::new();
    let mut merged = SurfaceExpressionAnalysis::valid_with_semantic_type(
        TypedExpr::Unit {
            type_ref: named_type("Unit"),
            origin,
        },
        SemanticTypeKey::Other,
    );

    let mut active_rec_group = None;
    let mut recursive_context = None;
    for item in items {
        if let SurfaceBlockItem::Function {
            rec_group: Some(group),
            ..
        } = item
        {
            if active_rec_group != Some(*group) {
                for member in items {
                    if let SurfaceBlockItem::Function {
                        name_span,
                        rec_group: Some(member_group),
                        parameters,
                        return_type,
                        effect,
                        ..
                    } = member
                    {
                        if member_group != group {
                            continue;
                        }
                        let mut result = base_context.semantic_value_from_type_ref(return_type);
                        if let Some(effect) = effect {
                            let type_ref = crate::typed::type_ref::effect_value_type(
                                &crate::typed::effect::typed_effect_from_surface(
                                    &Some(return_type.clone()),
                                    &effect.requirements,
                                    effect.failure.as_ref(),
                                    false,
                                    &merged.value,
                                    base_context.resolution,
                                ),
                            );
                            result = base_context.semantic_value_from_typed_type(&type_ref);
                        }
                        if let Some(symbol) =
                            base_context.declaration_symbol(*name_span, SymbolKind::Function)
                        {
                            locals.insert(symbol, function_type(parameters, result, base_context));
                        }
                    }
                }
                // Every member's signature must already list the constraints
                // it inherits, since members call each other before their
                // own declaration is checked.
                for member in items {
                    if let SurfaceBlockItem::Function {
                        name_span,
                        rec_group: Some(member_group),
                        constraints,
                        ..
                    } = member
                    {
                        if member_group == group {
                            inherit_enclosing_constraints(
                                base_context,
                                &mut inferred_callables,
                                &mut extended_callables,
                                *name_span,
                                constraints,
                            );
                        }
                    }
                }
                let members: BTreeMap<_, _> = items
                    .iter()
                    .filter_map(|member| {
                        let SurfaceBlockItem::Function {
                            name_span,
                            rec_group: Some(member_group),
                            ..
                        } = member
                        else {
                            return None;
                        };
                        if member_group != group {
                            return None;
                        }
                        let symbol =
                            base_context.declaration_symbol(*name_span, SymbolKind::Function)?;
                        Some((
                            symbol,
                            base_context
                                .with_scope(&mut locals, &inferred_callables)
                                .callable_value(symbol)?,
                        ))
                    })
                    .collect();
                recursive_context = members
                    .keys()
                    .next()
                    .copied()
                    .map(|first| super::recursion::RecursiveContext::new(members, first));
                active_rec_group = Some(*group);
            }
        }

        match item {
            SurfaceBlockItem::Let {
                pattern,
                type_ref,
                value,
                span,
            } => {
                let context = base_context.with_scope(&mut locals, &inferred_callables);
                let binding = type_pattern_binding(
                    pattern,
                    type_ref.as_ref(),
                    value,
                    &context,
                    reader,
                    &mut type_body,
                );
                merged.pure_call_issue = merged.pure_call_issue.take().or(binding.mismatch);
                if binding.pattern.is_refutable() {
                    merged.pure_call_issue = merged.pure_call_issue.take().or(Some(
                        PureCallIssue::RefutableBindingPattern {
                            pattern: pattern.span(),
                            surface: "block let",
                        },
                    ));
                }
                for (symbol, callable) in binding
                    .inferred_callable
                    .iter()
                    .chain(&binding.component_callables)
                {
                    inferred_callables.insert(*symbol, callable.clone());
                }
                locals.extend(binding.pattern.locals.clone());
                statements.push(TypedBlockStatement::Let {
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
                    type_parameters: binding
                        .pattern
                        .locals
                        .keys()
                        .next()
                        .filter(|_| binding.pattern.locals.len() == 1)
                        .and_then(|symbol| {
                            inferred_callables
                                .get(symbol)
                                .or_else(|| context.callable(*symbol))
                        })
                        .map(|signature| signature.type_parameters.clone())
                        .filter(|_| binding.component_type_parameters.is_empty())
                        .unwrap_or_else(|| binding.component_type_parameters.clone()),
                    pattern: binding.pattern.typed,
                    value: binding.expression.value.clone(),
                    origin: *span,
                });
                merged.match_issues.extend(binding.pattern.issues);
                merged.merge_issues_from(binding.expression);
            }
            SurfaceBlockItem::Function {
                rec_group,
                name,
                name_span,
                type_parameters,
                parameters,
                return_type,
                effect,
                constraints,
                value,
                span,
            } => {
                let typed_parameters =
                    typed_parameters_from_surface(parameters, base_context.resolution);
                let declaration =
                    effect
                        .as_ref()
                        .map(|effect| seseragi_syntax::SurfaceDecl::EffectFn {
                            visibility: seseragi_syntax::Visibility::Private,
                            name: name.clone(),
                            name_span: *name_span,
                            type_parameters: type_parameters.clone(),
                            parameters: parameters.clone(),
                            inferred_contract: effect.inferred,
                            return_type: (!effect.inferred).then(|| return_type.clone()),
                            requirements: effect.requirements.clone(),
                            failure: effect.failure.clone(),
                            constraints: constraints.clone(),
                            body: Some(value.clone()),
                            span: *span,
                        });
                let mut expected = base_context.semantic_value_from_type_ref(return_type);
                if let Some(effect) = effect {
                    expected = crate::typed::effect::declared_effect_value(
                        &Some(return_type.clone()),
                        &effect.requirements,
                        effect.failure.as_ref(),
                        false,
                        base_context.resolution,
                    )
                    .unwrap_or(expected);
                }
                let local_function_type = function_type(parameters, expected.clone(), base_context);
                let mut function_locals = locals.clone();
                if let Some(symbol) =
                    base_context.declaration_symbol(*name_span, SymbolKind::Function)
                {
                    function_locals.insert(symbol, local_function_type.clone());
                    locals.insert(symbol, local_function_type);
                }
                let mut parameter_locals = base_context.parameter_locals(&typed_parameters);
                // As for a top-level function, the written type decides whether
                // a parameter has a builtin type or a type parameter's.
                for parameter in parameters {
                    if let Some(local) = base_context
                        .declaration_symbol(parameter.name_span, SymbolKind::Parameter)
                        .and_then(|symbol| parameter_locals.get_mut(&symbol))
                    {
                        local.key = base_context
                            .semantic_value_from_type_ref(&parameter.type_ref)
                            .key;
                    }
                }
                function_locals.extend(parameter_locals);
                let (scoped_evidence, inherited) = inherit_enclosing_constraints(
                    base_context,
                    &mut inferred_callables,
                    &mut extended_callables,
                    *name_span,
                    constraints,
                );
                let mut context = base_context
                    .with_scope(&mut function_locals, &inferred_callables)
                    .with_expected(Some(expected.clone()));
                if rec_group.is_some() {
                    if let (Some(group), Some(symbol)) = (
                        &recursive_context,
                        base_context.declaration_symbol(*name_span, SymbolKind::Function),
                    ) {
                        context.recursive_groups.push(group.for_member(symbol));
                    }
                }
                if !constraints.is_empty() {
                    context = context.with_evidence_parameters(scoped_evidence);
                }
                if !context.resolution.primitive_named_parameters().is_empty() {
                    // The type parameters of this function are in scope too.
                    context = context.with_lexical_scope(value.span());
                }
                let analysis = if let Some(declaration) = &declaration {
                    let body = crate::typed::effect_body::analyze_effect_body_in_context(
                        value,
                        &context,
                        base_context.resolution,
                    );
                    let typed_body = body.value.clone();
                    let issues = crate::typed::effect_analysis::validate_effect_function(
                        declaration,
                        &[],
                        base_context.resolution,
                        body,
                    );
                    let mut analysis = SurfaceExpressionAnalysis::valid(typed_body);
                    if let Some(issue) = issues.into_iter().next() {
                        analysis.pure_call_issue = Some(PureCallIssue::LocalEffect {
                            issue: Box::new(issue),
                            function: *span,
                        });
                    }
                    if let Some(effect) = effect.as_ref().filter(|effect| effect.inferred) {
                        let contract = crate::typed::effect::typed_effect_from_surface(
                            &None,
                            &effect.requirements,
                            effect.failure.as_ref(),
                            true,
                            &analysis.value,
                            base_context.resolution,
                        );
                        expected = base_context.semantic_value_from_typed_type(
                            &crate::typed::type_ref::effect_value_type(&contract),
                        );
                    }
                    if let Some(symbol) =
                        base_context.declaration_symbol(*name_span, SymbolKind::Function)
                    {
                        locals.insert(
                            symbol,
                            function_type(parameters, expected.clone(), base_context),
                        );
                    }
                    analysis
                } else {
                    let mut analysis = type_surface_expression(value, &context);
                    crate::typed::record_expected_source(
                        &mut analysis,
                        value,
                        crate::typed::TypeSource::Annotation(type_ref_span(return_type)),
                    );
                    analysis
                };
                let actual = SemanticValueType {
                    type_ref: inferred_type_from_expr(&analysis.value),
                    key: analysis.semantic_type.clone(),
                };
                if effect.is_none()
                    && !typed_type_contains_hole(&expected.type_ref)
                    && !typed_type_contains_hole(&actual.type_ref)
                    && !semantic_values_are_compatible(&expected, &actual)
                {
                    merged.pure_call_issue = merged.pure_call_issue.take().or(Some(
                        PureCallIssue::LocalFunctionBodyTypeMismatch {
                            annotation: type_ref_span(return_type),
                            explained: crate::typed::ExplainedTypes::new(&expected, &actual),
                            body: value.span(),
                            expected: expected.type_ref.clone(),
                            actual: actual.type_ref,
                        },
                    ));
                }
                let is_self_recursive = base_context
                    .declaration_symbol(*name_span, SymbolKind::Function)
                    .is_some_and(|symbol| {
                        base_context
                            .resolution
                            .resolved()
                            .references_within(value.span())
                            .any(|reference| reference.target == Some(symbol))
                    });
                let retain_return_type = rec_group.is_some()
                    || (effect.is_none()
                        && type_parameters
                            .iter()
                            .all(|parameter| !parameter.is_constructor())
                        && !typed_type_contains_hole(&expected.type_ref)
                        && (is_self_recursive
                            || typed_result_has_optional_record_field(&expected.type_ref)));
                statements.push(TypedBlockStatement::Function {
                    rec_group: *rec_group,
                    return_type: retain_return_type.then(|| expected.type_ref.clone()),
                    effect: effect.as_ref().and_then(|_| {
                        crate::typed::type_ref::effect_from_value_type(&expected.type_ref)
                    }),
                    name: name.clone(),
                    type_parameters: type_parameters.clone(),
                    constraints: constraints
                        .iter()
                        .map(|constraint| TypedConstraint {
                            name: constraint.name.clone(),
                            arguments: constraint
                                .arguments
                                .iter()
                                .map(|argument| {
                                    base_context.semantic_value_from_type_ref(argument).type_ref
                                })
                                .collect(),
                        })
                        .chain(inherited.iter().map(|(constraint, _)| constraint.clone()))
                        .collect(),
                    constraint_identities: constraints
                        .iter()
                        .map(|constraint| {
                            base_context
                                .resolution
                                .target(constraint.name_span, SymbolNamespace::Trait)
                                .and_then(|target| base_context.resolution.symbol(target))
                                .and_then(|symbol| symbol.canonical.clone())
                        })
                        .chain(inherited.iter().map(|(_, identity)| Some(identity.clone())))
                        .collect(),
                    parameters: typed_parameters,
                    body: analysis.value.clone(),
                    origin: *span,
                });
                merged.merge_issues_from(analysis);
            }
        }
    }

    let result_analysis = type_body(
        result,
        &base_context
            .with_scope(&mut locals, &inferred_callables)
            .with_result_expected(base_context),
    );
    let type_ref = application_argument_type_from_expr(&result_analysis.value);
    let semantic_type = result_analysis.semantic_type.clone();
    let result_value = result_analysis.value.clone();
    merged.merge_issues_from(result_analysis);
    // A recursive group shares one lexical environment. Other declarations get
    // subsequent scopes so later shadowing cannot change already-bound closures.
    let isolate_declarations = items.iter().any(|item| {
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
    });
    merged.value = if isolate_declarations {
        let mut groups: Vec<Vec<TypedBlockStatement>> = Vec::new();
        let mut previous_group = None;
        for statement in statements {
            let group = match &statement {
                TypedBlockStatement::Function { rec_group, .. } => *rec_group,
                _ => None,
            };
            if group.is_some() && previous_group == group {
                groups.last_mut().unwrap().push(statement);
            } else {
                groups.push(vec![statement]);
            }
            previous_group = group;
        }
        groups
            .into_iter()
            .rev()
            .fold(result_value, |result, statements| TypedExpr::Block {
                statements,
                result: Box::new(result),
                type_ref: type_ref.clone(),
                origin,
            })
    } else {
        TypedExpr::Block {
            statements,
            result: Box::new(result_value),
            type_ref,
            origin,
        }
    };
    merged.semantic_type = semantic_type;
    merged
}

fn function_type(
    parameters: &[SurfaceParameter],
    result: SemanticValueType,
    context: &PureExpressionContext<'_>,
) -> SemanticValueType {
    if parameters.is_empty() {
        return SemanticValueType::function(
            crate::typed::resolution::canonical_unit_value_type(),
            result,
        );
    }
    parameters.iter().rev().fold(result, |result, parameter| {
        SemanticValueType::function(
            context.semantic_value_from_type_ref(&parameter.type_ref),
            result,
        )
    })
}

fn named_type(name: &str) -> TypedType {
    TypedType::Named {
        name: name.to_owned(),
        arguments: Vec::new(),
    }
}

/// The evidence a local function's body sees, and the enclosing constraints
/// it inherits.
///
/// A local function without its own `where` sees the enclosing evidence
/// unchanged. One with its own `where` gets its own dictionary parameters, so
/// the enclosing constraints it does not restate are added after its own (see
/// `inherited_call_evidence`). The first call for a function also records the
/// extended signature, so that callers, including the other members of a
/// `rec` group, pass the enclosing dictionaries.
fn inherit_enclosing_constraints(
    base_context: &PureExpressionContext<'_>,
    inferred_callables: &mut super::scope::ScopedCallables,
    extended_callables: &mut BTreeSet<SymbolId>,
    name_span: ByteSpan,
    constraints: &[seseragi_syntax::SurfaceConstraint],
) -> (
    Vec<crate::typed::ScopedCallEvidence>,
    Vec<(TypedConstraint, String)>,
) {
    let mut scoped_evidence =
        crate::typed::scoped_call_evidence(constraints, base_context.resolution);
    if constraints.is_empty() {
        return (scoped_evidence, Vec::new());
    }
    let (evidence, inherited) = crate::typed::inherited_call_evidence(
        &base_context.evidence_parameters,
        &scoped_evidence,
        constraints.len(),
    );
    scoped_evidence.extend(evidence);
    if inherited.is_empty() {
        return (scoped_evidence, inherited);
    }
    if let Some(symbol) = base_context.declaration_symbol(name_span, SymbolKind::Function) {
        if extended_callables.insert(symbol) {
            if let Some(mut callable) = inferred_callables
                .get(&symbol)
                .or_else(|| base_context.callable(symbol))
                .cloned()
            {
                for (constraint, identity) in &inherited {
                    callable.constraints.push(constraint.clone());
                    callable.constraint_identities.push(Some(identity.clone()));
                }
                inferred_callables.insert(symbol, callable);
            }
        }
    }
    (scoped_evidence, inherited)
}

pub(crate) fn typed_result_has_optional_record_field(ty: &crate::TypedType) -> bool {
    match ty {
        crate::TypedType::Function { result, .. } => typed_result_has_optional_record_field(result),
        crate::TypedType::Record { fields, .. } => {
            fields.iter().any(|field| field.optional)
                || fields
                    .iter()
                    .any(|field| typed_result_has_optional_record_field(&field.type_ref))
        }
        crate::TypedType::Tuple { elements } => {
            elements.iter().any(typed_result_has_optional_record_field)
        }
        crate::TypedType::Named { arguments, .. }
        | crate::TypedType::ExternalNamed { arguments, .. } => {
            arguments.iter().any(typed_result_has_optional_record_field)
        }
        _ => false,
    }
}
