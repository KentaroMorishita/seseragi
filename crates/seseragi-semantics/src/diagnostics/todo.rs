use crate::{ResolvedModule, SymbolKind, SymbolNamespace};
use seseragi_syntax::{ByteRange, Diagnostic, DiagnosticSeverity};

/// Every reference to the standard `todo` keeps the module from building
/// (spec 9.1). A local binding named `todo` shadows it and is not reported.
pub(super) fn collect_todo_diagnostics(
    resolved: &ResolvedModule,
    diagnostics: &mut Vec<Diagnostic>,
) {
    for reference in &resolved.references {
        if reference.namespace != SymbolNamespace::Value {
            continue;
        }
        let is_standard_todo = reference
            .target
            .and_then(|target| resolved.symbols.iter().find(|symbol| symbol.id == target))
            .is_some_and(|symbol| {
                symbol.kind == SymbolKind::Prelude
                    && symbol.canonical.as_deref() == Some("std/prelude::todo")
            });
        if !is_standard_todo {
            continue;
        }
        diagnostics.push(Diagnostic {
            type_difference: None,
            inference_conflict: None,
            id: String::new(),
            code: "SES-T0001".to_owned(),
            severity: DiagnosticSeverity::Error,
            message_key: "todo.placeholder".to_owned(),
            primary: ByteRange {
                start: reference.origin.start,
                end: reference.origin.end,
            },
            related: Vec::new(),
            fixes: Vec::new(),
        });
    }
}
