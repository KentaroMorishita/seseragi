use seseragi_lowering::{GeneratedBundle, GeneratedDeprecation};
use seseragi_semantics::TypedModuleInterface;
use std::collections::BTreeMap;

/// Attach checked public metadata at the orchestration boundary. Deprecation
/// never participates in Core IR, runtime ABI, evidence or generated code.
///
/// `modules` maps a source name to its module. A notice names its source like
/// the source map does, so that an artifact never holds a path of the machine
/// that built it (spec 7.15). A reexported notice names the module that has
/// the declaration.
pub(crate) fn retain_deprecations(
    interface: &TypedModuleInterface,
    generated: &mut GeneratedBundle,
    modules: &BTreeMap<String, String>,
) {
    let mut entries = BTreeMap::new();
    for operator in &interface.operator_deprecations {
        let entry = GeneratedDeprecation {
            identity: operator.symbol(),
            namespace: "operator-implementation".to_owned(),
            name: operator.spelling.clone(),
            owner: Some(operator.instance.clone()),
            deprecation: operator.deprecation.clone(),
        };
        entries.insert(
            (
                entry.namespace.clone(),
                entry.name.clone(),
                entry.identity.clone(),
            ),
            entry,
        );
    }
    for namespace in &interface.namespace_deprecations {
        let entry = GeneratedDeprecation {
            identity: namespace.symbol.clone(),
            namespace: "namespace".to_owned(),
            name: namespace.name.clone(),
            owner: None,
            deprecation: namespace.deprecation.clone(),
        };
        entries.insert(
            (
                entry.namespace.clone(),
                entry.name.clone(),
                entry.identity.clone(),
            ),
            entry,
        );
    }
    for export in &interface.exports {
        if let Some(deprecation) = &export.deprecation {
            // Constructor exports never inherit their owner's notice.
            if export.constructor_of.is_none() {
                let entry = GeneratedDeprecation {
                    identity: export.symbol.clone(),
                    namespace: export.namespace.clone(),
                    name: export.name.clone(),
                    owner: None,
                    deprecation: deprecation.clone(),
                };
                entries.insert(
                    (
                        entry.namespace.clone(),
                        entry.name.clone(),
                        entry.identity.clone(),
                    ),
                    entry,
                );
            }
        }
        for method in &export.methods {
            if let Some(deprecation) = &method.deprecation {
                let entry = GeneratedDeprecation {
                    identity: format!("{}::{}", export.symbol, method.name),
                    namespace: "method".to_owned(),
                    name: method.name.clone(),
                    owner: Some(export.symbol.clone()),
                    deprecation: deprecation.clone(),
                };
                entries.insert(
                    (
                        entry.namespace.clone(),
                        entry.name.clone(),
                        entry.identity.clone(),
                    ),
                    entry,
                );
            }
        }
    }
    let mut entries = entries.into_values().collect::<Vec<_>>();
    for entry in &mut entries {
        let source = &mut entry.deprecation.source;
        *source = modules.get(&source_key(source)).map_or_else(
            || seseragi_project::runtime_source_path(source),
            |module| seseragi_lowering::source_uri(module),
        );
    }
    generated.metadata.deprecations.clone_from(&entries);
    generated.source_map.deprecations = entries;
}

/// The entries of `retain_deprecations`'s `modules`.
pub(crate) fn source_modules<'a>(
    modules: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> BTreeMap<String, String> {
    modules
        .into_iter()
        .map(|(source, module)| (source_key(source), module.to_owned()))
        .collect()
}

/// The frontend can spell the separators of a source name in its own way.
fn source_key(source: &str) -> String {
    source.replace('\\', "/")
}
