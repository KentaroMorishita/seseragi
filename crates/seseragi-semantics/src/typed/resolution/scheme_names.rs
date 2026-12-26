//! Type parameters of imported signatures that share a name with a type.
//!
//! While a call is checked, a type parameter that nothing has fixed yet can be
//! known by its name alone. When the module has a type of that name, such as
//! `type E` next to `flatMap`, whose signature names a parameter `E`, the
//! parameter would be read as that type.
//!
//! The names inside an imported signature mean nothing to the module, so such
//! a parameter gets another name before any call is checked.

use std::collections::{BTreeMap, BTreeSet};

use crate::typed::functions::{substitute_type_parameters, TopLevelPureFunction};
use crate::typed::semantic_types::constructors::{is_module_type, open_parameter_name};
use crate::typed::semantic_types::{SemanticTypeKey, SemanticValueType};
use crate::{ResolvedModule, SymbolId, SymbolKind, TypedType};

pub(super) fn keep_apart_from_module_types(
    resolved: &ResolvedModule,
    callables: &mut BTreeMap<SymbolId, TopLevelPureFunction>,
) {
    let types = resolved
        .symbols
        .iter()
        .filter(|symbol| is_module_type(symbol))
        .map(|symbol| symbol.spelling.as_str())
        .collect::<BTreeSet<_>>();
    if types.is_empty() {
        return;
    }
    let imported = resolved
        .imports
        .iter()
        .map(|import| import.symbol)
        .chain(
            resolved
                .symbols
                .iter()
                .filter(|symbol| symbol.kind == SymbolKind::Prelude)
                .map(|symbol| symbol.id),
        )
        .collect::<BTreeSet<_>>();
    for symbol in imported {
        if let Some(callable) = callables.get_mut(&symbol) {
            rename_parameters(callable, &types);
        }
    }
}

fn rename_parameters(callable: &mut TopLevelPureFunction, types: &BTreeSet<&str>) {
    let mut taken = callable
        .type_parameters
        .iter()
        .map(|parameter| parameter.name.clone())
        .collect::<BTreeSet<_>>();
    let mut names = BTreeMap::new();
    for parameter in &mut callable.type_parameters {
        if !types.contains(parameter.name.as_str()) {
            continue;
        }
        let name = (1..)
            .map(|index| open_parameter_name(&parameter.name, index))
            .find(|name| !types.contains(name.as_str()) && !taken.contains(name))
            .expect("there is always another number");
        taken.insert(name.clone());
        let renamed = TypedType::Named {
            name: name.clone(),
            arguments: Vec::new(),
        };
        names.insert(std::mem::replace(&mut parameter.name, name), renamed);
    }
    if names.is_empty() {
        return;
    }
    let types = callable
        .parameters
        .iter_mut()
        .chain([&mut callable.result])
        .chain(
            callable
                .constraints
                .iter_mut()
                .flat_map(|constraint| &mut constraint.arguments),
        );
    for type_ref in types {
        *type_ref = substitute_type_parameters(type_ref, &names);
    }
    for key in callable
        .semantic_parameters
        .iter_mut()
        .chain([&mut callable.semantic_result])
    {
        rename_key(key, &names);
    }
}

fn rename_value(value: &mut SemanticValueType, names: &BTreeMap<String, TypedType>) {
    value.type_ref = substitute_type_parameters(&value.type_ref, names);
    rename_key(&mut value.key, names);
}

fn rename_key(key: &mut SemanticTypeKey, names: &BTreeMap<String, TypedType>) {
    match key {
        SemanticTypeKey::SchemeParameter(name) => {
            if let Some(TypedType::Named { name: renamed, .. }) = names.get(name) {
                name.clone_from(renamed);
            }
        }
        SemanticTypeKey::TypeFunction { body, .. } => rename_value(body, names),
        SemanticTypeKey::Application {
            constructor,
            arguments,
        } => {
            rename_value(constructor, names);
            arguments
                .iter_mut()
                .for_each(|argument| rename_value(argument, names));
        }
        SemanticTypeKey::NamedGeneric { name, arguments } => {
            if let Some(TypedType::Named { name: renamed, .. }) = names.get(name) {
                name.clone_from(renamed);
            }
            arguments
                .iter_mut()
                .for_each(|argument| rename_value(argument, names));
        }
        SemanticTypeKey::Adt { arguments, .. }
        | SemanticTypeKey::Struct { arguments, .. }
        | SemanticTypeKey::ExternalNominal { arguments, .. }
        | SemanticTypeKey::RequirementMerge(arguments) => arguments
            .iter_mut()
            .for_each(|argument| rename_value(argument, names)),
        SemanticTypeKey::Tuple(keys) => keys.iter_mut().for_each(|key| rename_key(key, names)),
        SemanticTypeKey::Record(fields) => fields
            .values_mut()
            .for_each(|field| rename_value(field, names)),
        SemanticTypeKey::Function { parameter, result } => {
            rename_value(parameter, names);
            rename_value(result, names);
        }
        SemanticTypeKey::TypeParameter(_) | SemanticTypeKey::Other | SemanticTypeKey::Invalid => {}
    }
}
