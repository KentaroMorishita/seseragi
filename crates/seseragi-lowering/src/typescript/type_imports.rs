use crate::runtime_types::{
    runtime_type_import, runtime_type_import_for_surface, runtime_type_imports,
    runtime_type_surface_name,
};
use crate::{CoreModule, CoreType};
use seseragi_semantics::ExternalTypeBinding;
use std::collections::BTreeMap;

use super::names::safe_identifier;
use super::{push_unique, TypeScriptTypeImport};

mod expr;

pub(super) fn collect_module_type_imports(
    module: &CoreModule,
    recursive_effect_types: &BTreeMap<String, CoreType>,
    requirements: &mut Vec<String>,
    imports: &mut Vec<TypeScriptTypeImport>,
) {
    let type_bindings = runtime_type_bindings(module);
    for alias in &module.aliases {
        if alias.visibility != seseragi_syntax::Visibility::Public {
            continue;
        }
        let scoped_bindings = type_bindings
            .iter()
            .filter(|binding| {
                !alias
                    .type_parameters
                    .iter()
                    .any(|parameter| parameter.name == binding.spelling)
            })
            .cloned()
            .collect::<Vec<_>>();
        collect_type_imports(&alias.target, &scoped_bindings, requirements, imports);
    }
    for foreign in &module.foreign_modules {
        collect_foreign_member_type_imports(
            &foreign.members,
            &type_bindings,
            requirements,
            imports,
        );
    }
    for adt in &module.adts {
        for variant in &adt.variants {
            if let Some(payload) = &variant.payload {
                collect_type_imports(payload, &type_bindings, requirements, imports);
            }
        }
    }
    for structure in &module.structs {
        for field in &structure.fields {
            collect_type_imports(&field.type_ref, &type_bindings, requirements, imports);
        }
    }
    for binding in &module.bindings {
        expr::collect_binding_type_imports(&binding.value, &type_bindings, requirements, imports);
        expr::collect_expr_type_imports(&binding.value, &type_bindings, requirements, imports);
    }
    for function in &module.functions {
        if let Some(checked) = recursive_effect_types.get(&function.symbol) {
            collect_type_imports(checked, &type_bindings, requirements, imports);
        }
        for parameter in &function.parameters {
            collect_type_imports(&parameter.type_ref, &type_bindings, requirements, imports);
        }
        expr::collect_expr_type_imports(&function.body, &type_bindings, requirements, imports);
    }
    for instance in &module.instances {
        for argument in &instance.arguments {
            collect_type_imports(argument, &type_bindings, requirements, imports);
        }
        for constraint in &instance.constraints {
            for argument in &constraint.arguments {
                collect_type_imports(argument, &type_bindings, requirements, imports);
            }
        }
        if let crate::CoreInstanceImplementation::UserDefined { methods } = &instance.implementation
        {
            for method in methods {
                for parameter in &method.parameters {
                    collect_type_imports(
                        &parameter.type_ref,
                        &type_bindings,
                        requirements,
                        imports,
                    );
                }
                expr::collect_expr_type_imports(
                    &method.body,
                    &type_bindings,
                    requirements,
                    imports,
                );
            }
        }
    }
}

fn runtime_type_bindings(module: &CoreModule) -> Vec<ExternalTypeBinding> {
    let mut bindings = module.external_type_bindings.clone();
    for type_import in runtime_type_imports() {
        let spelling = runtime_type_surface_name(type_import);
        let shadowed_by_local = module.adts.iter().any(|adt| adt.name == spelling)
            || module
                .structs
                .iter()
                .any(|structure| structure.name == spelling);
        let already_bound = bindings.iter().any(|binding| binding.spelling == spelling);
        if shadowed_by_local || already_bound {
            continue;
        }
        bindings.push(ExternalTypeBinding {
            arity: None,
            spelling: spelling.to_owned(),
            canonical: type_import.canonical.to_owned(),
            provider: None,
        });
    }
    bindings
}

fn collect_foreign_member_type_imports(
    members: &[crate::CoreForeignMember],
    bindings: &[ExternalTypeBinding],
    requirements: &mut Vec<String>,
    imports: &mut Vec<TypeScriptTypeImport>,
) {
    for member in members {
        match member {
            crate::CoreForeignMember::Function {
                parameters,
                return_type,
                ..
            } => {
                for parameter in parameters {
                    collect_type_imports(&parameter.type_ref, bindings, requirements, imports);
                }
                collect_type_imports(return_type, bindings, requirements, imports);
            }
            crate::CoreForeignMember::Value { type_ref, .. } => {
                collect_type_imports(type_ref, bindings, requirements, imports);
            }
            crate::CoreForeignMember::Namespace { members, .. } => {
                collect_foreign_member_type_imports(members, bindings, requirements, imports);
            }
            crate::CoreForeignMember::OpaqueType { .. } => {}
        }
    }
}

fn collect_type_imports(
    type_ref: &CoreType,
    bindings: &[ExternalTypeBinding],
    requirements: &mut Vec<String>,
    imports: &mut Vec<TypeScriptTypeImport>,
) {
    match type_ref {
        CoreType::TypeFunction { body, .. } => {
            collect_type_imports(body, bindings, requirements, imports)
        }
        CoreType::TypeFunctionParameter { .. } => {}
        CoreType::Named { name, arguments } => {
            let type_import = match (name.as_str(), arguments.len()) {
                ("List", 1) => runtime_type_import("std/prelude::List"),
                ("Effect", 3) => runtime_type_import("std/prelude::Effect"),
                _ => unambiguous_runtime_type(name, bindings),
            };
            if let Some(type_import) = type_import {
                push_unique(requirements, type_import.runtime_feature);
                push_type_import_unique(
                    imports,
                    TypeScriptTypeImport {
                        feature: type_import.runtime_feature.to_owned(),
                        local: safe_identifier(type_import.export_name),
                    },
                );
            }
            for argument in arguments {
                collect_type_imports(argument, bindings, requirements, imports);
            }
        }
        CoreType::ExternalNamed {
            canonical,
            arguments,
            ..
        } => {
            if let Some(type_import) = runtime_type_import(canonical) {
                push_unique(requirements, type_import.runtime_feature);
                push_type_import_unique(
                    imports,
                    TypeScriptTypeImport {
                        feature: type_import.runtime_feature.to_owned(),
                        local: safe_identifier(type_import.export_name),
                    },
                );
            }
            for argument in arguments {
                collect_type_imports(argument, bindings, requirements, imports);
            }
        }
        CoreType::Record { fields, .. } => {
            for field in fields {
                collect_type_imports(&field.type_ref, bindings, requirements, imports);
            }
        }
        CoreType::Tuple { elements } => {
            for element in elements {
                collect_type_imports(element, bindings, requirements, imports);
            }
        }
        CoreType::Function { parameter, result } => {
            collect_type_imports(parameter, bindings, requirements, imports);
            collect_type_imports(result, bindings, requirements, imports);
        }
        CoreType::RequirementMerge { operands } => {
            for operand in operands {
                collect_type_imports(operand, bindings, requirements, imports);
            }
        }
        CoreType::Hole => {}
    }
}

fn push_type_import_unique(imports: &mut Vec<TypeScriptTypeImport>, import: TypeScriptTypeImport) {
    if !imports
        .iter()
        .any(|existing| existing.feature == import.feature && existing.local == import.local)
    {
        imports.push(import);
    }
}

fn unambiguous_runtime_type(
    spelling: &str,
    bindings: &[ExternalTypeBinding],
) -> Option<crate::runtime_types::RuntimeTypeImport> {
    let mut canonical = None;
    let mut found = false;
    for binding in bindings
        .iter()
        .filter(|binding| binding.spelling == spelling)
    {
        found = true;
        match canonical {
            None => canonical = Some(binding.canonical.as_str()),
            Some(existing) if existing == binding.canonical => {}
            Some(_) => return None,
        }
    }
    canonical.and_then(runtime_type_import).or_else(|| {
        (!found && (spelling.starts_with("Js_") || spelling.starts_with("Js::")))
            .then(|| runtime_type_import_for_surface(spelling))
            .flatten()
    })
}

#[cfg(test)]
mod tests;
