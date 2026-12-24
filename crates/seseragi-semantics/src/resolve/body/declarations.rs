use super::{expression, Resolver};
use crate::{ScopeKind, SymbolKind, SymbolNamespace};
use seseragi_syntax::{
    ModuleInterface, SurfaceBlockItem, SurfaceConstraint, SurfaceDecl, SurfaceImplMember,
    SurfaceMethod, SurfaceModule,
};
use std::collections::BTreeMap;

mod types;

pub(super) use types::resolve_type_ref;
use types::{
    declaration_scope, register_parameters, register_type_parameters, report_repeated_names,
    resolve_requirements,
};

pub(super) fn register_module_declarations(resolver: &mut Resolver, declarations: &[SurfaceDecl]) {
    for declaration in declarations {
        match declaration {
            SurfaceDecl::Let { pattern, .. } => {
                super::pattern::register_module_pattern(resolver, pattern);
            }
            SurfaceDecl::Fn {
                name, name_span, ..
            } => {
                resolver.register_module(
                    SymbolNamespace::Value,
                    SymbolKind::Function,
                    name,
                    *name_span,
                );
            }
            SurfaceDecl::EffectFn {
                name, name_span, ..
            } => {
                resolver.register_module(
                    SymbolNamespace::Value,
                    SymbolKind::EffectFunction,
                    name,
                    *name_span,
                );
            }
            SurfaceDecl::Type {
                name,
                name_span,
                variants,
                ..
            } => {
                resolver.register_module(SymbolNamespace::Type, SymbolKind::Type, name, *name_span);
                for variant in variants {
                    let id = resolver.register_module(
                        SymbolNamespace::Value,
                        SymbolKind::Constructor,
                        &variant.name,
                        variant.name_span,
                    );
                    if variant.payload.is_none() {
                        resolver.register_nullary_constructor(id);
                    }
                }
            }
            SurfaceDecl::Newtype {
                name, name_span, ..
            } => {
                resolver.register_module(SymbolNamespace::Type, SymbolKind::Type, name, *name_span);
                resolver.register_module(
                    SymbolNamespace::Value,
                    SymbolKind::Constructor,
                    name,
                    *name_span,
                );
            }
            SurfaceDecl::Alias {
                name, name_span, ..
            } => {
                resolver.register_module(SymbolNamespace::Type, SymbolKind::Type, name, *name_span);
            }
            SurfaceDecl::Struct {
                name, name_span, ..
            } => {
                let id = resolver.register_module(
                    SymbolNamespace::Type,
                    SymbolKind::Type,
                    name,
                    *name_span,
                );
                resolver.register_struct(id);
            }
            SurfaceDecl::Trait {
                name,
                name_span,
                methods,
                ..
            } => {
                let trait_id = resolver.register_module(
                    SymbolNamespace::Trait,
                    SymbolKind::Trait,
                    name,
                    *name_span,
                );
                report_repeated_names(
                    resolver,
                    methods
                        .iter()
                        .map(|method| (method.name.as_str(), method.name_span)),
                );
                for method in methods {
                    resolver.register_trait_method(trait_id, name, &method.name, method.name_span);
                }
            }
            SurfaceDecl::Operator {
                spelling,
                spelling_span,
                ..
            } => {
                resolver.register_module(
                    SymbolNamespace::Operator,
                    SymbolKind::Operator,
                    spelling,
                    *spelling_span,
                );
            }
            SurfaceDecl::Impl { .. } | SurfaceDecl::Instance { .. } => {}
        }
    }
}

pub(super) fn resolve_local_function(
    resolver: &mut Resolver,
    parent: crate::ScopeId,
    function: &SurfaceBlockItem,
) {
    let SurfaceBlockItem::Function {
        effect,
        type_parameters,
        parameters,
        return_type,
        constraints,
        value,
        span,
        ..
    } = function
    else {
        return;
    };
    for parameter in type_parameters {
        if resolver
            .lookup(parent, SymbolNamespace::Type, &parameter.name)
            .is_some_and(|id| resolver.symbols[id.0 as usize].kind == SymbolKind::TypeParameter)
        {
            resolver.issues.push(crate::ResolveIssue {
                code: "SES-N0002".to_owned(),
                message_key: "name.duplicate-definition".to_owned(),
                primary: *span,
                hint: None,
                suggestion: None,
            });
        }
    }
    let scope = resolver.new_scope(parent, ScopeKind::Function, *span);
    register_type_parameters(resolver, scope, type_parameters, *span);
    register_parameters(resolver, scope, parameters);
    resolve_type_ref(resolver, scope, return_type);
    if let Some(effect) = effect {
        resolve_requirements(resolver, scope, &effect.requirements);
        if let Some(failure) = &effect.failure {
            resolve_type_ref(resolver, scope, failure);
        }
    }
    resolve_constraints(resolver, scope, constraints);
    expression::resolve_expression(resolver, scope, value);
}

pub(super) fn register_imports(
    resolver: &mut Resolver,
    interface: &ModuleInterface,
    surface: &SurfaceModule,
) {
    for import in &surface.imports {
        let dependency = interface
            .dependencies
            .iter()
            .find(|dependency| dependency.specifier == import.specifier);
        for item in &import.items {
            let namespace = namespace_from_str(&item.namespace);
            let Some(namespace) = namespace else {
                continue;
            };
            let imported = dependency.and_then(|dependency| {
                dependency
                    .imports
                    .iter()
                    .find(|candidate| candidate.name == item.name)
            });
            let local = item.alias.as_deref().unwrap_or(&item.name);
            resolver.register(
                resolver.module_scope(),
                namespace,
                if namespace == SymbolNamespace::Module {
                    SymbolKind::ModuleImport
                } else {
                    SymbolKind::Imported
                },
                local,
                imported.map(|imported| imported.symbol.clone()),
                import.span,
            );
        }
    }
}

pub(super) fn resolve_declarations(resolver: &mut Resolver, declarations: &[SurfaceDecl]) {
    let module_scope = resolver.module_scope();
    let mut impl_operator_scopes = BTreeMap::new();
    for declaration in declarations {
        match declaration {
            SurfaceDecl::Let {
                pattern,
                type_ref,
                body,
                ..
            } => {
                super::pattern::resolve_pattern_references(resolver, module_scope, pattern);
                if let Some(type_ref) = type_ref {
                    resolve_type_ref(resolver, module_scope, type_ref);
                }
                if let Some(body) = body {
                    expression::resolve_expression(resolver, module_scope, body);
                }
            }
            SurfaceDecl::Fn {
                type_parameters,
                parameters,
                return_type,
                constraints,
                body,
                span,
                ..
            } => {
                let scope = resolver.new_scope(module_scope, ScopeKind::Function, *span);
                register_type_parameters(resolver, scope, type_parameters, *span);
                register_parameters(resolver, scope, parameters);
                resolve_type_ref(resolver, scope, return_type);
                resolve_constraints(resolver, scope, constraints);
                if let Some(body) = body {
                    expression::resolve_expression(resolver, scope, body);
                }
            }
            SurfaceDecl::EffectFn {
                type_parameters,
                parameters,
                return_type,
                requirements,
                failure,
                constraints,
                body,
                span,
                ..
            } => {
                let scope = resolver.new_scope(module_scope, ScopeKind::Function, *span);
                register_type_parameters(resolver, scope, type_parameters, *span);
                register_parameters(resolver, scope, parameters);
                resolve_requirements(resolver, scope, requirements);
                if let Some(return_type) = return_type {
                    resolve_type_ref(resolver, scope, return_type);
                }
                if let Some(failure) = failure {
                    resolve_type_ref(resolver, scope, failure);
                }
                resolve_constraints(resolver, scope, constraints);
                if let Some(body) = body {
                    expression::resolve_expression(resolver, scope, body);
                }
            }
            SurfaceDecl::Newtype {
                name_span,
                deriving,
                type_parameters,
                representation,
                span,
                ..
            } => {
                let scope = declaration_scope(resolver, module_scope, type_parameters, *span);
                report_repeated_names(
                    resolver,
                    deriving.iter().map(|name| (name.as_str(), *name_span)),
                );
                resolve_type_ref(resolver, scope, representation);
            }
            SurfaceDecl::Alias {
                type_parameters,
                target,
                span,
                ..
            } => {
                let scope = declaration_scope(resolver, module_scope, type_parameters, *span);
                resolve_type_ref(resolver, scope, target);
            }
            SurfaceDecl::Type {
                name_span,
                deriving,
                type_parameters,
                variants,
                span,
                ..
            } => {
                let scope = declaration_scope(resolver, module_scope, type_parameters, *span);
                report_repeated_names(
                    resolver,
                    deriving.iter().map(|name| (name.as_str(), *name_span)),
                );
                for variant in variants {
                    if let Some(payload) = &variant.payload {
                        resolve_type_ref(resolver, scope, payload);
                    }
                }
            }
            SurfaceDecl::Struct {
                name_span,
                deriving,
                type_parameters,
                fields,
                span,
                ..
            } => {
                let scope = declaration_scope(resolver, module_scope, type_parameters, *span);
                report_repeated_names(
                    resolver,
                    deriving.iter().map(|name| (name.as_str(), *name_span)),
                );
                report_repeated_names(
                    resolver,
                    fields
                        .iter()
                        .map(|field| (field.name.as_str(), field.name_span)),
                );
                for field in fields {
                    resolve_type_ref(resolver, scope, &field.type_ref);
                }
            }
            SurfaceDecl::Trait {
                type_parameters,
                constraints,
                methods,
                span,
                ..
            } => {
                let scope = declaration_scope(resolver, module_scope, type_parameters, *span);
                resolve_constraints(resolver, scope, constraints);
                resolve_methods(resolver, scope, methods);
            }
            SurfaceDecl::Operator {
                type_parameters,
                parameters,
                return_type,
                constraints,
                body,
                span,
                ..
            } => {
                let scope = declaration_scope(resolver, module_scope, type_parameters, *span);
                register_parameters(resolver, scope, parameters);
                resolve_type_ref(resolver, scope, return_type);
                resolve_constraints(resolver, scope, constraints);
                if let Some(body) = body {
                    expression::resolve_expression(resolver, scope, body);
                }
            }
            SurfaceDecl::Impl {
                type_parameters,
                target,
                constraints,
                members,
                span,
            } => {
                let scope = declaration_scope(resolver, module_scope, type_parameters, *span);
                resolve_type_ref(resolver, scope, target);
                resolve_constraints(resolver, scope, constraints);
                resolve_impl_members(resolver, scope, members);
                for member in members {
                    if let SurfaceImplMember::Operator { spelling, span, .. } = member {
                        if !type_parameters.is_empty()
                            && seseragi_syntax::declarable_standard_operator(spelling).is_some()
                        {
                            impl_operator_scopes.insert(
                                (span.start, span.end),
                                (scope, type_parameters.as_slice()),
                            );
                        }
                    }
                }
            }
            SurfaceDecl::Instance {
                type_parameters,
                trait_name,
                trait_name_span,
                arguments,
                constraints,
                methods,
                span,
                ..
            } => {
                let scope = match impl_operator_scopes.get(&(span.start, span.end)) {
                    Some((parent, parameters)) if *parameters == type_parameters.as_slice() => {
                        // Sugar clones the source TypeRefs, including their spans. Keep
                        // their actual impl binders rather than creating a second set
                        // of same-spelled parameters for the generated instance.
                        resolver.new_scope(*parent, ScopeKind::Declaration, *span)
                    }
                    _ => declaration_scope(resolver, module_scope, type_parameters, *span),
                };
                resolver.reference(
                    scope,
                    SymbolNamespace::Trait,
                    trait_name,
                    *trait_name_span,
                    true,
                );
                for argument in arguments {
                    resolve_type_ref(resolver, scope, argument);
                }
                resolve_constraints(resolver, scope, constraints);
                resolve_methods(resolver, scope, methods);
            }
        }
    }
}

fn resolve_impl_members(
    resolver: &mut Resolver,
    parent: crate::ScopeId,
    members: &[SurfaceImplMember],
) {
    for member in members {
        match member {
            SurfaceImplMember::Method { method, .. } => {
                resolve_methods(resolver, parent, std::slice::from_ref(method));
            }
            SurfaceImplMember::Operator {
                self_span,
                parameters,
                return_type,
                body,
                span,
                ..
            } => {
                let member_scope = resolver.new_scope(parent, ScopeKind::Function, *span);
                resolver.register(
                    member_scope,
                    SymbolNamespace::Value,
                    SymbolKind::Parameter,
                    "self",
                    None,
                    *self_span,
                );
                register_parameters(resolver, member_scope, parameters);
                resolve_type_ref(resolver, member_scope, return_type);
                if let Some(body) = body {
                    expression::resolve_expression(resolver, member_scope, body);
                }
            }
        }
    }
}

fn resolve_methods(resolver: &mut Resolver, parent: crate::ScopeId, methods: &[SurfaceMethod]) {
    for method in methods {
        let method_scope = resolver.new_scope(parent, ScopeKind::Function, method.span);
        register_type_parameters(resolver, method_scope, &method.type_parameters, method.span);
        register_parameters(resolver, method_scope, &method.parameters);
        resolve_type_ref(resolver, method_scope, &method.return_type);
        resolve_constraints(resolver, method_scope, &method.constraints);
        if let Some(body) = &method.body {
            expression::resolve_expression(resolver, method_scope, body);
        }
    }
}

fn resolve_constraints(
    resolver: &mut Resolver,
    scope: crate::ScopeId,
    constraints: &[SurfaceConstraint],
) {
    for constraint in constraints {
        resolver.reference(
            scope,
            SymbolNamespace::Trait,
            &constraint.name,
            constraint.name_span,
            true,
        );
        for argument in &constraint.arguments {
            resolve_type_ref(resolver, scope, argument);
        }
    }
}

fn namespace_from_str(namespace: &str) -> Option<SymbolNamespace> {
    match namespace {
        "type" => Some(SymbolNamespace::Type),
        "value" => Some(SymbolNamespace::Value),
        "trait" => Some(SymbolNamespace::Trait),
        "namespace" => Some(SymbolNamespace::Module),
        "operator" => Some(SymbolNamespace::Operator),
        _ => None,
    }
}
