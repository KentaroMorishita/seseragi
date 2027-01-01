use seseragi_lowering::GeneratedModule;
use seseragi_semantics::TypedModuleInterface;
use seseragi_syntax::{InterfaceInstance, InterfaceType};

use super::model::{DictionaryImport, EffectEntryContract, FailureRenderer};
use super::standard_types::reject_shadowed_standard_failure;

pub(super) mod project;

const RUNTIME_SHOW_MODULE: &str = "@seseragi/runtime/show";

pub(crate) fn resolve_effect_entry_contract(
    interface: &TypedModuleInterface,
    failure: &InterfaceType,
    generated_module: &GeneratedModule,
    entry_module_specifier: &str,
) -> Result<EffectEntryContract, String> {
    // A public local type owns its spelling. Resolve it before considering the
    // standard prelude names so `type ConsoleError ...` cannot silently pick
    // the host ConsoleError dictionary.
    if let Some(type_identity) = local_type_identity(interface, failure) {
        return resolve_local_show_dictionary(
            interface,
            failure,
            generated_module,
            type_identity,
            entry_module_specifier,
        );
    }

    reject_shadowed_standard_failure(interface, failure)?;

    if is_never(failure) {
        return Ok(EffectEntryContract {
            failure_renderer: FailureRenderer::Never,
        });
    }

    if let Some(dictionary) = standard_show_dictionary(failure) {
        return Ok(EffectEntryContract {
            failure_renderer: FailureRenderer::Show { dictionary },
        });
    }

    Err(format!(
        "execution Effect failure {} does not resolve to a concrete local or standard Show type",
        canonical_type_spelling(failure)
    ))
}

fn resolve_local_show_dictionary(
    interface: &TypedModuleInterface,
    failure: &InterfaceType,
    generated_module: &GeneratedModule,
    type_identity: String,
    entry_module_specifier: &str,
) -> Result<EffectEntryContract, String> {
    let selected = selected_show_instances(interface, failure).collect::<Vec<_>>();
    match selected.len() {
        1 => {}
        0 => {
            return Err(format!(
                "execution Effect failure {} requires a selected Show instance",
                canonical_type_spelling(failure)
            ));
        }
        count => {
            return Err(format!(
                "execution Effect failure {} has {count} selected Show instances; expected exactly one",
                canonical_type_spelling(failure)
            ));
        }
    }

    let matching = generated_module
        .instances
        .iter()
        .filter(|instance| {
            instance.trait_name == "Show"
                && instance.type_identity.as_deref() == Some(type_identity.as_str())
        })
        .collect::<Vec<_>>();
    let metadata = match matching.as_slice() {
        [metadata] => *metadata,
        [] => {
            return Err(format!(
                "compiled generated-module.json is missing the Show dictionary for {type_identity}"
            ));
        }
        _ => {
            return Err(format!(
                "compiled generated-module.json has duplicate Show dictionaries for {type_identity}"
            ));
        }
    };
    let dictionary_export = metadata.dictionary_export.as_str();
    if !valid_typescript_identifier(dictionary_export) {
        return Err(
            format!(
                "compiled generated-module.json Show dictionary for {type_identity} has an invalid dictionaryExport"
            ),
        );
    }

    Ok(EffectEntryContract {
        failure_renderer: FailureRenderer::Show {
            dictionary: DictionaryImport {
                module: entry_module_specifier.to_owned(),
                export: dictionary_export.to_owned(),
            },
        },
    })
}

fn standard_show_dictionary(failure: &InterfaceType) -> Option<DictionaryImport> {
    let export = match standard_failure_name(failure)? {
        "Int" => "intShow",
        "String" => "stringShow",
        "ConsoleError" => "consoleErrorShow",
        "StdinError" => "stdinErrorShow",
        _ => return None,
    };
    Some(DictionaryImport {
        module: RUNTIME_SHOW_MODULE.to_owned(),
        export: export.to_owned(),
    })
}

fn selected_show_instances<'a>(
    interface: &'a TypedModuleInterface,
    failure: &'a InterfaceType,
) -> impl Iterator<Item = &'a InterfaceInstance> {
    interface
        .instances
        .iter()
        .map(|instance| &**instance)
        .filter(move |instance| {
            instance.trait_name == "Show"
                && matches!(
                    &instance.head,
                    InterfaceType::Apply {
                        constructor,
                        arguments,
                    } if constructor == "Show"
                        && arguments.len() == 1
                        && local_head_matches(interface, failure, &arguments[0])
                )
        })
}

fn local_head_matches(
    interface: &TypedModuleInterface,
    failure: &InterfaceType,
    head: &InterfaceType,
) -> bool {
    if head == failure {
        return true;
    }
    match (
        local_type_identity(interface, failure),
        local_type_identity(interface, head),
    ) {
        (Some(failure), Some(head)) => failure == head,
        _ => false,
    }
}

fn local_type_identity(
    interface: &TypedModuleInterface,
    failure: &InterfaceType,
) -> Option<String> {
    match failure {
        InterfaceType::Named { name, arguments } if arguments.is_empty() => interface
            .exports
            .iter()
            .find(|export| export.namespace == "type" && export.name == *name)
            .map(|export| export.symbol.clone()),
        InterfaceType::ExternalNamed {
            canonical,
            provider_module,
            provider_export,
            arguments,
            ..
        } if arguments.is_empty() && provider_module == &interface.module => interface
            .exports
            .iter()
            .find(|export| {
                export.namespace == "type"
                    && export.symbol == *canonical
                    && export.name == *provider_export
            })
            .map(|export| export.symbol.clone()),
        _ => None,
    }
}

fn is_never(type_ref: &InterfaceType) -> bool {
    standard_failure_name(type_ref) == Some("Never")
}

fn standard_failure_name(type_ref: &InterfaceType) -> Option<&str> {
    match type_ref {
        InterfaceType::Named { name, arguments } if arguments.is_empty() => Some(name),
        InterfaceType::ExternalNamed {
            canonical,
            provider_module,
            provider_export,
            arguments,
            ..
        } if arguments.is_empty()
            && (provider_module == "std/prelude"
                || (provider_module == "std/console" && provider_export == "ConsoleError")
                || (provider_module == "std/stdin" && provider_export == "StdinError"))
            && canonical == &format!("std/prelude::{provider_export}") =>
        {
            Some(provider_export)
        }
        _ => None,
    }
}

fn canonical_type_spelling(type_ref: &InterfaceType) -> String {
    match type_ref {
        InterfaceType::TypeFunction { .. } | InterfaceType::TypeFunctionParameter { .. } => {
            seseragi_semantics::TypeDocument::from_interface_type(type_ref)
                .render(Default::default())
        }
        InterfaceType::Named { name, arguments }
        | InterfaceType::ExternalNamed {
            name, arguments, ..
        }
        | InterfaceType::Apply {
            constructor: name,
            arguments,
        } => {
            if arguments.is_empty() {
                name.clone()
            } else {
                format!(
                    "{name}<{}>",
                    arguments
                        .iter()
                        .map(canonical_type_spelling)
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            }
        }
        InterfaceType::Tuple { elements } => format!(
            "({})",
            elements
                .iter()
                .map(canonical_type_spelling)
                .collect::<Vec<_>>()
                .join(", ")
        ),
        InterfaceType::Function { .. } => "<function>".to_owned(),
        InterfaceType::Record { .. } => "<record>".to_owned(),
        InterfaceType::RequirementMerge { operands } => operands
            .iter()
            .map(canonical_type_spelling)
            .collect::<Vec<_>>()
            .join(" & "),
        InterfaceType::TypeConstructor { name, .. } => name.clone(),
        InterfaceType::Hole => "_".to_owned(),
    }
}

fn valid_typescript_identifier(name: &str) -> bool {
    let mut characters = name.chars();
    let Some(first) = characters.next() else {
        return false;
    };
    (first == '_' || first == '$' || first.is_ascii_alphabetic())
        && characters.all(|character| {
            character == '_' || character == '$' || character.is_ascii_alphanumeric()
        })
}

#[cfg(test)]
mod tests;
