use seseragi_project::{closest_standard_module, LinkError};
use seseragi_syntax::{
    lex, ByteRange, ByteSpan, Diagnostic, DiagnosticArtifact, DiagnosticEdit, DiagnosticFix,
    DiagnosticSeverity, RelatedDiagnostic, TokenKind,
};

/// Reports the imports that do not link. The primary range of an unresolved
/// module is its specifier; any other error points at the imported name.
pub(super) fn append_link_diagnostics(
    errors: Vec<LinkError>,
    source: &str,
    artifact: &mut DiagnosticArtifact,
) {
    for error in errors {
        let mut diagnostic = link_diagnostic(error, source);
        // A name that is both a type and a value fails once per namespace.
        if artifact.diagnostics.iter().any(|reported| {
            reported.code == diagnostic.code
                && reported.message_key == diagnostic.message_key
                && reported.primary == diagnostic.primary
        }) {
            continue;
        }
        diagnostic.id = format!("d{}", artifact.diagnostics.len() + 1);
        artifact.diagnostics.push(diagnostic);
    }
}

fn link_diagnostic(error: LinkError, source: &str) -> Diagnostic {
    let mut primary = byte_range(error.origin());
    let mut replacement = None;
    let (code, message_key, label) = match error {
        LinkError::UnresolvedSpecifier { specifier, origin } => {
            primary = specifier_range(source, origin);
            let label = specifier.starts_with("std/").then(|| {
                replacement = closest_standard_module(&specifier).map(|module| {
                    // The quotes around the specifier stay.
                    let written = ByteRange {
                        start: primary.start + 1,
                        end: primary.end - 1,
                    };
                    (written, module)
                });
                format!("there is no standard module `{specifier}`")
            });
            ("SES-N0104", "module.specifier-unresolved", label)
        }
        LinkError::UnavailableStandardModule { origin, .. } => {
            primary = specifier_range(source, origin);
            ("SES-N0104", "module.standard-unavailable", None)
        }
        LinkError::MissingExport {
            specifier,
            name,
            suggestion,
            exported_by,
            ..
        } => {
            replacement = suggestion.map(|name| (primary, name));
            let mut label = format!("`{specifier}` has no export `{name}`");
            if let Some(module) = exported_by {
                label.push_str(&format!("; `{module}` exports it"));
            }
            ("SES-N0104", "module.export-unresolved", Some(label))
        }
        LinkError::PrivateExport {
            specifier, name, ..
        } => (
            "SES-N0102",
            "module.private-symbol",
            Some(format!("`{name}` is private to `{specifier}`")),
        ),
        LinkError::DuplicateImport { local_name, .. } => (
            "SES-N0101",
            "module.import-ambiguous",
            Some(format!(
                "`{local_name}` is already declared or imported in this module"
            )),
        ),
        LinkError::MissingNamespaceAlias { .. } | LinkError::UnsupportedImportNamespace { .. } => {
            ("SES-N0104", "module.import-unsupported", None)
        }
    };
    Diagnostic {
        type_difference: None,
        id: String::new(),
        code: code.to_owned(),
        severity: DiagnosticSeverity::Error,
        message_key: message_key.to_owned(),
        primary,
        related: label
            .into_iter()
            .map(|message| RelatedDiagnostic {
                source: None,
                message,
                primary,
            })
            .collect(),
        fixes: replacement
            .into_iter()
            .map(|(range, replacement)| DiagnosticFix {
                title: format!("Replace with `{replacement}`"),
                edits: vec![DiagnosticEdit { range, replacement }],
            })
            .collect(),
    }
}

/// The quoted specifier, which ends the import declaration at `import`.
fn specifier_range(source: &str, import: ByteSpan) -> ByteRange {
    source
        .get(import.start..import.end)
        .and_then(|written| {
            lex("", written)
                .tokens
                .into_iter()
                .rfind(|token| token.kind == TokenKind::LiteralString)
        })
        .map_or(byte_range(import), |token| ByteRange {
            start: import.start + token.start,
            end: import.start + token.end,
        })
}

const fn byte_range(span: ByteSpan) -> ByteRange {
    ByteRange {
        start: span.start,
        end: span.end,
    }
}
