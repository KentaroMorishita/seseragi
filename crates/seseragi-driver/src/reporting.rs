use seseragi_source::LineIndex;
use seseragi_syntax::{DiagnosticArtifact, DiagnosticSeverity};

/// Renders the driver's structured diagnostics for a terminal surface.
///
/// LSP and WASM callers should consume [`DiagnosticArtifact`] directly. This
/// adapter exists so command-line frontends do not invent a second location
/// or severity policy.
pub fn render_terminal_diagnostics(artifact: &DiagnosticArtifact, source: &str) -> String {
    render_terminal_diagnostics_with_sources(artifact, source, |_| None)
}

/// Renders diagnostics like [`render_terminal_diagnostics`], and shows a place
/// in another source by its line and column when `read` returns that source.
pub fn render_terminal_diagnostics_with_sources(
    artifact: &DiagnosticArtifact,
    source: &str,
    read: impl Fn(&str) -> Option<String>,
) -> String {
    let lines = LineIndex::new(source);
    let mut rendered = String::new();
    for diagnostic in &artifact.diagnostics {
        let location = lines.locate(diagnostic.primary.start.min(source.len()));
        let severity = match diagnostic.severity {
            DiagnosticSeverity::Error => "error",
            DiagnosticSeverity::Warning => "warning",
            DiagnosticSeverity::Information => "info",
            DiagnosticSeverity::Hint => "hint",
        };
        rendered.push_str(&format!(
            "{}:{}:{}: {severity}[{}]: {}\n",
            artifact.source,
            location.line,
            location.column,
            diagnostic.code,
            diagnostic.message(),
        ));
        if let Some(line) = source.split('\n').nth(location.line.saturating_sub(1)) {
            rendered.push_str(&format!("  | {line}\n  | "));
            rendered.push_str(&" ".repeat(location.column.saturating_sub(1)));
            let end = lines.locate(diagnostic.primary.end.min(source.len()));
            let width = if end.line == location.line {
                end.column.saturating_sub(location.column).max(1)
            } else {
                1
            };
            rendered.push_str(&"^".repeat(width));
            if let Some(label) = diagnostic.labels().first() {
                rendered.push_str(&format!(" {}", label.message));
            }
            rendered.push('\n');
        }
        let (expected, actual) = diagnostic.expected_actual_types();
        if let Some(expected) = expected {
            rendered.push_str(&format!("  = expected: {expected}\n"));
        }
        if let Some(actual) = actual {
            rendered.push_str(&format!("  = actual: {actual}\n"));
        }
        if let Some(difference) = &diagnostic.type_difference {
            for entry in &difference.entries {
                rendered.push_str(&format!("  = diff: {}\n", entry.message));
            }
        }
        for note in diagnostic.notes() {
            rendered.push_str(&format!("  = note: {note}\n"));
        }
        for (index, related) in diagnostic.related.iter().enumerate() {
            if related.source.is_none() && index > 0 {
                // The first entry labels the primary span above. Later entries
                // in the same document point at other places in this source.
                let location = lines.locate(related.primary.start.min(source.len()));
                rendered.push_str(&format!(
                    "  = related: {}:{}:{}: {}\n",
                    artifact.source, location.line, location.column, related.message,
                ));
            }
            if let Some(related_source) = &related.source {
                if related_source == &artifact.source {
                    let location = lines.locate(related.primary.start.min(source.len()));
                    rendered.push_str(&format!(
                        "  = related: {related_source}:{}:{}: {}\n",
                        location.line, location.column, related.message,
                    ));
                } else if let Some(text) =
                    read(related_source).filter(|text| text.is_char_boundary(related.primary.start))
                {
                    let location = LineIndex::new(&text).locate(related.primary.start);
                    rendered.push_str(&format!(
                        "  = related: {related_source}:{}:{}: {}\n",
                        location.line, location.column, related.message,
                    ));
                } else {
                    // Without the text, keep the byte range rather than
                    // inventing a line.
                    rendered.push_str(&format!(
                        "  = related: {related_source}:bytes {}..{}: {}\n",
                        related.primary.start, related.primary.end, related.message,
                    ));
                }
            }
        }
        for help in diagnostic.helps() {
            rendered.push_str(&format!("  = help: {help}\n"));
        }
    }
    rendered
}

#[cfg(test)]
mod tests {
    use super::render_terminal_diagnostics;
    use seseragi_syntax::parse_diagnostics;

    #[test]
    fn renders_source_ranges_through_the_shared_line_index() {
        let source = "pub let answer: Int =\n";
        let diagnostics = parse_diagnostics("app.ssrg", source);
        let rendered = render_terminal_diagnostics(&diagnostics, source);

        assert!(rendered.starts_with("app.ssrg:1:"));
        assert!(rendered.contains("error[SES-"));
        assert!(rendered.contains("Expected an expression here"));
        assert!(!rendered.contains("parser.expected-expression"));
        assert!(rendered.contains("pub let answer: Int ="));
        assert!(rendered.contains("= help:"));
    }

    #[test]
    fn renders_structured_function_types_without_collapsing_them() {
        let source =
            "fn add left: Int -> right: Int -> Int = left + right\nfn use value: Int -> Int = add value\n";
        let diagnostics = seseragi_semantics::semantic_diagnostics("app.ssrg", source);
        let rendered = render_terminal_diagnostics(&diagnostics, source);

        assert!(rendered.contains("declared Int, body produces Int -> Int"));
        assert!(rendered.contains("= actual: Int -> Int"));
        assert!(!rendered.contains("body produces function"));
    }

    #[test]
    fn renders_shared_structured_type_difference_entries() {
        let source = concat!(
            "fn accept value: { name: String, score: Int } -> Int = value.score\n",
            "pub fn main -> Int = accept { name: \"Mio\", extra: True }\n",
        );
        let diagnostics = seseragi_semantics::semantic_diagnostics("app.ssrg", source);
        let rendered = render_terminal_diagnostics(&diagnostics, source);

        assert!(rendered.contains("= diff: score is missing; expected Int"));
        assert!(rendered.contains("= diff: extra is extra; actual type is Bool"));
    }

    #[test]
    fn renders_each_failure_of_a_compact_failure_conflict_at_its_own_line() {
        let source = concat!(
            "type E1 = | A1\n",
            "type E2 = | A2\n",
            "effect fn f1 -> Unit fails E1 = fail A1\n",
            "effect fn f2 -> Unit fails E2 = fail A2\n",
            "effect fn both = do {\n",
            "  f1 ()\n",
            "  f2 ()\n",
            "}\n",
        );
        let diagnostics = seseragi_semantics::semantic_diagnostics("app.ssrg", source);
        let rendered = render_terminal_diagnostics(&diagnostics, source);

        assert!(
            rendered.contains("app.ssrg:7:3: error[SES-E0001]"),
            "{rendered}"
        );
        assert!(
            rendered.contains("^^^^^ operation can fail with E2"),
            "{rendered}"
        );
        assert!(
            rendered.contains("= related: app.ssrg:6:3: operation can fail with E1"),
            "{rendered}"
        );
    }
}
