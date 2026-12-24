use crate::typed::RangeIssue;
use seseragi_syntax::{ByteRange, ByteSpan, Diagnostic, DiagnosticSeverity, RelatedDiagnostic};

use super::type_labels::{type_label, TypeScope};

pub(super) fn collect_range_diagnostic(
    issue: Option<&RangeIssue>,
    declaration: ByteSpan,
    scope: &TypeScope,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let Some(issue) = issue else {
        return;
    };
    diagnostics.push(range_diagnostic(issue, declaration, scope));
}

pub(super) fn range_diagnostic(
    issue: &RangeIssue,
    declaration: ByteSpan,
    scope: &TypeScope,
) -> Diagnostic {
    Diagnostic {
        type_difference: None,
        inference_conflict: super::inference::saved_conflict(Some(&issue.conflict), scope),
        id: String::new(),
        code: "SES-T0101".to_owned(),
        severity: DiagnosticSeverity::Error,
        message_key: "range.endpoint-not-int".to_owned(),
        primary: byte_range(issue.conflict.actual.1),
        related: vec![RelatedDiagnostic {
            source: None,
            message: format!(
                "range {} must be Int, received {}",
                issue.position,
                type_label(&issue.actual)
            ),
            primary: byte_range(declaration),
        }],
        fixes: Vec::new(),
    }
}

fn byte_range(span: ByteSpan) -> ByteRange {
    ByteRange {
        start: span.start,
        end: span.end,
    }
}

#[cfg(test)]
mod tests {
    use crate::semantic_diagnostics;

    #[test]
    fn reports_non_int_range_endpoints() {
        for source in [
            "pub fn bad -> Range<Int> = \"one\"..10\n",
            "pub fn bad -> Range<Int> = 1..=\"ten\"\n",
        ] {
            let artifact = semantic_diagnostics("range-endpoint.ssrg", source);

            assert_eq!(artifact.diagnostics.len(), 1, "{artifact:#?}");
            assert_eq!(artifact.diagnostics[0].code, "SES-T0101");
            assert_eq!(
                artifact.diagnostics[0].message_key,
                "range.endpoint-not-int"
            );
        }
    }
}
