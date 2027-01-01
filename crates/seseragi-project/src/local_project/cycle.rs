use super::{module_label, LocalProjectLoadError, SourceDiagnostics};
use crate::{import_specifier_range, LoadedModule, ModuleIdentity};
use seseragi_syntax::{parse_unlinked_module_interface, ByteRange};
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
    let primary = closing_import(last, loaded.source(), |specifier| {
        dependencies.get(specifier) == Some(first)
    })
    .unwrap_or(ByteRange { start: 0, end: 0 });
    let diagnostics = SourceDiagnostics::error(
        loaded.source_path(),
        loaded.source(),
        primary,
        "SES-N0103",
        "module.import-cycle",
        format!("this import closes the cycle {}", cycle_path(&modules)),
    );
    LocalProjectLoadError::ImportCycle {
        modules,
        diagnostics: Box::new(diagnostics),
    }
}

/// The specifier in the last module of a cycle that leads to the first one.
pub(crate) fn closing_import(
    last: &ModuleIdentity,
    source: &str,
    leads_to_first: impl Fn(&str) -> bool,
) -> Option<ByteRange> {
    parse_unlinked_module_interface(last.path().as_str(), module_label(last), source)
        .imports
        .into_iter()
        .find(|import| leads_to_first(&import.specifier))
        .map(|import| import_specifier_range(source, import.span))
}

/// Every module of the cycle, ending with the first one again. Paths are
/// enough within one package; otherwise each one names its package.
pub(crate) fn cycle_path(modules: &[ModuleIdentity]) -> String {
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
