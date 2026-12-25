use crate::typed::FunctionBodyIssue;
use seseragi_syntax::{ByteRange, Diagnostic, DiagnosticSeverity, RelatedDiagnostic};

use super::{
    inference::{explained_conflict, Side},
    type_difference::type_difference,
    type_labels::{type_label_pair, TypeScope},
};

pub(super) fn collect_function_body_diagnostics(
    issue: Option<&FunctionBodyIssue>,
    span: seseragi_syntax::ByteSpan,
    scope: &TypeScope,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let Some(FunctionBodyIssue {
        annotation,
        body,
        expected,
        actual,
        explained,
    }) = issue
    else {
        return;
    };

    let (expected_label, actual_label) = type_label_pair(expected, actual, scope);
    diagnostics.push(Diagnostic {
        type_difference: type_difference(expected, actual, scope),
        inference_conflict: Some(explained_conflict(
            Side::new("annotation", *annotation, explained.expected()),
            Side::new("body", *body, explained.actual()),
            explained.uses(),
            scope,
        )),
        id: String::new(),
        code: "SES-T0101".to_owned(),
        severity: DiagnosticSeverity::Error,
        message_key: "function.return-type-mismatch".to_owned(),
        primary: byte_range(*body),
        related: vec![RelatedDiagnostic {
            source: None,
            message: format!("declared {expected_label}, body produces {actual_label}"),
            primary: byte_range(span),
        }],
        fixes: Vec::new(),
    });
}

fn byte_range(span: seseragi_syntax::ByteSpan) -> ByteRange {
    ByteRange {
        start: span.start,
        end: span.end,
    }
}
