use super::{error, type_ref_span, type_target, walk_module_types};
use crate::typed::TypedResolution;
use crate::{ResolvedModule, SymbolKind, TypedType};
use seseragi_syntax::{ByteRange, ByteSpan, Diagnostic, RelatedDiagnostic, TypeRef};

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
        // An alias such as `App<R> = Effect<R, Never, Int>` takes the
        // environment as one of its own arguments.
        let expanded = resolution.semantic_value_from_type_ref(type_ref).type_ref;
        let Some(environment) = environment_of(&expanded) else {
            return;
        };
        if let Some(argument) = arguments.iter().find(|argument| {
            resolution.semantic_value_from_type_ref(argument).type_ref == *environment
        }) {
            report(argument, resolved, resolution, diagnostics);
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

fn environment_of(type_ref: &TypedType) -> Option<&TypedType> {
    match type_ref {
        TypedType::Named { name, arguments } if name == "Effect" => arguments.first(),
        TypedType::ExternalNamed {
            canonical,
            arguments,
            ..
        } if is_effect_or_stream(canonical) => arguments.first(),
        _ => None,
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
