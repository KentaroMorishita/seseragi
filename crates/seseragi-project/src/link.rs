use seseragi_syntax::{
    InterfaceDependency, InterfaceExport, InterfaceImport, SurfaceImportItem,
    UnlinkedModuleInterface, Visibility,
};
use std::collections::{BTreeMap, BTreeSet};

mod model;
mod reexports;
mod target;
mod type_providers;

pub use model::{LinkError, LinkTargetError, LinkedDependency, LinkedImport, LinkedModule};
pub use target::ModuleLinkTarget;

pub fn link_module(
    unlinked: UnlinkedModuleInterface,
    targets: &BTreeMap<String, ModuleLinkTarget>,
) -> Result<LinkedModule, Vec<LinkError>> {
    link_module_with_type_providers(unlinked, targets, &[])
}

/// Retains public struct definitions referenced by dependency signatures.
/// Providers supply type information without adding source import edges.
pub fn link_module_with_type_providers(
    unlinked: UnlinkedModuleInterface,
    targets: &BTreeMap<String, ModuleLinkTarget>,
    type_providers: &[&seseragi_syntax::ModuleInterface],
) -> Result<LinkedModule, Vec<LinkError>> {
    let (linked, errors) = link_module_recovering(unlinked, targets, type_providers);
    if errors.is_empty() {
        Ok(linked)
    } else {
        Err(errors)
    }
}

/// Links what it can and leaves out the imports that the errors name, so that
/// an editor can answer about the rest of the module. Only editor queries may
/// use a module that has errors.
pub fn link_module_recovering(
    mut unlinked: UnlinkedModuleInterface,
    targets: &BTreeMap<String, ModuleLinkTarget>,
    type_providers: &[&seseragi_syntax::ModuleInterface],
) -> (LinkedModule, Vec<LinkError>) {
    let mut dependencies = Vec::with_capacity(unlinked.imports.len());
    let mut interface_dependencies = Vec::with_capacity(unlinked.imports.len());
    let mut names = unlinked
        .header
        .names
        .iter()
        .map(|entry| (entry.namespace.clone(), entry.name.clone()))
        .collect::<BTreeSet<_>>();
    let mut errors = Vec::new();

    let mut reexported_exports = Vec::new();
    let mut reexported_namespaces = Vec::new();
    let mut reexported_operators = Vec::new();
    for import in unlinked.imports {
        let is_public = import.visibility == Visibility::Public;
        let Some(target) = targets.get(&import.specifier) else {
            errors.push(
                if crate::standard_module_status(&import.specifier)
                    == Some(crate::StandardModuleStatus::ContractOnly)
                {
                    LinkError::UnavailableStandardModule {
                        specifier: import.specifier,
                        origin: import.span,
                    }
                } else {
                    LinkError::UnresolvedSpecifier {
                        specifier: import.specifier,
                        origin: import.span,
                    }
                },
            );
            continue;
        };
        let mut linked_imports = Vec::new();
        let mut interface_imports = Vec::new();
        for item in &import.items {
            link_item(
                target,
                &import.specifier,
                item,
                &mut names,
                &mut linked_imports,
                &mut interface_imports,
                &mut errors,
            );
        }
        if is_public {
            for import in &linked_imports {
                match import {
                    LinkedImport::Symbol {
                        local_name,
                        origin,
                        export,
                    } => {
                        let mut reexport = reexports::capture_types(export, target.interface());
                        reexport.name = local_name.clone();
                        reexport.visibility = Visibility::Public;
                        reexport.declaration = *origin;
                        reexported_exports.push(reexport);
                    }
                    LinkedImport::Operator {
                        origin,
                        export,
                        operator,
                        ..
                    } => {
                        let mut reexport = reexports::capture_types(export, target.interface());
                        reexport.visibility = Visibility::Public;
                        reexport.declaration = *origin;
                        reexported_exports.push(reexport);
                        reexported_operators.push(operator.clone());
                    }
                    LinkedImport::Namespace {
                        local_name, origin, ..
                    } => {
                        for namespace in &target.interface().namespace_deprecations {
                            let mut reexport = namespace.clone();
                            reexport.name = format!("{local_name}.{}", namespace.name);
                            reexport.publication = Some(*origin);
                            reexported_namespaces.push(reexport);
                        }
                        // Retain the namespace path, not unqualified copies of its members.
                        // Canonical identities and schemes still belong to the source module.
                        for export in &target.interface().exports {
                            let mut reexport = reexports::capture_types(export, target.interface());
                            reexport.name = format!("{local_name}.{}", export.name);
                            reexport.visibility = Visibility::Public;
                            reexport.declaration = *origin;
                            reexported_exports.push(reexport);
                        }
                    }
                }
            }
        }
        interface_dependencies.push(InterfaceDependency {
            specifier: import.specifier.clone(),
            module: target.interface().module.clone(),
            origin: import.span,
            imports: interface_imports,
        });
        dependencies.push(LinkedDependency {
            specifier: import.specifier,
            origin: import.span,
            interface: target.interface().clone(),
            header: target.header().cloned(),
            imports: linked_imports,
        });
    }

    unlinked.interface.exports.extend(reexported_exports);
    unlinked
        .interface
        .namespace_deprecations
        .extend(reexported_namespaces);
    unlinked.interface.operators.extend(reexported_operators);
    unlinked.interface.dependencies = interface_dependencies;
    type_providers::retain_type_definitions(&mut dependencies, targets, type_providers);
    let linked = LinkedModule {
        header: unlinked.header,
        interface: unlinked.interface,
        dependencies,
    };
    (linked, errors)
}

/// The namespaces a plain import item such as `{ name }` selects from.
const NAMED_NAMESPACES: &[&str] = &["type", "value", "trait"];

fn link_item(
    target: &ModuleLinkTarget,
    specifier: &str,
    item: &SurfaceImportItem,
    names: &mut BTreeSet<(String, String)>,
    linked: &mut Vec<LinkedImport>,
    interface: &mut Vec<InterfaceImport>,
    errors: &mut Vec<LinkError>,
) {
    match item.namespace.as_str() {
        "namespace" => link_namespace(target, item, names, linked, interface, errors),
        "operator" => link_operator(target, specifier, item, names, linked, interface, errors),
        "value" => link_named(target, specifier, item, names, linked, interface, errors),
        other => errors.push(LinkError::UnsupportedImportNamespace {
            namespace: other.to_owned(),
            origin: item.name_span,
        }),
    }
}

fn link_namespace(
    target: &ModuleLinkTarget,
    item: &SurfaceImportItem,
    names: &mut BTreeSet<(String, String)>,
    linked: &mut Vec<LinkedImport>,
    interface: &mut Vec<InterfaceImport>,
    errors: &mut Vec<LinkError>,
) {
    let target_interface = target.interface();
    let Some(local_name) = item.alias.clone() else {
        errors.push(LinkError::MissingNamespaceAlias {
            origin: item.name_span,
        });
        return;
    };
    let origin = item.alias_span.unwrap_or(item.name_span);
    if !register_name("module", &local_name, origin, names, errors) {
        return;
    }
    linked.push(LinkedImport::Namespace {
        local_name: local_name.clone(),
        origin,
        module: target_interface.module.clone(),
    });
    interface.push(InterfaceImport {
        namespace: "namespace".to_owned(),
        name: "*".to_owned(),
        symbol: format!("{}::*", target_interface.module),
        local_name: Some(local_name),
    });
}

fn link_operator(
    target: &ModuleLinkTarget,
    specifier: &str,
    item: &SurfaceImportItem,
    names: &mut BTreeSet<(String, String)>,
    linked: &mut Vec<LinkedImport>,
    interface: &mut Vec<InterfaceImport>,
    errors: &mut Vec<LinkError>,
) {
    let target_interface = target.interface();
    let export = target_interface
        .exports
        .iter()
        .find(|export| export.namespace == "operator" && export.name == item.name);
    let operator = target_interface
        .operators
        .iter()
        .find(|operator| operator.spelling == item.name);
    let Some((export, operator)) = export.zip(operator) else {
        errors.push(missing_export(target, specifier, item, &["operator"]));
        return;
    };
    if !register_name("operator", &item.name, item.name_span, names, errors) {
        return;
    }
    linked.push(LinkedImport::Operator {
        spelling: item.name.clone(),
        origin: item.name_span,
        export: export.clone(),
        operator: operator.clone(),
    });
    interface.push(interface_import(export, &item.name, None));
}

fn link_named(
    target: &ModuleLinkTarget,
    specifier: &str,
    item: &SurfaceImportItem,
    names: &mut BTreeSet<(String, String)>,
    linked: &mut Vec<LinkedImport>,
    interface: &mut Vec<InterfaceImport>,
    errors: &mut Vec<LinkError>,
) {
    let exports = target
        .interface()
        .exports
        .iter()
        .filter(|export| {
            export.name == item.name && NAMED_NAMESPACES.contains(&export.namespace.as_str())
        })
        .collect::<Vec<_>>();
    if exports.is_empty() {
        errors.push(missing_export(target, specifier, item, NAMED_NAMESPACES));
        return;
    }
    let local_name = item.alias.as_deref().unwrap_or(&item.name);
    let origin = item.alias_span.unwrap_or(item.name_span);
    for export in exports {
        if !register_name(&export.namespace, local_name, origin, names, errors) {
            continue;
        }
        linked.push(LinkedImport::Symbol {
            local_name: local_name.to_owned(),
            origin,
            export: export.clone(),
        });
        interface.push(interface_import(
            export,
            &item.name,
            (local_name != item.name).then(|| local_name.to_owned()),
        ));
    }
}

fn interface_import(
    export: &InterfaceExport,
    imported_name: &str,
    local_name: Option<String>,
) -> InterfaceImport {
    InterfaceImport {
        namespace: export.namespace.clone(),
        name: imported_name.to_owned(),
        symbol: export.symbol.clone(),
        local_name,
    }
}

fn register_name(
    namespace: &str,
    local_name: &str,
    origin: seseragi_syntax::ByteSpan,
    names: &mut BTreeSet<(String, String)>,
    errors: &mut Vec<LinkError>,
) -> bool {
    if names.insert((namespace.to_owned(), local_name.to_owned())) {
        return true;
    }
    errors.push(LinkError::DuplicateImport {
        namespace: namespace.to_owned(),
        local_name: local_name.to_owned(),
        origin,
    });
    false
}

fn missing_export(
    target: &ModuleLinkTarget,
    specifier: &str,
    item: &SurfaceImportItem,
    namespaces: &[&str],
) -> LinkError {
    let private = target.private_names(&item.name, namespaces);
    if !private.is_empty() {
        let header = target
            .header()
            .expect("private names require a same-package header");
        return LinkError::PrivateExport {
            module: target.interface().module.clone(),
            specifier: specifier.to_owned(),
            source: header.source.clone(),
            name: item.name.clone(),
            namespaces: private
                .iter()
                .map(|entry| entry.namespace.clone())
                .collect(),
            origin: item.name_span,
            declarations: private.iter().map(|entry| entry.declaration).collect(),
        };
    }
    // A name published through a namespace, such as `d.value`, cannot be
    // written as an import item.
    let candidates = target
        .interface()
        .exports
        .iter()
        .filter(|export| {
            namespaces.contains(&export.namespace.as_str()) && !export.name.contains('.')
        })
        .map(|export| export.name.as_str());
    let suggestion = crate::closest_name(&item.name, candidates);
    let exported_by = suggestion
        .is_none()
        .then(|| crate::standard_module_exporting(&item.name, namespaces, specifier))
        .flatten()
        .map(str::to_owned);
    LinkError::MissingExport {
        module: target.interface().module.clone(),
        specifier: specifier.to_owned(),
        name: item.name.clone(),
        suggestion,
        exported_by,
        origin: item.name_span,
    }
}

#[cfg(test)]
mod tests;
