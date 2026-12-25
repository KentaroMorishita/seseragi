use crate::diagnostics::private_type_origins;
use crate::{SymbolId, TypedDoStatement, TypedExpr, TypedType};
use seseragi_syntax::{ByteSpan, SurfaceDecl, SurfaceExpr, Token, TokenKind, Visibility};
use std::collections::BTreeSet;

use super::effect_body::analyze_effect_body;
use super::functions::typed_parameters_from_surface;
use super::pure_issues::{
    ArrayIssue, MatchIssue, MonadDoIssue, PureCallIssue, RangeIssue, RecordIssue,
};
use super::semantic_types::{SemanticTypeKey, SemanticValueType};
use super::type_ref::{effect_from_value_type, inferred_type_from_expr};
use super::TypedResolution;

pub(super) mod contracts;
mod intrinsics;

use contracts::{
    compact_failure_conflict, compact_service_conflict, explicit_environment_mismatch,
    explicit_failure_mismatch, explicit_success_mismatch,
};
use intrinsics::invalid_intrinsic_issues;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct EffectFailureOrigin {
    pub(crate) failure: TypedType,
    pub(crate) origin: ByteSpan,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ExplicitFailureOrigin {
    pub(crate) failure: TypedType,
    pub(crate) origin: ByteSpan,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ExplicitEnvironmentOrigin {
    pub(crate) environment: TypedType,
    pub(crate) origin: ByteSpan,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum EffectFunctionIssue {
    CompactContractClause {
        primary: ByteSpan,
    },
    MissingDoResult {
        primary: ByteSpan,
    },
    CompactFailureConflict {
        primary: ByteSpan,
        failures: Vec<EffectFailureOrigin>,
    },
    ExplicitFailureMismatch {
        primary: ByteSpan,
        declared: TypedType,
        failures: Vec<ExplicitFailureOrigin>,
    },
    ExplicitSuccessMismatch {
        primary: ByteSpan,
        declared: TypedType,
        actual: TypedType,
        explained: super::ExplainedTypes,
        origin: ByteSpan,
    },
    ExplicitEnvironmentMismatch {
        primary: ByteSpan,
        declared: TypedType,
        operations: Vec<ExplicitEnvironmentOrigin>,
    },
    DoStatementNotEffect {
        primary: ByteSpan,
        actual: TypedType,
    },
    BindValueNotEffect {
        primary: ByteSpan,
        bind: ByteSpan,
        actual: TypedType,
    },
    CompactBodyNotEffect {
        primary: ByteSpan,
        actual: TypedType,
    },
    MapErrorMapperNotFunction {
        primary: ByteSpan,
        actual: TypedType,
    },
    MapErrorSourceNotEffect {
        primary: ByteSpan,
        actual: TypedType,
    },
    MapErrorFailureMismatch {
        primary: ByteSpan,
        expected: TypedType,
        actual: TypedType,
    },
    IntrinsicArityMismatch {
        primary: ByteSpan,
        expected: usize,
        actual: usize,
    },
    FromEitherSourceNotEither {
        primary: ByteSpan,
        actual: TypedType,
    },
    /// The contract left out of a public function names a private type.
    InferredPrivateType {
        primary: ByteSpan,
        name: String,
        declared: ByteSpan,
    },
    Conditional(super::pure_issues::ConditionalIssue),
    Call(PureCallIssue),
    MonadDo(MonadDoIssue),
    Array(ArrayIssue),
    Record(RecordIssue),
    Range(RangeIssue),
    Pattern(MatchIssue),
}

pub(crate) fn analyze_effect_function(
    declaration: &SurfaceDecl,
    tokens: &[Token],
    resolution: &TypedResolution<'_>,
) -> Vec<EffectFunctionIssue> {
    let SurfaceDecl::EffectFn {
        parameters,
        inferred_contract,
        return_type,
        requirements,
        failure,
        constraints,
        body,
        ..
    } = declaration
    else {
        return Vec::new();
    };
    let Some(surface_body) = body.as_ref() else {
        return Vec::new();
    };
    let typed_parameters = typed_parameters_from_surface(parameters, resolution);
    let scoped_evidence = crate::typed::scoped_call_evidence(constraints, resolution);
    let declared = super::effect::declared_effect_value(
        return_type,
        requirements,
        failure.as_ref(),
        *inferred_contract,
        resolution,
    );
    let body_analysis = analyze_effect_body(
        surface_body,
        &typed_parameters,
        resolution,
        scoped_evidence,
        declared,
    );
    validate_effect_function(declaration, tokens, resolution, body_analysis)
}

pub(crate) fn validate_effect_function(
    declaration: &SurfaceDecl,
    tokens: &[Token],
    resolution: &TypedResolution<'_>,
    body_analysis: super::effect_body::EffectBodyAnalysis,
) -> Vec<EffectFunctionIssue> {
    let SurfaceDecl::EffectFn {
        visibility,
        name_span,
        inferred_contract,
        return_type,
        requirements,
        failure,
        constraints,
        body,
        span,
        ..
    } = declaration
    else {
        return Vec::new();
    };
    let Some(surface_body) = body.as_ref() else {
        return Vec::new();
    };
    let typed_body = body_analysis.value.clone();

    if !body_analysis.conditional_issues.is_empty() {
        return body_analysis
            .conditional_issues
            .into_iter()
            .map(EffectFunctionIssue::Conditional)
            .collect();
    }
    if !body_analysis.array_issues.is_empty() {
        return body_analysis
            .array_issues
            .into_iter()
            .map(EffectFunctionIssue::Array)
            .collect();
    }
    if !body_analysis.record_issues.is_empty() {
        return body_analysis
            .record_issues
            .into_iter()
            .map(EffectFunctionIssue::Record)
            .collect();
    }
    if !body_analysis.range_issues.is_empty() {
        return body_analysis
            .range_issues
            .into_iter()
            .map(EffectFunctionIssue::Range)
            .collect();
    }
    if !body_analysis.pattern_issues.is_empty() {
        return body_analysis
            .pattern_issues
            .into_iter()
            .map(EffectFunctionIssue::Pattern)
            .collect();
    }

    let call_issues = || {
        body_analysis
            .call_issues
            .iter()
            .cloned()
            .map(EffectFunctionIssue::Call)
            .chain(
                body_analysis
                    .monad_do_issues
                    .iter()
                    .cloned()
                    .map(EffectFunctionIssue::MonadDo),
            )
    };
    let mut bind_issues = invalid_bind_issues(&typed_body, &body_analysis.call_issues);
    if !bind_issues.is_empty() {
        // A bind may fail only because the value it uses has an error.
        bind_issues.extend(call_issues());
        return bind_issues;
    }
    if let Some(issue) = missing_result_issue(surface_body) {
        return vec![issue];
    }
    if *inferred_contract
        && (!requirements.is_empty() || failure.is_some() || !constraints.is_empty())
    {
        let primary = compact_contract_clause(tokens, *span).unwrap_or(*span);
        return vec![EffectFunctionIssue::CompactContractClause { primary }];
    }

    if !body_analysis.call_issues.is_empty() || !body_analysis.monad_do_issues.is_empty() {
        return call_issues().collect();
    }

    let intrinsic_issues = invalid_intrinsic_issues(&typed_body, resolution);
    if !intrinsic_issues.is_empty() {
        return intrinsic_issues;
    }

    let statement_issues = invalid_statement_issues(&typed_body, *inferred_contract);
    if !statement_issues.is_empty() {
        return statement_issues;
    }
    if !is_effect_expression(&typed_body) {
        let issue = if *inferred_contract {
            EffectFunctionIssue::CompactBodyNotEffect {
                primary: expression_origin(&typed_body),
                actual: inferred_type_from_expr(&typed_body),
            }
        } else {
            EffectFunctionIssue::DoStatementNotEffect {
                primary: expression_origin(&typed_body),
                actual: inferred_type_from_expr(&typed_body),
            }
        };
        return vec![issue];
    }
    if !inferred_contract {
        let mut issues = Vec::new();
        issues.extend(explicit_success_mismatch(
            &typed_body,
            &body_analysis,
            return_type.as_ref(),
            *span,
            resolution,
        ));
        issues.extend(explicit_environment_mismatch(
            &typed_body,
            return_type.as_ref(),
            requirements,
            *span,
            &body_analysis.action_types,
            resolution,
        ));
        issues.extend(explicit_failure_mismatch(
            &typed_body,
            failure.as_ref(),
            &body_analysis.action_types,
            resolution,
        ));
        return issues;
    }

    let conflicts = compact_failure_conflict(&typed_body, &body_analysis.action_types, resolution)
        .into_iter()
        .chain(compact_service_conflict(
            &typed_body,
            &body_analysis.action_types,
            resolution,
        ))
        .collect::<Vec<_>>();
    if !conflicts.is_empty() || *visibility != Visibility::Public {
        return conflicts;
    }
    let mut owners = BTreeSet::new();
    declared_types(&body_analysis.semantic_type, &mut owners);
    private_type_origins(resolution.resolved(), &owners)
        .into_iter()
        .map(
            |(name, declared)| EffectFunctionIssue::InferredPrivateType {
                primary: *name_span,
                name,
                declared,
            },
        )
        .collect()
}

/// The structs, types and newtypes of this module that a type names.
fn declared_types(key: &SemanticTypeKey, owners: &mut BTreeSet<SymbolId>) {
    let mut values = |values: &[SemanticValueType]| {
        for value in values {
            declared_types(&value.key, owners);
        }
    };
    match key {
        SemanticTypeKey::Adt { owner, arguments }
        | SemanticTypeKey::Struct { owner, arguments } => {
            values(arguments);
            owners.insert(*owner);
        }
        SemanticTypeKey::ExternalNominal { arguments, .. }
        | SemanticTypeKey::NamedGeneric { arguments, .. }
        | SemanticTypeKey::RequirementMerge(arguments) => values(arguments),
        SemanticTypeKey::Application {
            constructor,
            arguments,
        } => {
            values(std::slice::from_ref(&**constructor));
            values(arguments);
        }
        SemanticTypeKey::TypeFunction { body, .. } => values(std::slice::from_ref(&**body)),
        SemanticTypeKey::Function { parameter, result } => {
            values(std::slice::from_ref(&**parameter));
            values(std::slice::from_ref(&**result));
        }
        SemanticTypeKey::Record(fields) => {
            for field in fields.values() {
                declared_types(&field.key, owners);
            }
        }
        SemanticTypeKey::Tuple(elements) => {
            for element in elements {
                declared_types(element, owners);
            }
        }
        SemanticTypeKey::TypeParameter(_)
        | SemanticTypeKey::SchemeParameter(_)
        | SemanticTypeKey::Other
        | SemanticTypeKey::Invalid => {}
    }
}

fn invalid_bind_issues(
    body: &TypedExpr,
    call_issues: &[PureCallIssue],
) -> Vec<EffectFunctionIssue> {
    let TypedExpr::DoBlock { statements, .. } = body else {
        return Vec::new();
    };
    statements
        .iter()
        .filter_map(|statement| {
            let TypedDoStatement::Bind { value, origin, .. } = statement else {
                return None;
            };
            let primary = expression_origin(value);
            // An ambiguous call leaves a recovery type. Report the call instead
            // of treating that recovery type as evidence of a pure expression.
            let has_ambiguous_call = call_issues.iter().any(|issue| {
                matches!(issue, PureCallIssue::AmbiguousTypeArguments { call }
                    if primary.start <= call.start && call.end <= primary.end)
            });
            (!is_effect_expression(value) && !has_ambiguous_call).then_some(
                EffectFunctionIssue::BindValueNotEffect {
                    primary,
                    bind: *origin,
                    actual: inferred_type_from_expr(value),
                },
            )
        })
        .collect()
}

fn invalid_statement_issues(body: &TypedExpr, inferred_contract: bool) -> Vec<EffectFunctionIssue> {
    let TypedExpr::DoBlock {
        statements, result, ..
    } = body
    else {
        return Vec::new();
    };
    let mut issues = statements
        .iter()
        .filter_map(|statement| {
            let TypedDoStatement::Effect { value } = statement else {
                return None;
            };
            (!is_effect_expression(value)).then(|| EffectFunctionIssue::DoStatementNotEffect {
                primary: expression_origin(value),
                actual: inferred_type_from_expr(value),
            })
        })
        .collect::<Vec<_>>();
    if !is_effect_expression(result) {
        issues.push(if inferred_contract {
            EffectFunctionIssue::CompactBodyNotEffect {
                primary: expression_origin(result),
                actual: inferred_type_from_expr(result),
            }
        } else {
            EffectFunctionIssue::DoStatementNotEffect {
                primary: expression_origin(result),
                actual: inferred_type_from_expr(result),
            }
        });
    }
    issues
}

fn missing_result_issue(body: &SurfaceExpr) -> Option<EffectFunctionIssue> {
    let SurfaceExpr::Do {
        result: None, span, ..
    } = body
    else {
        return None;
    };
    let point = span.end.saturating_sub(1);
    Some(EffectFunctionIssue::MissingDoResult {
        primary: ByteSpan {
            start: point,
            end: point,
        },
    })
}

pub(super) fn is_effect_expression(expression: &TypedExpr) -> bool {
    matches!(
        expression,
        TypedExpr::EffectCall { .. } | TypedExpr::EffectInvoke { .. } | TypedExpr::DoBlock { .. }
    ) || effect_from_value_type(&inferred_type_from_expr(expression)).is_some()
}

fn compact_contract_clause(tokens: &[Token], span: ByteSpan) -> Option<ByteSpan> {
    tokens
        .iter()
        .find(|token| {
            token.start >= span.start
                && token.end <= span.end
                && (matches!(token.kind, TokenKind::KeywordWith | TokenKind::KeywordFails)
                    || token.raw == "where")
        })
        .map(token_span)
}

pub(in crate::typed) fn expression_origin(expression: &TypedExpr) -> ByteSpan {
    match expression {
        TypedExpr::Unit { origin, .. }
        | TypedExpr::Integer { origin, .. }
        | TypedExpr::Float { origin, .. }
        | TypedExpr::String { origin, .. }
        | TypedExpr::Char { origin, .. }
        | TypedExpr::Template { origin, .. }
        | TypedExpr::Boolean { origin, .. }
        | TypedExpr::Variable { origin, .. }
        | TypedExpr::Call { origin, .. }
        | TypedExpr::Tuple { origin, .. }
        | TypedExpr::Array { origin, .. }
        | TypedExpr::List { origin, .. }
        | TypedExpr::ArrayComprehension { origin, .. }
        | TypedExpr::ListComprehension { origin, .. }
        | TypedExpr::FieldAccess { origin, .. }
        | TypedExpr::OptionalFieldAccess { origin, .. }
        | TypedExpr::Record { origin, .. }
        | TypedExpr::Binary { origin, .. }
        | TypedExpr::Unary { origin, .. }
        | TypedExpr::If { origin, .. }
        | TypedExpr::Match { origin, .. }
        | TypedExpr::EffectCall { origin, .. }
        | TypedExpr::EffectInvoke { origin, .. }
        | TypedExpr::Block { origin, .. }
        | TypedExpr::DoBlock { origin, .. }
        | TypedExpr::Lambda { origin, .. }
        | TypedExpr::MonadDo { origin, .. } => *origin,
    }
}

fn token_span(token: &Token) -> ByteSpan {
    ByteSpan {
        start: token.start,
        end: token.end,
    }
}
