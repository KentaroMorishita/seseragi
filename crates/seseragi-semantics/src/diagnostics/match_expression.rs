use crate::typed::MatchIssue;
use seseragi_syntax::{ByteRange, Diagnostic, DiagnosticSeverity, RelatedDiagnostic};

use super::{
    type_difference::type_difference,
    type_labels::{type_label, type_label_pair, TypeScope},
};

pub(super) fn collect_match_diagnostics(
    issues: &[MatchIssue],
    scope: &TypeScope,
    diagnostics: &mut Vec<Diagnostic>,
) {
    diagnostics.extend(issues.iter().map(|issue| diagnostic(issue, scope)));
}

pub(super) fn diagnostic(issue: &MatchIssue, scope: &TypeScope) -> Diagnostic {
    match issue {
        MatchIssue::CoverageLimit { expression } => Diagnostic {
            type_difference: None,
            inference_conflict: None,
            id: String::new(),
            code: "SES-T0303".to_owned(),
            severity: DiagnosticSeverity::Error,
            message_key: "match.coverage-limit".to_owned(),
            primary: byte_range(*expression),
            related: Vec::new(),
            fixes: Vec::new(),
        },
        MatchIssue::PatternMismatch {
            pattern,
            message,
            conflict,
        } => Diagnostic {
            type_difference: None,
            inference_conflict: conflict
                .as_ref()
                .and_then(|origin| super::inference::pattern_conflict(*pattern, origin, scope)),
            id: String::new(),
            code: "SES-T0101".to_owned(),
            severity: DiagnosticSeverity::Error,
            message_key: "match.pattern-type-mismatch".to_owned(),
            primary: byte_range(*pattern),
            related: vec![RelatedDiagnostic {
                source: None,
                message: message.clone(),
                primary: byte_range(*pattern),
            }],
            fixes: Vec::new(),
        },
        MatchIssue::GuardNotBool {
            guard,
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
            message_key: "match.guard-not-bool".to_owned(),
            primary: byte_range(*guard),
            related: vec![RelatedDiagnostic {
                source: None,
                message: format!("expected Bool, received {}", type_label(actual)),
                primary: byte_range(*guard),
            }],
            fixes: Vec::new(),
        },
        MatchIssue::BranchTypeMismatch {
            expected_branch,
            actual_branch,
            expected,
            actual,
            conflict,
        } => Diagnostic {
            inference_conflict: super::inference::saved_conflict(conflict.as_deref(), scope),
            type_difference: type_difference(expected, actual, scope),
            id: String::new(),
            code: "SES-T0101".to_owned(),
            severity: DiagnosticSeverity::Error,
            message_key: "match.branch-type-mismatch".to_owned(),
            primary: byte_range(*actual_branch),
            related: vec![
                RelatedDiagnostic {
                    source: None,
                    message: format!(
                        "first branch has type {}",
                        type_label_pair(expected, actual, scope).0
                    ),
                    primary: byte_range(*expected_branch),
                },
                RelatedDiagnostic {
                    source: None,
                    message: format!(
                        "this branch has type {}",
                        type_label_pair(expected, actual, scope).1
                    ),
                    primary: byte_range(*actual_branch),
                },
            ],
            fixes: Vec::new(),
        },
        MatchIssue::NonExhaustive {
            expression,
            missing,
            more_missing,
        } => Diagnostic {
            type_difference: None,
            inference_conflict: None,
            id: String::new(),
            code: "SES-T0301".to_owned(),
            severity: DiagnosticSeverity::Error,
            message_key: "match.non-exhaustive".to_owned(),
            primary: byte_range(*expression),
            related: vec![RelatedDiagnostic {
                source: None,
                message: format!(
                    "missing patterns: {}{}",
                    missing
                        .iter()
                        .map(|pattern| pattern.text.as_str())
                        .collect::<Vec<_>>()
                        .join(", "),
                    if *more_missing { ", and more" } else { "" }
                ),
                primary: byte_range(*expression),
            }],
            fixes: super::match_arms::fixes(*expression, missing, *more_missing),
        },
        MatchIssue::Unreachable { arm } => Diagnostic {
            type_difference: None,
            inference_conflict: None,
            id: String::new(),
            code: "SES-T0302".to_owned(),
            severity: DiagnosticSeverity::Error,
            message_key: "match.unreachable-arm".to_owned(),
            primary: byte_range(*arm),
            related: Vec::new(),
            fixes: Vec::new(),
        },
    }
}

fn byte_range(span: seseragi_syntax::ByteSpan) -> ByteRange {
    ByteRange {
        start: span.start,
        end: span.end,
    }
}
