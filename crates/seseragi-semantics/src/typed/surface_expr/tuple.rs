use crate::typed::type_ref::inferred_type_from_expr;
use crate::{TypedExpr, TypedType};
use seseragi_syntax::{ByteSpan, SurfaceExpr};

use super::{type_surface_expression, PureExpressionContext, SurfaceExpressionAnalysis};
use crate::typed::semantic_types::{is_standard_never_value, SemanticTypeKey, SemanticValueType};

pub(super) fn type_tuple(
    elements: &[SurfaceExpr],
    span: ByteSpan,
    context: &PureExpressionContext<'_>,
) -> SurfaceExpressionAnalysis {
    let expected_elements = match context.expected() {
        Some(SemanticValueType {
            type_ref: TypedType::Tuple { elements: types },
            key: SemanticTypeKey::Tuple(keys),
        }) if types.len() == elements.len() && keys.len() == elements.len() => Some(
            types
                .iter()
                .cloned()
                .zip(keys.iter().cloned())
                .map(|(type_ref, key)| SemanticValueType { type_ref, key })
                .collect::<Vec<_>>(),
        ),
        _ => None,
    };
    let mut children = Vec::with_capacity(elements.len());
    let mut element_types = Vec::with_capacity(elements.len());
    let mut element_keys = Vec::with_capacity(elements.len());
    for (index, element) in elements.iter().enumerate() {
        let element_expected = expected_elements
            .as_ref()
            .and_then(|elements| elements.get(index))
            .cloned();
        let child =
            type_surface_expression(element, &context.with_expected(element_expected.clone()));
        let raw_value = SemanticValueType {
            type_ref: inferred_type_from_expr(&child.value),
            key: child.semantic_type.clone(),
        };
        let element_value = match element_expected {
            Some(expected)
                if is_standard_never_value(&raw_value)
                    && !crate::typed::type_ref::typed_type_contains_hole(&expected.type_ref) =>
            {
                expected
            }
            _ => raw_value,
        };
        element_types.push(element_value.type_ref);
        element_keys.push(element_value.key);
        children.push(child);
    }
    let type_ref = TypedType::Tuple {
        elements: element_types,
    };
    let semantic_type = SemanticTypeKey::Tuple(element_keys);
    let mut result = SurfaceExpressionAnalysis::valid_with_semantic_type(
        TypedExpr::Tuple {
            elements: children.iter().map(|child| child.value.clone()).collect(),
            type_ref,
            origin: span,
        },
        semantic_type,
    );
    for child in children {
        result.merge_issues_from(child);
    }
    result
}
