use crate::typed::ConditionalIssue;
use seseragi_syntax::{ByteRange, Diagnostic, DiagnosticSeverity, RelatedDiagnostic};

use super::{
    type_difference::type_difference,
    type_labels::{type_label, type_label_pair, TypeScope},
};

pub(super) fn collect_conditional_diagnostics(
    issue: Option<&ConditionalIssue>,
    span: seseragi_syntax::ByteSpan,
    scope: &TypeScope,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let Some(issue) = issue else {
        return;
    };

    diagnostics.push(match issue {
        ConditionalIssue::ConditionNotBool {
            condition,
            actual,
            conflict,
        } => Diagnostic {
            inference_conflict: super::inference::saved_conflict(conflict.as_deref(), scope),
            type_difference: type_difference(
                &crate::TypedType::Named {
                    name: "Bool".to_owned(),
                    arguments: Vec::new(),
                },
                actual,
                scope,
            ),
            id: String::new(),
            code: "SES-T0101".to_owned(),
            severity: DiagnosticSeverity::Error,
            message_key: "if.condition-not-bool".to_owned(),
            primary: byte_range(*condition),
            related: vec![RelatedDiagnostic {
                source: None,
                message: format!("expected Bool, received {}", type_label(actual)),
                primary: byte_range(span),
            }],
            fixes: Vec::new(),
        },
        ConditionalIssue::BranchTypeMismatch {
            then_branch,
            else_branch,
            then_type,
            else_type,
            conflict,
        } => Diagnostic {
            inference_conflict: super::inference::saved_conflict(conflict.as_deref(), scope),
            type_difference: type_difference(then_type, else_type, scope),
            id: String::new(),
            code: "SES-T0101".to_owned(),
            severity: DiagnosticSeverity::Error,
            message_key: "if.branch-type-mismatch".to_owned(),
            primary: byte_range(*else_branch),
            related: vec![
                RelatedDiagnostic {
                    source: None,
                    message: format!(
                        "then branch has type {}",
                        type_label_pair(then_type, else_type, scope).0
                    ),
                    primary: byte_range(*then_branch),
                },
                RelatedDiagnostic {
                    source: None,
                    message: format!(
                        "else branch has type {}",
                        type_label_pair(then_type, else_type, scope).1
                    ),
                    primary: byte_range(*else_branch),
                },
            ],
            fixes: Vec::new(),
        },
    });
}

fn byte_range(span: seseragi_syntax::ByteSpan) -> ByteRange {
    ByteRange {
        start: span.start,
        end: span.end,
    }
}
