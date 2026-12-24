use crate::typed::{analyze_effect_function, EffectFunctionIssue, MonadDoIssue, TypedResolution};
use seseragi_syntax::{
    ByteRange, ByteSpan, Diagnostic, DiagnosticSeverity, RelatedDiagnostic, SurfaceDecl, Token,
};

use super::{
    inference::{conflict, Side},
    type_difference::type_difference,
    type_labels::{type_label, type_label_pair, TypeScope},
};

pub(super) fn collect_effect_fn_diagnostics(
    declaration: &SurfaceDecl,
    tokens: &[Token],
    resolution: &TypedResolution<'_>,
    scope: &TypeScope,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let SurfaceDecl::EffectFn { span, .. } = declaration else {
        return;
    };
    let issues = analyze_effect_function(declaration, tokens, resolution);
    let failed_binds = issues
        .iter()
        .filter_map(|issue| match issue {
            EffectFunctionIssue::BindValueNotEffect { primary, .. }
            // The value may stand in a `<-` of a nested do block.
            | EffectFunctionIssue::MonadDo(MonadDoIssue::ConstructorMismatch {
                expression: primary,
                ..
            }) => Some(*primary),
            _ => None,
        })
        .collect::<Vec<_>>();
    diagnostics.extend(issues.into_iter().map(|issue| {
        let may_use_a_bind = matches!(
            issue,
            EffectFunctionIssue::Call(_) | EffectFunctionIssue::MonadDo(_)
        );
        let diagnostic = diagnostic_from_issue(issue, *span, scope);
        if may_use_a_bind && !failed_binds.is_empty() {
            scope
                .undetermined
                .note_beside_failed_binds(&diagnostic, &failed_binds);
        }
        diagnostic
    }));
}

pub(super) fn diagnostic_from_issue(
    issue: EffectFunctionIssue,
    function: ByteSpan,
    scope: &TypeScope,
) -> Diagnostic {
    let type_origins = undetermined_type_origins(&issue, scope);
    let diagnostic = diagnostic(issue, function, scope);
    if let Some(origins) = type_origins {
        let primary = ByteSpan {
            start: diagnostic.primary.start,
            end: diagnostic.primary.end,
        };
        scope
            .undetermined
            .note_from(primary, &diagnostic.message_key, origins);
    }
    diagnostic
}

/// Where the types of `issue` come from, when it fails only where inference
/// could not determine a type. Such an error may follow from another one.
fn undetermined_type_origins(
    issue: &EffectFunctionIssue,
    scope: &TypeScope,
) -> Option<Vec<ByteSpan>> {
    let undetermined = &scope.undetermined;
    match issue {
        EffectFunctionIssue::DoStatementNotEffect { primary, actual }
        | EffectFunctionIssue::BindValueNotEffect {
            primary, actual, ..
        }
        | EffectFunctionIssue::CompactBodyNotEffect { primary, actual }
        | EffectFunctionIssue::MapErrorMapperNotFunction { primary, actual }
        | EffectFunctionIssue::MapErrorSourceNotEffect { primary, actual }
        | EffectFunctionIssue::FromEitherSourceNotEither { primary, actual } => {
            undetermined.is(actual, *primary).then(|| vec![*primary])
        }
        // The primary span is the declared type, and the other type comes from
        // the body.
        EffectFunctionIssue::ExplicitSuccessMismatch {
            primary,
            declared,
            actual,
            explained: _,
            origin,
        } => undetermined
            .only_differ_there(declared, actual, *origin)
            .then(|| vec![*primary, *origin]),
        EffectFunctionIssue::ExplicitFailureMismatch {
            primary,
            declared,
            failures,
        } => failures
            .iter()
            .all(|failure| {
                undetermined.only_differ_there(declared, &failure.failure, failure.origin)
            })
            .then(|| {
                failures
                    .iter()
                    .map(|failure| failure.origin)
                    .chain([*primary])
                    .collect()
            }),
        EffectFunctionIssue::ExplicitEnvironmentMismatch {
            primary,
            declared,
            operations,
        } => operations
            .iter()
            .all(|operation| {
                undetermined.only_lacks_there(declared, &operation.environment, operation.origin)
            })
            .then(|| {
                operations
                    .iter()
                    .map(|operation| operation.origin)
                    .chain([*primary])
                    .collect()
            }),
        EffectFunctionIssue::MapErrorFailureMismatch {
            primary,
            expected,
            actual,
        } => undetermined
            .only_differ_there(expected, actual, *primary)
            .then(|| vec![*primary]),
        // The failure types that inference left open may be any of the
        // others, so only two known ones that differ are a conflict.
        EffectFunctionIssue::CompactFailureConflict { failures, .. } => failures
            .iter()
            .enumerate()
            .all(|(index, earlier)| {
                failures[index + 1..].iter().all(|later| {
                    undetermined.only_differ_there(&earlier.failure, &later.failure, later.origin)
                })
            })
            .then(|| {
                failures
                    .iter()
                    .filter(|failure| undetermined.contains(&failure.failure, failure.origin))
                    .map(|failure| failure.origin)
                    .collect()
            }),
        _ => None,
    }
}

fn diagnostic(issue: EffectFunctionIssue, function: ByteSpan, scope: &TypeScope) -> Diagnostic {
    match issue {
        EffectFunctionIssue::InferredPrivateType {
            primary,
            name,
            declared,
        } => {
            let mut diagnostic =
                super::aliases::error("SES-T0603", "visibility.private-type-exposure", primary);
            diagnostic.related.push(related(
                &format!("the inferred type includes `{name}`, declared without `pub` here"),
                declared,
            ));
            diagnostic
        }
        EffectFunctionIssue::CompactContractClause { primary } => Diagnostic {
            type_difference: None,
            inference_conflict: None,
            id: String::new(),
            code: "SES-P0001".to_owned(),
            severity: DiagnosticSeverity::Error,
            message_key: "effect.compact-contract-clause".to_owned(),
            primary: byte_range(primary),
            related: vec![related("compact inferred effect function", function)],
            fixes: Vec::new(),
        },
        EffectFunctionIssue::MissingDoResult { primary } => Diagnostic {
            type_difference: None,
            inference_conflict: None,
            id: String::new(),
            code: "SES-P0001".to_owned(),
            severity: DiagnosticSeverity::Error,
            message_key: "effect.do-missing-final-expression".to_owned(),
            primary: byte_range(primary),
            related: vec![related(
                "do block requires a final monadic expression",
                function,
            )],
            fixes: Vec::new(),
        },
        EffectFunctionIssue::CompactFailureConflict { primary, failures } => Diagnostic {
            type_difference: None,
            inference_conflict: None,
            id: String::new(),
            code: "SES-E0001".to_owned(),
            severity: DiagnosticSeverity::Error,
            message_key: "effect.compact-failure-conflict".to_owned(),
            primary: byte_range(primary),
            // The first related entry labels the primary span, so the
            // operation at the primary span describes its own failure first.
            related: {
                let mut failures = failures;
                failures.sort_by_key(|failure| failure.origin != primary);
                failures
            }
            .into_iter()
            .map(|failure| {
                related(
                    &format!("operation can fail with {}", type_label(&failure.failure)),
                    failure.origin,
                )
            })
            .collect(),
            fixes: Vec::new(),
        },
        EffectFunctionIssue::ExplicitFailureMismatch {
            primary,
            declared,
            failures,
        } => {
            let actual = failures
                .first()
                .map(|failure| failure.failure.clone())
                .unwrap_or_else(|| declared.clone());
            let mut related_diagnostics = vec![related(
                &format!("declared failure type is {}", type_label(&declared)),
                primary,
            )];
            related_diagnostics.extend(failures.into_iter().map(|failure| {
                related(
                    &format!("operation can fail with {}", type_label(&failure.failure)),
                    failure.origin,
                )
            }));
            Diagnostic {
                inference_conflict: None,
                type_difference: type_difference(&declared, &actual, scope),
                id: String::new(),
                code: "SES-E0001".to_owned(),
                severity: DiagnosticSeverity::Error,
                message_key: "effect.explicit-failure-mismatch".to_owned(),
                primary: byte_range(primary),
                related: related_diagnostics,
                fixes: Vec::new(),
            }
        }
        EffectFunctionIssue::ExplicitSuccessMismatch {
            primary,
            declared,
            actual,
            explained,
            origin,
        } => Diagnostic {
            inference_conflict: Some(conflict(
                Side::new("annotation", primary, explained.expected()),
                Side::new("success", origin, explained.actual()),
                scope,
            )),
            type_difference: type_difference(&declared, &actual, scope),
            id: String::new(),
            code: "SES-E0001".to_owned(),
            severity: DiagnosticSeverity::Error,
            message_key: "effect.explicit-success-mismatch".to_owned(),
            primary: byte_range(primary),
            related: vec![
                related(
                    &format!(
                        "declared success type is {}",
                        type_label_pair(&declared, &actual, scope).0
                    ),
                    primary,
                ),
                related(
                    &format!(
                        "body succeeds with {}",
                        type_label_pair(&declared, &actual, scope).1
                    ),
                    origin,
                ),
            ],
            fixes: Vec::new(),
        },
        EffectFunctionIssue::ExplicitEnvironmentMismatch {
            primary,
            declared,
            operations,
        } => {
            let actual = operations
                .first()
                .map(|operation| operation.environment.clone())
                .unwrap_or_else(|| declared.clone());
            let mut related_diagnostics = vec![related(
                &format!("declared environment is {}", type_label(&declared)),
                primary,
            )];
            related_diagnostics.extend(operations.into_iter().map(|operation| {
                related(
                    &format!(
                        "operation requires environment {}",
                        type_label(&operation.environment)
                    ),
                    operation.origin,
                )
            }));
            Diagnostic {
                inference_conflict: None,
                type_difference: type_difference(&declared, &actual, scope),
                id: String::new(),
                code: "SES-E0001".to_owned(),
                severity: DiagnosticSeverity::Error,
                message_key: "effect.explicit-environment-mismatch".to_owned(),
                primary: byte_range(primary),
                related: related_diagnostics,
                fixes: Vec::new(),
            }
        }
        EffectFunctionIssue::DoStatementNotEffect { primary, .. } => Diagnostic {
            type_difference: None,
            inference_conflict: None,
            id: String::new(),
            code: "SES-T0101".to_owned(),
            severity: DiagnosticSeverity::Error,
            message_key: "effect.do-statement-not-effect".to_owned(),
            primary: byte_range(primary),
            related: vec![related("explicit effect function", function)],
            fixes: Vec::new(),
        },
        EffectFunctionIssue::BindValueNotEffect { primary, bind, .. } => Diagnostic {
            type_difference: None,
            inference_conflict: None,
            id: String::new(),
            code: "SES-T0101".to_owned(),
            severity: DiagnosticSeverity::Error,
            message_key: "effect.bind-value-not-effect".to_owned(),
            primary: byte_range(primary),
            related: vec![related("do bind statement", bind)],
            fixes: Vec::new(),
        },
        EffectFunctionIssue::CompactBodyNotEffect { primary, .. } => Diagnostic {
            type_difference: None,
            inference_conflict: None,
            id: String::new(),
            code: "SES-T0101".to_owned(),
            severity: DiagnosticSeverity::Error,
            message_key: "effect.compact-body-not-effect".to_owned(),
            primary: byte_range(primary),
            related: vec![related("compact inferred effect function", function)],
            fixes: Vec::new(),
        },
        EffectFunctionIssue::MapErrorMapperNotFunction { primary, actual } => Diagnostic {
            type_difference: None,
            inference_conflict: None,
            id: String::new(),
            code: "SES-T0101".to_owned(),
            severity: DiagnosticSeverity::Error,
            message_key: "effect.map-error-mapper-not-function".to_owned(),
            primary: byte_range(primary),
            related: vec![related(
                &format!(
                    "expected a failure mapper, received {}",
                    type_label(&actual)
                ),
                function,
            )],
            fixes: Vec::new(),
        },
        EffectFunctionIssue::MapErrorSourceNotEffect { primary, .. } => Diagnostic {
            type_difference: None,
            inference_conflict: None,
            id: String::new(),
            code: "SES-T0101".to_owned(),
            severity: DiagnosticSeverity::Error,
            message_key: "effect.map-error-source-not-effect".to_owned(),
            primary: byte_range(primary),
            related: vec![related("mapError requires an Effect value", function)],
            fixes: Vec::new(),
        },
        EffectFunctionIssue::MapErrorFailureMismatch {
            primary,
            expected,
            actual,
        } => Diagnostic {
            type_difference: None,
            inference_conflict: None,
            id: String::new(),
            code: "SES-E0001".to_owned(),
            severity: DiagnosticSeverity::Error,
            message_key: "effect.map-error-failure-mismatch".to_owned(),
            primary: byte_range(primary),
            related: vec![related(
                &format!(
                    "mapper accepts {}, but source fails with {}",
                    type_label_pair(&expected, &actual, scope).1,
                    type_label_pair(&expected, &actual, scope).0
                ),
                function,
            )],
            fixes: Vec::new(),
        },
        EffectFunctionIssue::IntrinsicArityMismatch {
            primary,
            expected,
            actual,
        } => Diagnostic {
            type_difference: None,
            inference_conflict: None,
            id: String::new(),
            code: "SES-T0101".to_owned(),
            severity: DiagnosticSeverity::Error,
            message_key: "call.arity-mismatch".to_owned(),
            primary: byte_range(primary),
            related: vec![related(
                &format!(
                    "expected {} {}, received {actual}",
                    expected,
                    if expected == 1 {
                        "argument"
                    } else {
                        "arguments"
                    }
                ),
                function,
            )],
            fixes: Vec::new(),
        },
        EffectFunctionIssue::FromEitherSourceNotEither { primary, actual } => Diagnostic {
            type_difference: None,
            inference_conflict: None,
            id: String::new(),
            code: "SES-T0101".to_owned(),
            severity: DiagnosticSeverity::Error,
            message_key: "effect.from-either-source-not-either".to_owned(),
            primary: byte_range(primary),
            related: vec![related(
                &format!("expected Either<E, A>, received {}", type_label(&actual)),
                function,
            )],
            fixes: Vec::new(),
        },
        EffectFunctionIssue::Conditional(issue) => {
            let mut diagnostics = Vec::new();
            super::conditional::collect_conditional_diagnostics(
                Some(&issue),
                function,
                scope,
                &mut diagnostics,
            );
            diagnostics
                .pop()
                .expect("conditional issue produces one diagnostic")
        }
        EffectFunctionIssue::Call(issue) => {
            super::pure_call::call_diagnostic(issue, function, scope)
        }
        EffectFunctionIssue::MonadDo(issue) => {
            super::monad_do::monad_do_diagnostic(&issue, function, scope)
        }
        EffectFunctionIssue::Array(issue) => {
            super::array::array_diagnostic(&issue, function, scope)
        }
        EffectFunctionIssue::Record(issue) => {
            super::record::record_diagnostic(&issue, function, scope)
        }
        EffectFunctionIssue::Range(issue) => {
            super::range::range_diagnostic(&issue, function, scope)
        }
        EffectFunctionIssue::Pattern(issue) => super::match_expression::diagnostic(&issue, scope),
    }
}

fn related(message: &str, span: ByteSpan) -> RelatedDiagnostic {
    RelatedDiagnostic {
        source: None,
        message: message.to_owned(),
        primary: byte_range(span),
    }
}

fn byte_range(span: ByteSpan) -> ByteRange {
    ByteRange {
        start: span.start,
        end: span.end,
    }
}
