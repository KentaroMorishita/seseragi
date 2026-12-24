use std::collections::{BTreeMap, BTreeSet};

use crate::typed::semantic_types::{SemanticTypeKey, SemanticValueType};
use crate::{SymbolId, TypedPattern, TypedRecordPatternField, TypedType};
use seseragi_syntax::{ByteSpan, SurfaceRecordPatternField};

use super::{invalid, mismatch, type_pattern, unknown_parts, CoveragePattern, PatternAnalysis};
use crate::typed::surface_expr::PureExpressionContext;

/// Why `Name { field }` does not match a value that is not a struct.
fn not_a_struct(name: &str, owner: SymbolId, context: &PureExpressionContext<'_>) -> String {
    let types = context.semantic_types();
    if types.struct_type(owner).is_some() {
        return format!("struct pattern `{name}` does not match the scrutinee type");
    }
    match types.adt(owner) {
        Some(adt) if adt.variants.iter().any(|variant| variant.spelling == name) => {
            format!("`{name}` is a constructor; write `{name} ({{ ... }})`")
        }
        Some(_) => format!("`{name}` is a type; write one of its constructors"),
        None => format!("`{name}` is not a struct; write `{{ ... }}` without the name"),
    }
}

pub(super) fn type_struct_pattern(
    name: &str,
    name_span: ByteSpan,
    fields: &[SurfaceRecordPatternField],
    span: ByteSpan,
    expected: &SemanticValueType,
    context: &PureExpressionContext<'_>,
) -> PatternAnalysis {
    let Some(owner) = context.type_target(name_span) else {
        // Name resolution reports the name.
        return PatternAnalysis {
            issues: Vec::new(),
            ..invalid(span, "")
        };
    };
    if context
        .semantic_types()
        .struct_type(owner)
        .is_some_and(|structure| !structure.construction_allowed)
    {
        return invalid(
            name_span,
            format!("struct representation `{name}` is private to its defining module"),
        );
    }
    let struct_mismatch = |message: String| match context.semantic_types().struct_type(owner) {
        Some(structure) => {
            let pattern = unknown_parts(TypedType::Named {
                name: structure.name.clone(),
                arguments: vec![TypedType::Hole; structure.type_parameters.len()],
            });
            mismatch(span, message, &pattern, expected)
        }
        None => invalid(span, message),
    };
    let SemanticTypeKey::Struct {
        owner: expected_owner,
        arguments,
    } = &expected.key
    else {
        return struct_mismatch(not_a_struct(name, owner, context));
    };
    if owner != *expected_owner {
        return struct_mismatch(format!(
            "struct pattern `{name}` does not match the scrutinee type"
        ));
    }
    let available = context
        .semantic_types()
        .instantiate_struct_fields(owner, arguments)
        .unwrap_or_default();

    let mut seen = BTreeSet::new();
    let mut children = Vec::with_capacity(fields.len());
    for field in fields {
        if !seen.insert(field.name.as_str()) {
            return invalid(
                field.name_span,
                format!("struct pattern repeats field {}", field.name),
            );
        }
        if field.optional {
            return invalid(
                field.span,
                "struct patterns do not support optional queries",
            );
        }
        let Some(available) = available.iter().find(|item| item.name == field.name) else {
            return invalid(
                field.name_span,
                format!("struct pattern field {} does not exist", field.name),
            );
        };
        children.push((
            field,
            type_pattern(&field.pattern, &available.type_ref, context),
        ));
    }

    let invalid = children.iter().any(|(_, child)| child.invalid);
    let mut locals = BTreeMap::new();
    let mut issues = Vec::new();
    for (_, child) in &children {
        locals.extend(child.locals.clone());
        issues.extend(child.issues.clone());
    }
    let coverage_fields = children
        .iter()
        .map(|(field, child)| (field.name.clone(), child.coverage.clone()))
        .collect::<Vec<_>>();
    let coverage = if coverage_fields
        .iter()
        .all(|(_, pattern)| matches!(pattern, CoveragePattern::Any))
    {
        CoveragePattern::Any
    } else {
        CoveragePattern::Record(coverage_fields)
    };

    PatternAnalysis {
        typed: TypedPattern::Record {
            fields: children
                .into_iter()
                .map(|(field, child)| TypedRecordPatternField {
                    name: field.name.clone(),
                    optional: false,
                    pattern: child.typed,
                    origin: field.span,
                })
                .collect(),
            type_ref: expected.type_ref.clone(),
            origin: span,
        },
        coverage,
        locals,
        issues,
        invalid,
    }
}
