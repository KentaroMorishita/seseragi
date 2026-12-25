use crate::json_ops::runtime_json_operation_for_feature;
use crate::typescript::{OBSERVE_FOREIGN_TASK, UNINITIALIZED};
use crate::{
    bytes_ops::runtime_bytes_operation_for_feature,
    display_ops::runtime_display_dictionary_for_feature,
    effect_ops::runtime_effect_operation_for_feature, int_ops::runtime_int_operation_for_feature,
    iterator_ops::runtime_iterator_operation_for_feature,
    list_ops::runtime_list_operation_for_feature,
    numeric_ops::runtime_numeric_operation_for_feature,
    prelude_ops::runtime_prelude_dictionary_for_feature,
    provider_service_ops::runtime_provider_service_operation_for_feature,
    range_ops::runtime_range_operation_for_feature, regex_ops::runtime_regex_operation_for_feature,
    runtime_types::runtime_type_import_for_feature,
    signal_ops::runtime_signal_operation_for_feature,
    standard_ops::runtime_standard_operation_for_feature,
    stream_ops::runtime_stream_operation_for_feature, sum_ops::runtime_sum_constructor_for_feature,
    web_html_ops::runtime_web_html_operation_for_feature, TypeScriptModule,
};

pub(super) fn render_import_lines(module: &TypeScriptModule) -> Vec<String> {
    let mut lines = render_source_imports(module);
    // A leading `$` cannot be spelled by a source identifier, so a user binding
    // cannot shadow this mandatory ABI check (including through import aliases).
    lines.push("import { assertUnicodeVersion as $ssrg$assertUnicodeVersion } from \"@seseragi/runtime/unicode-version\"".to_owned());
    if !module.runtime_sources.is_empty() {
        lines.push(
            "import { atSource as $ssrg$atSource } from \"@seseragi/runtime/effect\"".to_owned(),
        );
        if crate::self_tail_sources::referenced_names(module).contains(OBSERVE_FOREIGN_TASK) {
            lines.push(format!(
                "import {{ observeForeignTask as {OBSERVE_FOREIGN_TASK} }} from \"@seseragi/runtime/foreign\""
            ));
        }
    }
    if crate::self_tail_sources::referenced_names(module).contains(UNINITIALIZED) {
        lines.push(format!(
            "import {{ uninitialized as {UNINITIALIZED} }} from \"@seseragi/runtime/effect\""
        ));
    }
    if module.functions.iter().any(|function| {
        let crate::TypeScriptFunction::ConstFunction {
            is_effect: true,
            name,
            constraints,
            parameters,
            body,
            ..
        } = function
        else {
            return false;
        };
        super::defers_effect_self_tail_calls(
            name,
            &super::evidence_parameters(parameters, 0, constraints),
            body,
        )
    }) {
        lines.push(
            "import { defer as $ssrg$deferTail } from \"@seseragi/runtime/effect\"".to_owned(),
        );
    }
    lines.extend(render_runtime_imports(module));
    lines
}

fn render_source_imports(module: &TypeScriptModule) -> Vec<String> {
    let mut lines = Vec::new();
    for import in &module.source_imports {
        if !import.reexports.is_empty() {
            let bindings = import
                .reexports
                .iter()
                .filter(|binding| {
                    // A TS value reexport also carries its merged type. Keep
                    // both Seseragi namespaces in the IR, but do not emit two
                    // specifiers for the very same constructor/type binding.
                    !binding.type_only
                        || !import.reexports.iter().any(|value| {
                            !value.type_only
                                && value.imported == binding.imported
                                && value.local == binding.local
                                && value.canonical == binding.canonical
                        })
                })
                .map(|binding| {
                    let kind = if binding.type_only { "type " } else { "" };
                    if binding.imported == binding.local {
                        format!("{kind}{}", binding.imported)
                    } else {
                        format!("{kind}{} as {}", binding.imported, binding.local)
                    }
                })
                .collect::<Vec<_>>()
                .join(", ");
            lines.push(format!(
                "export {{ {bindings} }} from {:?}",
                import.specifier
            ));
        }
        if !import.bindings.is_empty() {
            let bindings = import
                .bindings
                .iter()
                .map(|binding| {
                    let kind = if binding.type_only { "type " } else { "" };
                    if binding.imported == binding.local {
                        format!("{kind}{}", binding.imported)
                    } else {
                        format!("{kind}{} as {}", binding.imported, binding.local)
                    }
                })
                .collect::<Vec<_>>()
                .join(", ");
            lines.push(format!(
                "import {{ {bindings} }} from {:?}",
                import.specifier
            ));
        }
        if import.runtime_edge && !import.bindings.iter().any(|binding| !binding.type_only) {
            lines.push(format!("import {:?}", import.specifier));
        }
    }
    lines
}

fn render_runtime_imports(module: &TypeScriptModule) -> Vec<String> {
    let mut import_groups: Vec<(&str, Vec<String>)> = Vec::new();
    for import in &module.imports {
        let helper = runtime_effect_operation_for_feature(&import.feature)
            .map(|operation| (operation.module, operation.export_name))
            .or_else(|| {
                runtime_bytes_operation_for_feature(&import.feature)
                    .or_else(|| {
                        crate::text_ops::runtime_text_operation_for_feature(&import.feature)
                            .or_else(|| runtime_regex_operation_for_feature(&import.feature))
                    })
                    .map(|operation| (operation.module, operation.export_name))
                    .or_else(|| {
                        runtime_json_operation_for_feature(&import.feature)
                            .map(|operation| (operation.module, operation.export_name))
                    })
            })
            .or_else(|| {
                runtime_int_operation_for_feature(&import.feature)
                    .map(|operation| (operation.module, operation.export_name))
            })
            .or_else(|| {
                runtime_numeric_operation_for_feature(&import.feature)
                    .map(|operation| (operation.module, operation.export_name))
            })
            .or_else(|| {
                runtime_standard_operation_for_feature(&import.feature)
                    .map(|operation| (operation.module, operation.export_name))
            })
            .or_else(|| {
                runtime_stream_operation_for_feature(&import.feature)
                    .map(|operation| (operation.module, operation.export_name))
            })
            .or_else(|| {
                runtime_iterator_operation_for_feature(&import.feature)
                    .map(|operation| (operation.module, operation.export_name))
            })
            .or_else(|| {
                runtime_list_operation_for_feature(&import.feature)
                    .map(|operation| (operation.module, operation.export_name))
            })
            .or_else(|| {
                runtime_range_operation_for_feature(&import.feature)
                    .map(|operation| (operation.module, operation.export_name))
            })
            .or_else(|| {
                runtime_sum_constructor_for_feature(&import.feature)
                    .map(|constructor| (constructor.module, constructor.export_name))
            })
            .or_else(|| {
                runtime_display_dictionary_for_feature(&import.feature)
                    .map(|dictionary| (dictionary.module, dictionary.export_name))
            })
            .or_else(|| {
                runtime_prelude_dictionary_for_feature(&import.feature)
                    .map(|dictionary| (dictionary.module, dictionary.export_name))
            })
            .or_else(|| {
                runtime_web_html_operation_for_feature(&import.feature)
                    .map(|operation| (operation.module, operation.export_name))
            })
            .or_else(|| {
                runtime_signal_operation_for_feature(&import.feature)
                    .map(|operation| (operation.module, operation.export_name))
            })
            .or_else(|| {
                runtime_provider_service_operation_for_feature(&import.feature)
                    .map(|operation| (operation.module, operation.export_name))
            });
        if let Some((runtime_module, export_name)) = helper {
            push_grouped_import(
                &mut import_groups,
                runtime_module,
                format!("{export_name} as {}", import.local),
            );
        }
    }
    for import in &module.type_imports {
        if let Some(type_import) = runtime_type_import_for_feature(&import.feature) {
            push_grouped_import(
                &mut import_groups,
                type_import.module,
                format!("type {} as {}", type_import.export_name, import.local),
            );
        }
    }
    import_groups
        .into_iter()
        .map(|(module, specifiers)| {
            format!("import {{ {} }} from \"{module}\"", specifiers.join(", "))
        })
        .collect()
}

fn push_grouped_import<'a>(
    groups: &mut Vec<(&'a str, Vec<String>)>,
    module: &'a str,
    specifier: String,
) {
    if let Some((_, specifiers)) = groups.iter_mut().find(|(existing, _)| *existing == module) {
        specifiers.push(specifier);
    } else {
        groups.push((module, vec![specifier]));
    }
}

#[cfg(test)]
mod tests;
