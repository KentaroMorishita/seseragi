use crate::typed::pure_issues::{record_pattern_source, ArrayIssue, SavedConflict, TypeSource};
use crate::typed::semantic_types::{
    semantic_values_are_compatible, SemanticTypeKey, SemanticValueType,
};
use crate::typed::type_ref::{inferred_type_from_expr, typed_type_contains_hole};
use crate::{TypedComprehensionClause, TypedExpr, TypedType};
use seseragi_syntax::{ByteSpan, SurfaceComprehensionClause, SurfaceExpr};

use super::pattern::type_pattern;
use super::{
    primitive_type_is, type_surface_expression, PureExpressionContext, SurfaceExpressionAnalysis,
};

#[derive(Clone, Copy)]
enum ResultCollection {
    Array,
    List,
}

impl ResultCollection {
    fn name(self) -> &'static str {
        match self {
            Self::Array => "Array",
            Self::List => "List",
        }
    }

    fn expression(
        self,
        element: TypedExpr,
        clauses: Vec<TypedComprehensionClause>,
        type_ref: TypedType,
        origin: ByteSpan,
    ) -> TypedExpr {
        match self {
            Self::Array => TypedExpr::ArrayComprehension {
                element: Box::new(element),
                clauses,
                type_ref,
                origin,
            },
            Self::List => TypedExpr::ListComprehension {
                element: Box::new(element),
                clauses,
                type_ref,
                origin,
            },
        }
    }
}

pub(super) fn type_array_comprehension(
    element: &SurfaceExpr,
    clauses: &[SurfaceComprehensionClause],
    span: ByteSpan,
    context: &PureExpressionContext<'_>,
) -> SurfaceExpressionAnalysis {
    type_comprehension(element, clauses, span, context, ResultCollection::Array)
}

pub(super) fn type_list_comprehension(
    element: &SurfaceExpr,
    clauses: &[SurfaceComprehensionClause],
    span: ByteSpan,
    context: &PureExpressionContext<'_>,
) -> SurfaceExpressionAnalysis {
    type_comprehension(element, clauses, span, context, ResultCollection::List)
}

fn type_comprehension(
    element: &SurfaceExpr,
    clauses: &[SurfaceComprehensionClause],
    span: ByteSpan,
    context: &PureExpressionContext<'_>,
    result_collection: ResultCollection,
) -> SurfaceExpressionAnalysis {
    let mut current_context = context.without_expected();
    let mut typed_clauses = Vec::with_capacity(clauses.len());
    let mut children = Vec::new();
    let mut match_issues = Vec::new();
    let mut missing_instance = None;
    let mut locals = context.scoped_locals();
    let mut generator_count = 0usize;

    if !matches!(
        clauses.first(),
        Some(SurfaceComprehensionClause::Generator { .. })
    ) {
        match_issues.push(crate::typed::pure_issues::MatchIssue::PatternMismatch {
            pattern: span,
            message: "comprehension clauses must begin with a generator".to_owned(),
            conflict: None,
        });
    }

    for clause in clauses {
        match clause {
            SurfaceComprehensionClause::Generator {
                pattern,
                source,
                span,
            } => {
                generator_count += 1;
                let source_analysis = type_surface_expression(source, &current_context);
                let source_type = inferred_type_from_expr(&source_analysis.value);
                let (element_type, evidence) =
                    match current_context.select_iterable_evidence(source_type.clone()) {
                        Ok(selected) => selected,
                        Err(constraint) => {
                            missing_instance =
                                Some(crate::typed::pure_issues::PureCallIssue::MissingInstance {
                                    scoped: current_context.scoped_evidence(),
                                    callee: source.span(),
                                    constraint,
                                    unfixed_arguments: false,
                                });
                            children.push(source_analysis);
                            continue;
                        }
                    };
                let expected = current_context.semantic_value_from_typed_type(&element_type);
                let mut pattern_analysis = type_pattern(pattern, &expected, &current_context);
                record_pattern_source(
                    &mut pattern_analysis.issues,
                    pattern.span(),
                    TypeSource::Value(source.span()),
                );
                match_issues.extend(pattern_analysis.issues);
                locals.extend(pattern_analysis.locals);
                current_context = context
                    .with_scope(&mut locals, &context.scoped_callables())
                    .without_expected();
                typed_clauses.push(TypedComprehensionClause::Generator {
                    pattern: pattern_analysis.typed,
                    source: source_analysis.value.clone(),
                    evidence,
                    origin: *span,
                });
                children.push(source_analysis);
            }
            SurfaceComprehensionClause::Guard { condition, span } => {
                let guard = type_surface_expression(condition, &current_context);
                let actual = inferred_type_from_expr(&guard.value);
                if !typed_type_contains_hole(&actual)
                    && !primitive_type_is(&actual, &guard.semantic_type, "Bool")
                {
                    match_issues.push(crate::typed::pure_issues::MatchIssue::GuardNotBool {
                        guard: condition.span(),
                        conflict: Some(SavedConflict::bool_position(
                            "guard",
                            condition.span(),
                            condition.span(),
                            &actual,
                            context.resolution,
                        )),
                        actual,
                    });
                }
                typed_clauses.push(TypedComprehensionClause::Guard {
                    condition: guard.value.clone(),
                    origin: *span,
                });
                children.push(guard);
            }
        }
    }

    if generator_count == 0 {
        match_issues.push(crate::typed::pure_issues::MatchIssue::PatternMismatch {
            pattern: span,
            message: "comprehension requires at least one generator".to_owned(),
            conflict: None,
        });
    }

    let expected_element = expected_collection_element(context, result_collection);
    let element_analysis = type_surface_expression(
        element,
        &current_context.with_expected(expected_element.clone()),
    );
    let inferred_element = inferred_type_from_expr(&element_analysis.value);
    let actual_element = SemanticValueType {
        type_ref: inferred_element.clone(),
        key: element_analysis.semantic_type.clone(),
    };
    let expected_element = expected_element
        .map(|expected| super::expected::refine_expected_type(expected, &actual_element, context))
        .unwrap_or_else(|| actual_element.clone());
    let array_issue =
        (!semantic_values_are_compatible(&expected_element, &actual_element)).then(|| {
            ArrayIssue::ElementTypeMismatch {
                collection: result_collection.name(),
                element: element.span(),
                index: 0,
                expected: expected_element.type_ref.clone(),
                conflict: Some(SavedConflict::element(
                    element.span(),
                    &expected_element,
                    &actual_element,
                )),
                actual: actual_element.type_ref.clone(),
            }
        });
    let element_type = expected_element.type_ref.clone();
    let invalid = typed_type_contains_hole(&element_type)
        || missing_instance.is_some()
        || !match_issues.is_empty()
        || array_issue.is_some();
    let type_ref = TypedType::Named {
        name: result_collection.name().to_owned(),
        arguments: vec![if invalid {
            TypedType::Hole
        } else {
            element_type
        }],
    };
    let mut result = SurfaceExpressionAnalysis::valid_with_semantic_type(
        result_collection.expression(
            element_analysis.value.clone(),
            typed_clauses,
            type_ref,
            span,
        ),
        if invalid {
            SemanticTypeKey::Invalid
        } else {
            SemanticTypeKey::NamedGeneric {
                name: result_collection.name().to_owned(),
                arguments: vec![expected_element],
            }
        },
    );
    result.pure_call_issue = missing_instance;
    result.match_issues = match_issues;
    result.array_issue = array_issue;
    for child in children {
        result.merge_issues_from(child);
    }
    result.merge_issues_from(element_analysis);
    result
}

fn expected_collection_element(
    context: &PureExpressionContext<'_>,
    result_collection: ResultCollection,
) -> Option<SemanticValueType> {
    let arguments = match &context.expected()?.type_ref {
        TypedType::Named { name, arguments } if name == result_collection.name() => arguments,
        TypedType::ExternalNamed {
            canonical,
            arguments,
            ..
        } if (matches!(result_collection, ResultCollection::Array)
            && canonical == "std/prelude::Array")
            || (matches!(result_collection, ResultCollection::List)
                && canonical == "std/prelude::List") =>
        {
            arguments
        }
        _ => return None,
    };
    (arguments.len() == 1).then(|| context.semantic_value_from_typed_type(&arguments[0]))
}
