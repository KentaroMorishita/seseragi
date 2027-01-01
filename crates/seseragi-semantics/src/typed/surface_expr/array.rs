use crate::typed::pure_issues::{record_expected_source, ArrayIssue, SavedConflict, TypeSource};
use crate::typed::semantic_types::{
    is_standard_never_value, semantic_values_are_compatible, semantic_values_have_same_identity,
    SemanticTypeKey, SemanticValueType,
};
use crate::typed::type_ref::{inferred_type_from_expr, typed_type_contains_hole};
use crate::{TypedExpr, TypedType};
use seseragi_syntax::{ByteSpan, SurfaceExpr};

use super::open_branch::{fixed_types, is_open};
use super::{
    primitive_type_is, type_surface_expression, PureExpressionContext, SurfaceExpressionAnalysis,
};

#[derive(Clone, Copy)]
enum CollectionKind {
    Array,
    List,
}

impl CollectionKind {
    fn name(self) -> &'static str {
        match self {
            Self::Array => "Array",
            Self::List => "List",
        }
    }

    fn expression(
        self,
        elements: Vec<TypedExpr>,
        type_ref: TypedType,
        origin: ByteSpan,
    ) -> TypedExpr {
        match self {
            Self::Array => TypedExpr::Array {
                elements,
                type_ref,
                origin,
            },
            Self::List => TypedExpr::List {
                elements,
                type_ref,
                origin,
            },
        }
    }
}

pub(super) fn type_array(
    elements: &[SurfaceExpr],
    span: ByteSpan,
    context: &PureExpressionContext<'_>,
) -> SurfaceExpressionAnalysis {
    type_collection(elements, span, context, CollectionKind::Array)
}

pub(super) fn type_list(
    elements: &[SurfaceExpr],
    span: ByteSpan,
    context: &PureExpressionContext<'_>,
) -> SurfaceExpressionAnalysis {
    type_collection(elements, span, context, CollectionKind::List)
}

fn type_collection(
    elements: &[SurfaceExpr],
    span: ByteSpan,
    context: &PureExpressionContext<'_>,
    kind: CollectionKind,
) -> SurfaceExpressionAnalysis {
    let expected_element = expected_element(context, kind);
    let required_from_outside = expected_element
        .as_ref()
        .is_some_and(|expected| !typed_type_contains_hole(&expected.type_ref));
    if elements.is_empty() {
        return empty_collection(span, expected_element, kind);
    }
    let mut checked_first = None;
    let expected_element = match expected_element {
        Some(expected) if !typed_type_contains_hole(&expected.type_ref) => Some(expected),
        expected => {
            super::let_inference::infer_collection_element(elements, expected.as_ref(), context)
                .map(|inferred| match expected.clone() {
                    Some(expected) => {
                        super::expected::refine_expected_type(expected, &inferred, context)
                    }
                    None => inferred,
                })
                .or(expected)
                .or_else(|| element_fixed_by_siblings(elements, context, &mut checked_first))
        }
    };

    let first_context = context.with_expected(expected_element.clone());
    let first =
        checked_first.unwrap_or_else(|| type_surface_expression(&elements[0], &first_context));
    let inferred_element = SemanticValueType {
        type_ref: inferred_type_from_expr(&first.value),
        key: first.semantic_type.clone(),
    };
    let mut element_type = expected_element
        .map(|expected| super::expected::refine_expected_type(expected, &inferred_element, context))
        .unwrap_or_else(|| inferred_element.clone());
    let mut children = vec![first];
    if is_standard_never_value(&element_type) {
        for element in &elements[1..] {
            let elem_context = if is_standard_never_value(&element_type) {
                context.without_expected()
            } else {
                context.with_expected(Some(element_type.clone()))
            };
            let child = type_surface_expression(element, &elem_context);
            let child_value = SemanticValueType {
                type_ref: inferred_type_from_expr(&child.value),
                key: child.semantic_type.clone(),
            };
            if is_standard_never_value(&element_type)
                && !is_standard_never_value(&child_value)
                && !typed_type_contains_hole(&child_value.type_ref)
            {
                element_type = child_value;
            }
            children.push(child);
        }
    } else {
        children.extend(elements[1..].iter().map(|element| {
            type_surface_expression(element, &context.with_expected(Some(element_type.clone())))
        }));
    }

    let first_fixes_type = semantic_values_have_same_identity(&element_type, &inferred_element);
    if first_fixes_type && !required_from_outside {
        if let Some(shared) = shared_function_type(&element_type, &children) {
            for child in &mut children {
                super::hidden_fields::drop_hidden_fields(child, Some(&shared));
            }
            element_type = shared;
        }
    }
    if first_fixes_type && !required_from_outside {
        for (child, element) in children.iter_mut().zip(elements).skip(1) {
            record_expected_source(child, element, TypeSource::FirstElement(elements[0].span()));
        }
    }
    let issue = children.iter().enumerate().find_map(|(index, child)| {
        let actual = SemanticValueType {
            type_ref: inferred_type_from_expr(&child.value),
            key: child.semantic_type.clone(),
        };
        // The element's own error already says why its type is open.
        if child.has_issues() && typed_type_contains_hole(&actual.type_ref) {
            return None;
        }
        (!semantic_values_are_compatible(&element_type, &actual)).then(|| {
            ArrayIssue::ElementTypeMismatch {
                collection: kind.name(),
                element: elements[index].span(),
                index,
                expected: element_type.type_ref.clone(),
                conflict: if required_from_outside {
                    Some(SavedConflict::element(
                        elements[index].span(),
                        &element_type,
                        &actual,
                    ))
                } else {
                    first_fixes_type.then(|| {
                        SavedConflict::new(
                            ("element 1", elements[0].span()),
                            ("element", elements[index].span()),
                            &element_type,
                            &actual,
                        )
                    })
                },
                actual: actual.type_ref,
            }
        })
    });
    let type_ref = TypedType::Named {
        name: kind.name().to_owned(),
        arguments: vec![if issue.is_some() {
            TypedType::Hole
        } else {
            element_type.type_ref.clone()
        }],
    };
    let mut result = SurfaceExpressionAnalysis::valid_with_semantic_type(
        kind.expression(
            children.iter().map(|child| child.value.clone()).collect(),
            type_ref,
            span,
        ),
        if issue.is_some() {
            SemanticTypeKey::Invalid
        } else {
            SemanticTypeKey::NamedGeneric {
                name: kind.name().to_owned(),
                arguments: vec![element_type],
            }
        },
    );
    result.array_issue = issue;
    for child in children {
        result.merge_issues_from(child);
    }
    result
}

/// The type of an element that every element can take, where the first one's
/// type does not do. In `[readY, readX]`, `readY` asks for fewer fields of its
/// parameter than `readX` does, so only the type of `readX` fits both.
fn shared_function_type(
    first: &SemanticValueType,
    children: &[SurfaceExpressionAnalysis],
) -> Option<SemanticValueType> {
    if !matches!(first.type_ref, TypedType::Function { .. })
        || children.iter().any(SurfaceExpressionAnalysis::has_issues)
    {
        return None;
    }
    let types = children
        .iter()
        .map(|child| SemanticValueType {
            type_ref: inferred_type_from_expr(&child.value),
            key: child.semantic_type.clone(),
        })
        .collect::<Vec<_>>();
    let fits = |element: &SemanticValueType| {
        types
            .iter()
            .all(|actual| semantic_values_are_compatible(element, actual))
    };
    if fits(first) {
        return None;
    }
    types.iter().find(|element| fits(element)).cloned()
}

/// The element type of `[Nothing, Just n]`, whose first element leaves it
/// open. `checked_first` keeps the check of the first element at the returned
/// type, so that nested collections do not repeat it at every level.
fn element_fixed_by_siblings(
    elements: &[SurfaceExpr],
    context: &PureExpressionContext<'_>,
    checked_first: &mut Option<SurfaceExpressionAnalysis>,
) -> Option<SemanticValueType> {
    let context = context.without_expected();
    let first = type_surface_expression(elements.first()?, &context);
    let collection_kind = match elements.first()? {
        SurfaceExpr::Array { .. } => Some(CollectionKind::Array),
        SurfaceExpr::List { .. } => Some(CollectionKind::List),
        _ => None,
    };
    let fixed = is_open(&first, &context)
        .then(|| {
            let others = elements[1..]
                .iter()
                .map(|element| type_surface_expression(element, &context))
                .collect::<Vec<_>>();
            fixed_types(&first, others.iter(), &context)
        })
        .into_iter()
        .flatten()
        .find_map(|element| {
            let candidate_context = context.with_expected(Some(element.clone()));
            let first = if collection_kind
                .is_some_and(|kind| expected_element(&candidate_context, kind).is_none())
            {
                first.clone()
            } else {
                type_surface_expression(&elements[0], &candidate_context)
            };
            first.pure_call_issue.is_none().then_some((element, first))
        });
    let (element, first) = match fixed {
        Some((element, first)) => (Some(element), first),
        None => (None, first),
    };
    *checked_first = Some(first);
    element
}

fn expected_element(
    context: &PureExpressionContext<'_>,
    kind: CollectionKind,
) -> Option<SemanticValueType> {
    let arguments = match &context.expected()?.type_ref {
        TypedType::Named { name, arguments } if name == kind.name() => arguments,
        TypedType::ExternalNamed {
            canonical,
            arguments,
            ..
        } if (matches!(kind, CollectionKind::Array) && canonical == "std/prelude::Array")
            || (matches!(kind, CollectionKind::List) && canonical == "std/prelude::List") =>
        {
            arguments
        }
        _ => return None,
    };
    (arguments.len() == 1).then(|| context.semantic_value_from_typed_type(&arguments[0]))
}

fn empty_collection(
    span: ByteSpan,
    expected: Option<SemanticValueType>,
    kind: CollectionKind,
) -> SurfaceExpressionAnalysis {
    let issue = expected
        .is_none()
        .then_some(ArrayIssue::EmptyWithoutExpectedType {
            collection: kind.name(),
            literal: span,
        });
    let element = expected.unwrap_or(SemanticValueType {
        type_ref: TypedType::Hole,
        key: SemanticTypeKey::Invalid,
    });
    let mut result = SurfaceExpressionAnalysis::valid_with_semantic_type(
        kind.expression(
            Vec::new(),
            TypedType::Named {
                name: kind.name().to_owned(),
                arguments: vec![element.type_ref.clone()],
            },
            span,
        ),
        if issue.is_some() {
            SemanticTypeKey::Invalid
        } else {
            SemanticTypeKey::NamedGeneric {
                name: kind.name().to_owned(),
                arguments: vec![element],
            }
        },
    );
    result.array_issue = issue;
    result
}

pub(super) fn type_index(
    receiver: &SurfaceExpr,
    index: &SurfaceExpr,
    span: ByteSpan,
    context: &PureExpressionContext<'_>,
) -> SurfaceExpressionAnalysis {
    let expected_element = context.expected().and_then(|expected| match &expected.key {
        SemanticTypeKey::NamedGeneric { name, arguments }
            if name == "Maybe" && arguments.len() == 1 =>
        {
            Some(arguments[0].clone())
        }
        SemanticTypeKey::Adt { owner, arguments }
            if arguments.len() == 1
                && context
                    .resolution
                    .resolved()
                    .symbol(*owner)
                    .into_iter()
                    .any(|symbol| symbol.canonical.as_deref() == Some("std/prelude::Maybe")) =>
        {
            Some(arguments[0].clone())
        }
        _ => None,
    });
    let expected = expected_element.map(|element| SemanticValueType {
        type_ref: TypedType::Named {
            name: "Array".to_owned(),
            arguments: vec![element.type_ref.clone()],
        },
        key: SemanticTypeKey::NamedGeneric {
            name: "Array".to_owned(),
            arguments: vec![element],
        },
    });
    let values = type_surface_expression(receiver, &context.with_expected(expected));
    let offset = type_surface_expression(
        index,
        &context.with_expected(Some(SemanticValueType {
            type_ref: TypedType::Named {
                name: "Int".to_owned(),
                arguments: vec![],
            },
            key: SemanticTypeKey::Other,
        })),
    );
    let receiver_type = inferred_type_from_expr(&values.value);
    let index_type = inferred_type_from_expr(&offset.value);
    let element = match &values.semantic_type {
        SemanticTypeKey::NamedGeneric { name, arguments }
            if name == "Array" && arguments.len() == 1 =>
        {
            Some(arguments[0].clone())
        }
        _ => None,
    };
    let issue = if element.is_none() && values.semantic_type != SemanticTypeKey::Invalid {
        Some(ArrayIssue::InvalidIndexReceiver {
            receiver: receiver.span(),
            actual: receiver_type,
        })
    } else if !primitive_type_is(&index_type, &offset.semantic_type, "Int")
        && offset.semantic_type != SemanticTypeKey::Invalid
    {
        Some(ArrayIssue::InvalidIndexType {
            index: index.span(),
            conflict: SavedConflict::primitive(
                "Int",
                ("array index", span),
                ("index", index.span()),
                &index_type,
                context.resolution,
            ),
            actual: index_type,
        })
    } else {
        None
    };
    let element = element.unwrap_or(SemanticValueType {
        type_ref: TypedType::Hole,
        key: SemanticTypeKey::Invalid,
    });
    let type_ref = TypedType::Named {
        name: "Maybe".to_owned(),
        arguments: vec![element.type_ref.clone()],
    };
    let result_key = context
        .resolution
        .resolved()
        .symbols_named("std/prelude::Maybe")
        .next()
        .map_or_else(
            || SemanticTypeKey::NamedGeneric {
                name: "Maybe".to_owned(),
                arguments: vec![element.clone()],
            },
            |symbol| SemanticTypeKey::Adt {
                owner: symbol.id,
                arguments: vec![element.clone()],
            },
        );
    let mut result = SurfaceExpressionAnalysis::valid_with_semantic_type(
        TypedExpr::Call {
            callee_signature: None,
            // Internal syntax intrinsic, not an additional standard module export.
            // Receiver-first ABI preserves source evaluation order exactly once.
            callee: "builtin::array-index".to_owned(),
            arguments: vec![values.value.clone(), offset.value.clone()],
            evidence: vec![],
            deferred_evidence_parameters: vec![],
            deferred_evidence_type_constructor_parameters: vec![],
            evidence_argument_index: None,
            trait_dispatch: None,
            type_ref,
            origin: span,
        },
        if issue.is_some() {
            SemanticTypeKey::Invalid
        } else {
            result_key
        },
    );
    result.array_issue = issue;
    result.merge_issues_from(values);
    result.merge_issues_from(offset);
    result
}
