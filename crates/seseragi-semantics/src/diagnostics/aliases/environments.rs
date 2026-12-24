use super::{error, type_ref_span, type_target, walk_module_types};
use crate::typed::TypedResolution;
use crate::{ResolvedModule, SymbolKind, TypedType};
use seseragi_syntax::{
    ByteRange, ByteSpan, Diagnostic, RelatedDiagnostic, TypeRecordField, TypeRef,
};

/// An environment is a record that names every service it needs, so it is
/// always known whether a service exists (spec 5.5). The operands of `R & S`
/// have a check of their own.
pub(super) fn collect(
    resolved: &ResolvedModule,
    resolution: &TypedResolution<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    walk_module_types(&resolved.declarations, &mut |type_ref: &TypeRef| {
        let TypeRef::Named {
            name,
            arguments,
            span,
        } = type_ref
        else {
            return;
        };
        let Some(first) = arguments.first() else {
            return;
        };
        if names_effect_or_stream(resolved, name, *span) {
            report(first, resolved, resolution, diagnostics);
            return;
        }
        // An alias such as `Handler<R> = Int -> Effect<R, Never, Int>` takes
        // environments as its own arguments.
        for (index, argument) in arguments.iter().enumerate() {
            if is_environment_argument(type_ref, index, resolution) {
                report(argument, resolved, resolution, diagnostics);
            }
        }
    });
}

fn names_effect_or_stream(resolved: &ResolvedModule, name: &str, span: ByteSpan) -> bool {
    match type_target(resolved, span) {
        Some(target) => resolved
            .symbols
            .get(target.0 as usize)
            .and_then(|symbol| symbol.canonical.as_deref())
            .is_some_and(is_effect_or_stream),
        None => name == "Effect",
    }
}

fn is_effect_or_stream(canonical: &str) -> bool {
    matches!(canonical, "std/prelude::Effect" | "std/stream::Stream")
}

/// No source can write this field name.
const MARKER: &str = "$environment";

/// Whether the alias that `type_ref` names uses its argument at `index` as an
/// environment, on its own or in `R & S`. The alias is expanded with a marked
/// record in place of the argument. A nominal type keeps the record as its own
/// argument, so only an alias can move it into an environment.
fn is_environment_argument(
    type_ref: &TypeRef,
    index: usize,
    resolution: &TypedResolution<'_>,
) -> bool {
    let mut marked = type_ref.clone();
    let TypeRef::Named {
        arguments, span, ..
    } = &mut marked
    else {
        return false;
    };
    arguments[index] = TypeRef::Record {
        closed: true,
        fields: vec![TypeRecordField {
            name: MARKER.to_owned(),
            name_span: *span,
            optional: false,
            type_ref: TypeRef::Hole { span: *span },
        }],
        span: *span,
    };
    has_marked_environment(&resolution.semantic_value_from_type_ref(&marked).type_ref)
}

fn has_marked_environment(type_ref: &TypedType) -> bool {
    let within = |types: &[TypedType]| types.iter().any(has_marked_environment);
    match type_ref {
        TypedType::Named { name, arguments } => {
            (name == "Effect" && arguments.first().is_some_and(is_marked)) || within(arguments)
        }
        TypedType::ExternalNamed {
            canonical,
            arguments,
            ..
        } => {
            (is_effect_or_stream(canonical) && arguments.first().is_some_and(is_marked))
                || within(arguments)
        }
        TypedType::Record { fields, .. } => fields
            .iter()
            .any(|field| has_marked_environment(&field.type_ref)),
        TypedType::Tuple { elements } => within(elements),
        TypedType::Function { parameter, result } => {
            has_marked_environment(parameter) || has_marked_environment(result)
        }
        TypedType::RequirementMerge { operands } => within(operands),
        TypedType::TypeFunction { body, .. } => has_marked_environment(body),
        TypedType::Hole | TypedType::TypeFunctionParameter { .. } => false,
    }
}

fn is_marked(environment: &TypedType) -> bool {
    match environment {
        TypedType::Record { fields, .. } => fields.iter().any(|field| field.name == MARKER),
        TypedType::RequirementMerge { operands } => operands.iter().any(is_marked),
        _ => false,
    }
}

fn report(
    environment: &TypeRef,
    resolved: &ResolvedModule,
    resolution: &TypedResolution<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let optional = match environment {
        TypeRef::Hole { .. } | TypeRef::RequirementMerge { .. } => return,
        TypeRef::Record { fields, .. } => {
            let Some(field) = fields.iter().find(|field| field.optional) else {
                return;
            };
            Some((field.name.clone(), field.name_span))
        }
        TypeRef::Named { span, .. } => {
            let parameter = type_target(resolved, *span)
                .and_then(|target| resolved.symbols.get(target.0 as usize))
                .is_none_or(|symbol| symbol.kind == SymbolKind::TypeParameter);
            if parameter {
                return;
            }
            match resolution
                .semantic_value_from_type_ref(environment)
                .type_ref
            {
                TypedType::Record { fields, .. } => {
                    let Some(field) = fields.into_iter().find(|field| field.optional) else {
                        return;
                    };
                    Some((field.name, *span))
                }
                TypedType::Hole
                | TypedType::RequirementMerge { .. }
                | TypedType::TypeFunctionParameter { .. } => return,
                _ => None,
            }
        }
        TypeRef::Tuple { .. } | TypeRef::Function { .. } => None,
    };
    let Some((name, span)) = optional else {
        diagnostics.push(error(
            "SES-E0001",
            "effect.environment-not-record",
            type_ref_span(environment),
        ));
        return;
    };
    let mut diagnostic = error("SES-E0001", "effect.environment-optional-field", span);
    diagnostic.related.push(RelatedDiagnostic {
        source: None,
        message: format!("`{name}` may be absent"),
        primary: ByteRange {
            start: span.start,
            end: span.end,
        },
    });
    diagnostics.push(diagnostic);
}
