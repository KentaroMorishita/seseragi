use crate::CoreModule;
use std::collections::{BTreeMap, BTreeSet};

use super::names::{module_value_name, safe_identifier};
use super::{
    TypeScriptLoweringError, TypeScriptOutputPlan, TypeScriptSourceImport,
    TypeScriptSourceImportBinding,
};
use crate::runtime_modules::is_runtime_provided_module;

mod instances;
mod names;
mod references;
mod types;

use instances::{imported_instance_evidence, lower_imported_instance_imports};
use names::{fresh_name, local_type_names, local_value_names};
use references::{referenced_types, referenced_value_symbols};
use types::lower_external_type_imports;

pub(super) struct LoweredModuleImports {
    pub(super) imports: Vec<TypeScriptSourceImport>,
    pub(super) value_names: BTreeMap<String, String>,
    pub(super) type_names: super::types::TypeScriptTypeContext,
    pub(super) instance_names: BTreeMap<(String, String), String>,
}

/// Whether the symbol names a method that a trait declares, as in
/// `model::trait(Kind)::kind`.
fn is_trait_method(symbol: &str) -> bool {
    symbol
        .rsplit("::")
        .nth(1)
        .is_some_and(|owner| owner.starts_with("trait("))
}

/// The module that declares an inherent method, as in `model` for
/// `model::Holder::kind`.
fn method_module(symbol: &str) -> Option<&str> {
    let (owner, _) = symbol.rsplit_once("::")?;
    owner.rsplit_once("::").map(|(module, _)| module)
}

/// Whether a function of the module has a type parameter called `name`.
fn is_type_parameter(module: &CoreModule, name: &str) -> bool {
    module
        .functions
        .iter()
        .flat_map(|function| &function.type_parameters)
        .any(|parameter| parameter.name == name)
}

pub(super) fn lower_module_imports(
    module: &CoreModule,
    plan: &TypeScriptOutputPlan,
) -> Result<LoweredModuleImports, TypeScriptLoweringError> {
    let referenced_values = referenced_value_symbols(module);
    let referenced_types = referenced_types(module);
    let imported_instances = imported_instance_evidence(module);
    let mut used_values = local_value_names(module);
    let mut used_types = local_type_names(module);
    let mut value_names = BTreeMap::new();
    let mut bound_values = BTreeSet::new();
    let mut imports: Vec<TypeScriptSourceImport> = Vec::new();
    let mut indirect_methods = Vec::new();

    for dependency in &module.module_dependencies {
        if is_runtime_provided_module(&dependency.module) {
            continue;
        }
        let Some(specifier) = plan.specifier_for(&dependency.module) else {
            return Err(TypeScriptLoweringError::MissingOutputSpecifier {
                module: dependency.module.clone(),
                source_specifier: dependency.specifier.clone(),
            });
        };
        let index = imports
            .iter()
            .position(|import| import.module == dependency.module)
            .unwrap_or_else(|| {
                imports.push(TypeScriptSourceImport {
                    reexports: Vec::new(),
                    module: dependency.module.clone(),
                    specifier: specifier.to_owned(),
                    // Unused imports still initialize source values/pure hosts.
                    // A checked inert module (including task-only bindings)
                    // needs no eager edge when only its types are used.
                    runtime_edge: plan.requires_initialization(&dependency.module),
                    bindings: Vec::new(),
                    origin: dependency.origin.clone(),
                });
                imports.len() - 1
            });
        let group = &mut imports[index];

        for import in &dependency.imports {
            // Reexporting an intrinsic keeps its runtime owner. Its calls and
            // types use that ABI directly, just as for a standard import.
            // The facade's initialization edge is still retained above.
            if import
                .canonical
                .rsplit_once("::")
                .is_some_and(|(owner, _)| is_runtime_provided_module(owner))
            {
                continue;
            }
            if let Some(exported) = &import.reexported_as {
                // An operator has the same emitted name in every module.
                let names = match import.namespace.as_str() {
                    "value" | "type" => {
                        Some((safe_identifier(&import.imported), safe_identifier(exported)))
                    }
                    "operator" => {
                        let name = module_value_name(&dependency.module, &import.canonical);
                        Some((name.clone(), name))
                    }
                    _ => None,
                };
                if let Some((imported, local)) = names {
                    push_reexport(
                        group,
                        TypeScriptSourceImportBinding {
                            imported,
                            local,
                            source_local: import.local.clone(),
                            canonical: import.canonical.clone(),
                            type_only: import.namespace == "type",
                            origin: import.origin.clone(),
                        },
                    );
                }
            }
            match import.namespace.as_str() {
                // A use of the import carries its canonical name. The local
                // spelling alone may be a parameter or `let` that shadows it.
                "value" if referenced_values.contains(&import.canonical) => {
                    let local = value_names
                        .entry(import.canonical.clone())
                        .or_insert_with(|| {
                            fresh_name(&safe_identifier(&import.local), &used_values)
                        })
                        .clone();
                    used_values.insert(local.clone());
                    push_value_binding(
                        group,
                        &mut bound_values,
                        TypeScriptSourceImportBinding {
                            imported: safe_identifier(&import.imported),
                            local,
                            source_local: import.local.clone(),
                            canonical: import.canonical.clone(),
                            type_only: false,
                            origin: import.origin.clone(),
                        },
                    );
                }
                // A trait method is read from the selected instance, so its
                // module exports no binding for it.
                "method" if is_trait_method(&import.canonical) => {}
                // A facade that publishes a type has no binding for its methods.
                "method" if method_module(&import.canonical) != Some(&dependency.module) => {
                    indirect_methods.push(import);
                }
                "method" if referenced_values.contains(&import.canonical) => {
                    let local = value_names
                        .entry(import.canonical.clone())
                        .or_insert_with(|| {
                            fresh_name(&safe_identifier(&import.local), &used_values)
                        })
                        .clone();
                    used_values.insert(local.clone());
                    push_value_binding(
                        group,
                        &mut bound_values,
                        TypeScriptSourceImportBinding {
                            imported: module_value_name(&dependency.module, &import.canonical),
                            local,
                            source_local: import.local.clone(),
                            canonical: import.canonical.clone(),
                            type_only: false,
                            origin: import.origin.clone(),
                        },
                    );
                }
                "operator" if referenced_values.contains(&import.canonical) => {
                    let imported = module_value_name(&dependency.module, &import.canonical);
                    let local = value_names
                        .entry(import.canonical.clone())
                        .or_insert_with(|| fresh_name(&imported, &used_values))
                        .clone();
                    used_values.insert(local.clone());
                    push_value_binding(
                        group,
                        &mut bound_values,
                        TypeScriptSourceImportBinding {
                            imported,
                            local,
                            source_local: import.local.clone(),
                            canonical: import.canonical.clone(),
                            type_only: false,
                            origin: import.origin.clone(),
                        },
                    );
                }
                // A type that shares its name with a type parameter carries its
                // canonical name, so the bare name is the type parameter.
                "type"
                    if referenced_types.names.contains(&import.local)
                        && is_type_parameter(module, &import.local) => {}
                "type" if referenced_types.names.contains(&import.local) => {
                    let local = safe_identifier(&import.local);
                    if !used_types.insert(local.clone())
                        && !group.bindings.iter().any(|binding| {
                            binding.local == local && binding.canonical == import.canonical
                        })
                    {
                        return Err(TypeScriptLoweringError::ImportNameCollision { local });
                    }
                    push_binding(
                        group,
                        TypeScriptSourceImportBinding {
                            imported: safe_identifier(&import.imported),
                            local,
                            source_local: import.local.clone(),
                            canonical: import.canonical.clone(),
                            type_only: true,
                            origin: import.origin.clone(),
                        },
                    );
                }
                _ => {}
            }
        }
    }

    for method in indirect_methods.into_iter().chain(&module.member_methods) {
        if !referenced_values.contains(&method.canonical) {
            continue;
        }
        let Some(provider) = method_module(&method.canonical) else {
            continue;
        };
        let index = match imports.iter().position(|group| group.module == provider) {
            Some(index) => index,
            None => {
                let specifier = plan.specifier_for(provider).ok_or_else(|| {
                    TypeScriptLoweringError::MissingOutputSpecifier {
                        module: provider.to_owned(),
                        source_specifier: provider.to_owned(),
                    }
                })?;
                imports.push(TypeScriptSourceImport {
                    reexports: Vec::new(),
                    module: provider.to_owned(),
                    specifier: specifier.to_owned(),
                    runtime_edge: false,
                    bindings: Vec::new(),
                    origin: method.origin.clone(),
                });
                imports.len() - 1
            }
        };
        let local = value_names
            .entry(method.canonical.clone())
            .or_insert_with(|| fresh_name(&safe_identifier(&method.local), &used_values))
            .clone();
        used_values.insert(local.clone());
        push_value_binding(
            &mut imports[index],
            &mut bound_values,
            TypeScriptSourceImportBinding {
                imported: module_value_name(provider, &method.canonical),
                local,
                source_local: method.local.clone(),
                canonical: method.canonical.clone(),
                type_only: false,
                origin: method.origin.clone(),
            },
        );
    }

    let instance_names = lower_imported_instance_imports(
        module,
        &imported_instances,
        plan,
        &mut imports,
        &mut used_values,
    )?;

    let type_names = lower_external_type_imports(
        module,
        &referenced_types.external,
        plan,
        &mut imports,
        &mut used_types,
    )?;

    // A source type's companion carries its checked complete kind signature.
    // Follow the same canonical provider/rename selected for the type itself;
    // the external arity alone is not enough to reconstruct that signature.
    let generic_types = module
        .external_type_bindings
        .iter()
        .chain(&module.member_type_bindings)
        .filter(|binding| binding.arity.is_some_and(|arity| arity > 0))
        .map(|binding| binding.canonical.as_str())
        .collect::<BTreeSet<_>>();
    for group in &mut imports {
        let is_generic_type = |binding: &TypeScriptSourceImportBinding| {
            generic_types.contains(binding.canonical.as_str())
                && crate::runtime_types::runtime_type_import(&binding.canonical).is_none()
                && (binding.type_only
                    || module.module_dependencies.iter().any(|dependency| {
                        dependency.module == group.module
                            && dependency.imports.iter().any(|import| {
                                import.namespace == "type"
                                    && import.canonical == binding.canonical
                                    && safe_identifier(&import.imported) == binding.imported
                            })
                    }))
        };
        let companion = |binding: &TypeScriptSourceImportBinding| TypeScriptSourceImportBinding {
            imported: super::kinds::constructor_name(&binding.imported),
            local: super::kinds::constructor_name(&binding.local),
            source_local: binding.source_local.clone(),
            canonical: binding.canonical.clone(),
            type_only: true,
            origin: binding.origin.clone(),
        };
        let bindings = group
            .bindings
            .iter()
            .filter(|binding| is_generic_type(binding))
            .map(companion)
            .collect::<Vec<_>>();
        let reexports = group
            .reexports
            .iter()
            .filter(|binding| is_generic_type(binding))
            .map(companion)
            .collect::<Vec<_>>();
        for binding in bindings {
            push_binding(group, binding);
        }
        for binding in reexports {
            push_reexport(group, binding);
        }
    }

    Ok(LoweredModuleImports {
        imports,
        value_names,
        type_names: super::types::TypeScriptTypeContext::from(type_names).with_module(module),
        instance_names,
    })
}

fn push_reexport(group: &mut TypeScriptSourceImport, binding: TypeScriptSourceImportBinding) {
    // A named and a namespace re-export can refer to the same canonical symbol.
    // Preserve aliases and the type/value namespaces, but emit each export once.
    if !group.reexports.iter().any(|existing| {
        existing.imported == binding.imported
            && existing.local == binding.local
            && existing.canonical == binding.canonical
            && existing.type_only == binding.type_only
    }) {
        group.reexports.push(binding);
    }
}

fn push_value_binding(
    group: &mut TypeScriptSourceImport,
    bound_values: &mut BTreeSet<String>,
    binding: TypeScriptSourceImportBinding,
) {
    // Canonical values can be reached through several reexport paths, but their
    // shared local name must be declared only once in the emitted module. Keep
    // every dependency group and its runtime edge: a facade may still initialize
    // private values even when its value binding is supplied by another path.
    if bound_values.insert(binding.canonical.clone()) {
        push_binding(group, binding);
    }
}

fn push_binding(group: &mut TypeScriptSourceImport, binding: TypeScriptSourceImportBinding) {
    if let Some(existing) = group.bindings.iter_mut().find(|existing| {
        existing.imported == binding.imported
            && existing.local == binding.local
            && existing.canonical == binding.canonical
    }) {
        existing.type_only &= binding.type_only;
        return;
    }
    group.bindings.push(binding);
}
