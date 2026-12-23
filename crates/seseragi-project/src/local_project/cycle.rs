use super::{module_label, LocalProjectLoadError, SourceDiagnostics};
use crate::{import_specifier_range, LoadedModule, ModuleIdentity};
use seseragi_syntax::{
    parse_unlinked_module_interface, ByteRange, Diagnostic, DiagnosticArtifact, DiagnosticSeverity,
    RelatedDiagnostic,
};
use std::collections::BTreeMap;

/// Reports modules that import each other at the import that closes the
/// cycle: the one in the last module that leads back to the first.
pub(super) fn import_cycle<'a>(
    modules: Vec<ModuleIdentity>,
    module: impl Fn(&ModuleIdentity) -> (&'a LoadedModule, &'a BTreeMap<String, ModuleIdentity>),
) -> LocalProjectLoadError {
    let first = modules.first().expect("a cycle has at least one module");
    let last = modules.last().expect("a cycle has at least one module");
    let (loaded, dependencies) = module(last);
    let source_name = loaded.source_path().to_string_lossy().into_owned();
    let primary =
        parse_unlinked_module_interface(&source_name, module_label(last), loaded.source())
            .imports
            .into_iter()
            .find(|import| dependencies.get(&import.specifier) == Some(first))
            .map_or(ByteRange { start: 0, end: 0 }, |import| {
                import_specifier_range(loaded.source(), import.span)
            });
    let diagnostics = SourceDiagnostics {
        source: loaded.source().to_owned(),
        artifact: DiagnosticArtifact {
            schema: 1,
            source: source_name,
            position_encoding: "utf-8".to_owned(),
            diagnostics: vec![Diagnostic {
                id: "d1".to_owned(),
                code: "SES-N0103".to_owned(),
                severity: DiagnosticSeverity::Error,
                message_key: "module.import-cycle".to_owned(),
                primary,
                related: vec![RelatedDiagnostic {
                    source: None,
                    message: format!("this import closes the cycle {}", cycle_path(&modules)),
                    primary,
                }],
                fixes: Vec::new(),
                type_difference: None,
                inference_conflict: None,
            }],
        },
    };
    LocalProjectLoadError::ImportCycle {
        modules,
        diagnostics: Box::new(diagnostics),
    }
}

/// Every module of the cycle, ending with the first one again. Paths are
/// enough within one package; otherwise each one names its package.
pub(super) fn cycle_path(modules: &[ModuleIdentity]) -> String {
    let same_package = modules
        .windows(2)
        .all(|pair| pair[0].package() == pair[1].package());
    modules
        .iter()
        .chain(modules.first())
        .map(|module| {
            if same_package {
                format!("`{}`", module.path().as_str())
            } else {
                format!("`{}`", module_label(module))
            }
        })
        .collect::<Vec<_>>()
        .join(" -> ")
}
