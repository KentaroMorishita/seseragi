use crate::typed::semantic_types::{SemanticTypeKey, SemanticValueType};
use crate::{TypedPattern, TypedRecordPatternField, TypedType};
use seseragi_syntax::{SurfacePattern, SurfaceRecordPatternField};

use super::literal;
use super::PureExpressionContext;

/// `pattern` for a value whose type nothing fixes, such as `y` after
/// `y <- Nothing`. The value never arrives, but the program after the pattern
/// still names what it binds, so targets need its names and its tests.
pub(super) fn typed_pattern(
    pattern: &SurfacePattern,
    context: &PureExpressionContext<'_>,
) -> TypedPattern {
    let child = |pattern: &SurfacePattern| typed_pattern(pattern, context);
    let children = |patterns: &[SurfacePattern]| patterns.iter().map(child).collect::<Vec<_>>();
    let type_ref = TypedType::Hole;
    let invalid = TypedPattern::Invalid {
        origin: pattern.span(),
    };
    match pattern {
        SurfacePattern::Integer { raw, span } => {
            literal::type_integer_pattern(raw, *span, &primitive("Int")).typed
        }
        SurfacePattern::Char { raw, span } => {
            literal::type_char_pattern(raw, *span, &primitive("Char")).typed
        }
        SurfacePattern::String { raw, span } => {
            literal::type_string_pattern(raw, *span, &primitive("String")).typed
        }
        SurfacePattern::Boolean { value, span } => {
            literal::type_boolean_pattern(*value, *span, &primitive("Bool")).typed
        }
        SurfacePattern::Unit { span } | SurfacePattern::Wildcard { span } => {
            TypedPattern::Wildcard {
                type_ref,
                origin: *span,
            }
        }
        SurfacePattern::Name {
            name,
            name_span,
            span,
        } => {
            // `Nothing >>= \y -> ...` is typed as a bind of the parameter.
            let Some(symbol) = context
                .binding_symbol(*name_span)
                .or_else(|| context.lambda_parameter_symbol(*name_span))
            else {
                return invalid;
            };
            TypedPattern::Binding {
                symbol,
                name: name.clone(),
                type_ref,
                origin: *span,
            }
        }
        SurfacePattern::Constructor {
            name,
            name_span,
            argument,
            span,
        } => {
            if let (Some(SurfacePattern::Record { fields, .. }), true, true) = (
                argument.as_deref(),
                name.contains('.'),
                context.type_target(*name_span).is_some(),
            ) {
                return TypedPattern::Record {
                    fields: typed_fields(fields, context),
                    type_ref,
                    origin: *span,
                };
            }
            let Some((_, variant)) = context
                .target(*name_span)
                .and_then(|target| context.semantic_types().constructor(target))
            else {
                return invalid;
            };
            if variant.payload.is_some() != argument.is_some() {
                return invalid;
            }
            TypedPattern::Constructor {
                symbol: variant.canonical.clone(),
                argument: argument.as_deref().map(child).map(Box::new),
                type_ref,
                origin: *span,
            }
        }
        SurfacePattern::Tuple { elements, span } => TypedPattern::Tuple {
            elements: children(elements),
            type_ref,
            origin: *span,
        },
        SurfacePattern::Array {
            elements,
            rest,
            span,
        } => TypedPattern::Array {
            elements: children(elements),
            rest: rest.as_deref().map(child).map(Box::new),
            type_ref,
            origin: *span,
        },
        SurfacePattern::List {
            elements,
            rest,
            span,
        } => TypedPattern::List {
            elements: children(elements),
            rest: rest.as_deref().map(child).map(Box::new),
            type_ref,
            origin: *span,
        },
        SurfacePattern::Record { fields, span } | SurfacePattern::Struct { fields, span, .. } => {
            TypedPattern::Record {
                fields: typed_fields(fields, context),
                type_ref,
                origin: *span,
            }
        }
        SurfacePattern::Error { .. } => invalid,
    }
}

fn typed_fields(
    fields: &[SurfaceRecordPatternField],
    context: &PureExpressionContext<'_>,
) -> Vec<TypedRecordPatternField> {
    fields
        .iter()
        .map(|field| TypedRecordPatternField {
            name: field.name.clone(),
            optional: field.optional,
            pattern: typed_pattern(&field.pattern, context),
            origin: field.span,
        })
        .collect()
}

fn primitive(name: &str) -> SemanticValueType {
    SemanticValueType {
        type_ref: TypedType::Named {
            name: name.to_owned(),
            arguments: Vec::new(),
        },
        key: SemanticTypeKey::Other,
    }
}
