use super::{
    scheme_types::{
        export_contract_trait_bindings, export_scheme_trait_bindings, export_scheme_type_bindings,
    },
    Resolver,
};
use crate::{ResolvedImport, SymbolKind, SymbolNamespace};
use seseragi_project::{LinkedDependency, LinkedImport};

pub(super) fn register_linked_imports(
    resolver: &mut Resolver,
    dependencies: &[LinkedDependency],
) -> Vec<ResolvedImport> {
    let mut resolved = Vec::new();
    for dependency in dependencies {
        for import in &dependency.imports {
            match import {
                LinkedImport::Symbol {
                    local_name,
                    origin,
                    export,
                } => {
                    let Some(namespace) = namespace(&export.namespace) else {
                        continue;
                    };
                    // An opaque ADT, or a newtype whose same-named
                    // constructor is not exported with it.
                    if namespace == SymbolNamespace::Type
                        && matches!(
                            export.declaration_kind.as_deref(),
                            Some("opaque-type" | "newtype")
                        )
                    {
                        resolver.opaque_imports.insert(local_name.clone());
                    }
                    let symbol = resolver.dependency_symbol(
                        namespace,
                        symbol_kind(namespace, export.declaration_kind.as_deref()),
                        &export.name,
                        export.symbol.clone(),
                    );
                    let symbol = resolver.bind_alias(
                        resolver.module_scope(),
                        namespace,
                        local_name,
                        symbol,
                        *origin,
                    );
                    if namespace == SymbolNamespace::Value
                        && export.declaration_kind.as_deref() == Some("constructor")
                        && !matches!(
                            export.scheme.type_ref,
                            seseragi_syntax::InterfaceType::Function { .. }
                        )
                    {
                        resolver.register_nullary_constructor(symbol);
                    }
                    if namespace == SymbolNamespace::Type
                        && export.declaration_kind.as_deref() == Some("struct")
                    {
                        resolver.register_struct(symbol);
                    }
                    resolved.push(ResolvedImport {
                        reexported_as: None,
                        symbol,
                        specifier: dependency.specifier.clone(),
                        module: dependency.interface.module.clone(),
                        local_name: local_name.clone(),
                        origin: *origin,
                        in_scope: true,
                        export: export.clone(),
                        member_owner: None,
                        scheme_type_bindings: export_scheme_type_bindings(
                            &dependency.interface,
                            export,
                        ),
                        scheme_trait_bindings: export_scheme_trait_bindings(
                            &dependency.interface,
                            export,
                        ),
                        contract_trait_bindings: export_contract_trait_bindings(
                            &dependency.interface,
                            export,
                        ),
                    });
                    if namespace == SymbolNamespace::Trait {
                        ensure_dependency_trait_methods(
                            resolver,
                            dependency,
                            export,
                            symbol,
                            &mut resolved,
                        );
                    }
                }
                LinkedImport::Namespace {
                    local_name,
                    origin,
                    module,
                } => {
                    resolver.register(
                        resolver.module_scope(),
                        SymbolNamespace::Module,
                        SymbolKind::ModuleImport,
                        local_name,
                        Some(format!("{module}::*")),
                        *origin,
                    );
                    resolver.register_namespace_import(
                        local_name,
                        &dependency.specifier,
                        &dependency.interface.module,
                        *origin,
                        &dependency.interface,
                        dependency.header.as_ref(),
                    );
                }
                LinkedImport::Operator {
                    spelling,
                    origin,
                    export,
                    ..
                } => {
                    let symbol = resolver.dependency_symbol(
                        SymbolNamespace::Operator,
                        SymbolKind::Operator,
                        &export.name,
                        export.symbol.clone(),
                    );
                    let symbol = resolver.bind_alias(
                        resolver.module_scope(),
                        SymbolNamespace::Operator,
                        spelling,
                        symbol,
                        *origin,
                    );
                    resolved.push(ResolvedImport {
                        reexported_as: None,
                        symbol,
                        specifier: dependency.specifier.clone(),
                        module: dependency.interface.module.clone(),
                        local_name: spelling.clone(),
                        origin: *origin,
                        in_scope: true,
                        export: export.clone(),
                        member_owner: None,
                        scheme_type_bindings: export_scheme_type_bindings(
                            &dependency.interface,
                            export,
                        ),
                        scheme_trait_bindings: export_scheme_trait_bindings(
                            &dependency.interface,
                            export,
                        ),
                        contract_trait_bindings: export_contract_trait_bindings(
                            &dependency.interface,
                            export,
                        ),
                    });
                }
            }
        }
        add_dependency_nominal_members(resolver, dependency, &mut resolved);
    }
    resolved
}

fn add_dependency_nominal_members(
    resolver: &mut Resolver,
    dependency: &LinkedDependency,
    resolved: &mut Vec<ResolvedImport>,
) {
    for owner in dependency.interface.exports.iter().filter(|export| {
        export.namespace == "type"
            && matches!(
                export.declaration_kind.as_deref(),
                Some("type" | "opaque-type" | "newtype" | "struct" | "opaque-struct")
            )
    }) {
        for parameter in &owner.scheme.type_parameters {
            resolver.dependency_symbol(
                SymbolNamespace::Type,
                SymbolKind::TypeParameter,
                &parameter.name,
                format!("{}::{}", owner.symbol, parameter.name),
            );
        }
        ensure_dependency_member(resolver, dependency, owner, resolved);
        let Some(owner_symbol) = resolved
            .iter()
            .find(|import| {
                import.export.namespace == "type" && import.export.symbol == owner.symbol
            })
            .map(|import| import.symbol)
        else {
            continue;
        };
        for constructor in dependency
            .interface
            .exports
            .iter()
            .filter(|export| export.constructor_of.as_ref() == Some(&owner.symbol))
        {
            ensure_dependency_member(resolver, dependency, constructor, resolved);
        }
        for method in &owner.methods {
            ensure_dependency_method(resolver, dependency, owner, owner_symbol, method, resolved);
        }
    }
}

pub(super) fn register_namespace_re_exports(
    resolver: &mut Resolver,
    dependencies: &[LinkedDependency],
    interface: &seseragi_syntax::ModuleInterface,
) -> Vec<ResolvedImport> {
    let mut imports = Vec::new();
    for dependency in dependencies {
        for import in &dependency.imports {
            let LinkedImport::Namespace {
                local_name, origin, ..
            } = import
            else {
                continue;
            };
            for export in &dependency.interface.exports {
                let path = format!("{local_name}.{}", export.name);
                if !interface.exports.iter().any(|public| {
                    public.name == path
                        && public.namespace == export.namespace
                        && public.symbol == export.symbol
                }) {
                    continue;
                }
                let Some(namespace) = namespace(&export.namespace) else {
                    continue;
                };
                let symbol = resolver.dependency_symbol(
                    namespace,
                    symbol_kind(namespace, export.declaration_kind.as_deref()),
                    &export.name,
                    export.symbol.clone(),
                );
                imports.push(ResolvedImport {
                    reexported_as: Some(path.clone()),
                    symbol,
                    specifier: dependency.specifier.clone(),
                    module: dependency.interface.module.clone(),
                    local_name: path,
                    origin: *origin,
                    in_scope: true,
                    export: export.clone(),
                    member_owner: None,
                    scheme_type_bindings: export_scheme_type_bindings(
                        &dependency.interface,
                        export,
                    ),
                    scheme_trait_bindings: export_scheme_trait_bindings(
                        &dependency.interface,
                        export,
                    ),
                    contract_trait_bindings: export_contract_trait_bindings(
                        &dependency.interface,
                        export,
                    ),
                });
            }
        }
    }
    imports
}

/// Adds the hidden imports behind the Prelude constructors of `owner`, which
/// `module` exports, and returns each constructor's name and symbol. The
/// owner type and every constructor are imported the way a namespace import
/// retains them, so the constructors build and match the module's own type.
pub(super) fn register_prelude_constructors(
    resolver: &mut Resolver,
    owner: &str,
    module: &str,
) -> Vec<(String, crate::SymbolId)> {
    let Some(target) = seseragi_project::standard_module_target(module) else {
        return Vec::new();
    };
    let dependency = LinkedDependency {
        specifier: module.to_owned(),
        origin: seseragi_syntax::ByteSpan { start: 0, end: 0 },
        interface: target.interface().clone(),
        header: None,
        imports: Vec::new(),
    };
    let mut imported = std::mem::take(&mut resolver.prelude_imports);
    let members = dependency.interface.exports.iter().filter(|export| {
        (export.namespace == "type" && export.symbol == owner)
            || (export.namespace == "value" && export.constructor_of.as_deref() == Some(owner))
    });
    let mut constructors = Vec::new();
    for export in members {
        ensure_dependency_member(resolver, &dependency, export, &mut imported);
        if export.namespace == "value" {
            constructors.push((
                export.name.clone(),
                resolver.dependency_symbol(
                    SymbolNamespace::Value,
                    SymbolKind::Constructor,
                    &export.name,
                    export.symbol.clone(),
                ),
            ));
        }
    }
    resolver.prelude_imports = imported;
    constructors
}

fn ensure_dependency_member(
    resolver: &mut Resolver,
    dependency: &LinkedDependency,
    export: &seseragi_syntax::InterfaceExport,
    resolved: &mut Vec<ResolvedImport>,
) {
    if resolved.iter().any(|import| {
        import.export.namespace == export.namespace && import.export.symbol == export.symbol
    }) {
        return;
    }
    let Some(namespace) = namespace(&export.namespace) else {
        return;
    };
    let symbol = resolver.dependency_symbol(
        namespace,
        symbol_kind(namespace, export.declaration_kind.as_deref()),
        &export.name,
        export.symbol.clone(),
    );
    resolved.push(ResolvedImport {
        reexported_as: None,
        symbol,
        specifier: dependency.specifier.clone(),
        module: dependency.interface.module.clone(),
        local_name: export.name.clone(),
        origin: seseragi_syntax::ByteSpan { start: 0, end: 0 },
        in_scope: false,
        export: export.clone(),
        member_owner: None,
        scheme_type_bindings: export_scheme_type_bindings(&dependency.interface, export),
        scheme_trait_bindings: export_scheme_trait_bindings(&dependency.interface, export),
        contract_trait_bindings: export_contract_trait_bindings(&dependency.interface, export),
    });
}

fn ensure_dependency_method(
    resolver: &mut Resolver,
    dependency: &LinkedDependency,
    owner: &seseragi_syntax::InterfaceExport,
    owner_symbol: crate::SymbolId,
    method: &seseragi_syntax::InterfaceMethod,
    resolved: &mut Vec<ResolvedImport>,
) {
    let canonical = format!("{}::{}", owner.symbol, method.name);
    if resolved
        .iter()
        .any(|import| import.export.namespace == "method" && import.export.symbol == canonical)
    {
        return;
    }
    let export = seseragi_syntax::InterfaceExport {
        environment_parameters: method.environment_parameters.clone(),
        symbol: canonical,
        namespace: "method".to_owned(),
        name: method.name.clone(),
        deprecation: method.deprecation.clone(),
        constructor_of: None,
        call_arity: None,
        visibility: seseragi_syntax::Visibility::Public,
        declaration_kind: Some("inherent-method".to_owned()),
        declaration: method.origin,
        scheme: method.scheme.clone(),
        methods: Vec::new(),
        representation: None,
    };
    let symbol = resolver.dependency_symbol(
        SymbolNamespace::Value,
        SymbolKind::Imported,
        &export.name,
        export.symbol.clone(),
    );
    resolved.push(ResolvedImport {
        reexported_as: None,
        symbol,
        specifier: dependency.specifier.clone(),
        module: dependency.interface.module.clone(),
        local_name: export.name.clone(),
        origin: seseragi_syntax::ByteSpan { start: 0, end: 0 },
        in_scope: false,
        member_owner: Some(owner_symbol),
        scheme_type_bindings: export_scheme_type_bindings(&dependency.interface, &export),
        scheme_trait_bindings: export_scheme_trait_bindings(&dependency.interface, &export),
        contract_trait_bindings: None,
        export,
    });
}

fn ensure_dependency_trait_methods(
    resolver: &mut Resolver,
    dependency: &LinkedDependency,
    trait_export: &seseragi_syntax::InterfaceExport,
    trait_symbol: crate::SymbolId,
    resolved: &mut Vec<ResolvedImport>,
) {
    for method in &trait_export.methods {
        let canonical = format!("{}::{}", trait_export.symbol, method.name);
        let symbol = resolver.dependency_symbol(
            SymbolNamespace::Value,
            SymbolKind::TraitMethod,
            &method.name,
            canonical.clone(),
        );
        resolver.register_imported_trait_method(trait_symbol, &method.name, symbol);
        if resolved.iter().any(|import| {
            import.export.declaration_kind.as_deref() == Some("trait-method")
                && import.export.symbol == canonical
        }) {
            continue;
        }
        let mut type_parameters = trait_export.scheme.type_parameters.clone();
        type_parameters.extend(method.scheme.type_parameters.clone());
        let export = seseragi_syntax::InterfaceExport {
            environment_parameters: Vec::new(),
            symbol: canonical,
            namespace: "method".to_owned(),
            name: method.name.clone(),
            deprecation: method.deprecation.clone(),
            constructor_of: None,
            call_arity: None,
            visibility: seseragi_syntax::Visibility::Public,
            declaration_kind: Some("trait-method".to_owned()),
            declaration: method.origin,
            scheme: seseragi_syntax::InterfaceScheme {
                type_parameters,
                constraints: method.scheme.constraints.clone(),
                type_ref: method.scheme.type_ref.clone(),
            },
            methods: Vec::new(),
            representation: None,
        };
        resolved.push(ResolvedImport {
            reexported_as: None,
            symbol,
            specifier: dependency.specifier.clone(),
            module: dependency.interface.module.clone(),
            local_name: export.name.clone(),
            origin: seseragi_syntax::ByteSpan { start: 0, end: 0 },
            in_scope: false,
            member_owner: Some(trait_symbol),
            scheme_type_bindings: export_scheme_type_bindings(&dependency.interface, &export),
            scheme_trait_bindings: export_scheme_trait_bindings(&dependency.interface, &export),
            contract_trait_bindings: None,
            export,
        });
    }
}

fn namespace(namespace: &str) -> Option<SymbolNamespace> {
    match namespace {
        "type" => Some(SymbolNamespace::Type),
        "value" => Some(SymbolNamespace::Value),
        "trait" => Some(SymbolNamespace::Trait),
        "operator" => Some(SymbolNamespace::Operator),
        _ => None,
    }
}

fn symbol_kind(namespace: SymbolNamespace, declaration_kind: Option<&str>) -> SymbolKind {
    match (namespace, declaration_kind) {
        (SymbolNamespace::Type, _) => SymbolKind::Type,
        (SymbolNamespace::Trait, _) => SymbolKind::Trait,
        (SymbolNamespace::Operator, _) => SymbolKind::Operator,
        (SymbolNamespace::Value, Some("constructor")) => SymbolKind::Constructor,
        _ => SymbolKind::Imported,
    }
}
