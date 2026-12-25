//! A `foreign "typescript"` member whose type cannot cross the host boundary
//! is a compile error (spec 7.7, `SES-F0001`), not a defect when it is called.
//!
//! The types that cross are those the TypeScript lowering has a codec for
//! (`foreign_codec_with_parameters` in `seseragi-lowering`): primitives, the
//! `Js.*` boundary types, `Array`, tuples, records, functions, `Bytes`,
//! `BigInt`, `Decimal`, the opaque types of the module's foreign blocks and
//! the member's type parameters. A type imported from another user module is
//! not reported, because it may be an opaque type of that module's foreign
//! block.

mod callbacks;

use std::collections::BTreeSet;

use seseragi_syntax::{
    ByteRange, ByteSpan, Diagnostic, DiagnosticSeverity, ForeignCallMode, RelatedDiagnostic,
    SurfaceForeignMember, TypeRef,
};

use crate::{ResolvedModule, TypedType};

use super::TypedResolution;

pub(super) fn collect_foreign_boundary_diagnostics(
    resolved: &ResolvedModule,
    resolution: &TypedResolution<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let mut opaque = BTreeSet::new();
    for module in &resolved.foreign_modules {
        collect_opaque_names(&module.members, "", resolution, &mut opaque);
    }
    let blocks = resolved
        .foreign_modules
        .iter()
        .map(|module| module.members.as_slice())
        .collect::<Vec<_>>();
    for module in &resolved.foreign_modules {
        if module.language != "typescript" {
            continue;
        }
        check_members(&module.members, resolution, &opaque, diagnostics);
        callbacks::check(&module.members, &blocks, resolution, diagnostics);
    }
}

/// `path` is the namespace path that a reference to the type is written with,
/// such as `events.` for `events.Token`.
fn collect_opaque_names(
    members: &[SurfaceForeignMember],
    path: &str,
    resolution: &TypedResolution<'_>,
    names: &mut BTreeSet<String>,
) {
    for member in members {
        match member {
            SurfaceForeignMember::OpaqueType {
                name, name_span, ..
            } => {
                names.insert(format!("{path}{name}"));
                if let Some(canonical) = resolution
                    .declaration_symbol(*name_span, crate::SymbolKind::Type)
                    .and_then(|symbol| symbol.canonical.clone())
                {
                    names.insert(canonical);
                }
            }
            SurfaceForeignMember::Namespace { name, members, .. } => {
                collect_opaque_names(members, &format!("{path}{name}."), resolution, names)
            }
            SurfaceForeignMember::Function { .. } | SurfaceForeignMember::Value { .. } => {}
        }
    }
}

fn check_members(
    members: &[SurfaceForeignMember],
    resolution: &TypedResolution<'_>,
    opaque: &BTreeSet<String>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    for member in members {
        match member {
            SurfaceForeignMember::Function {
                type_parameters,
                mode,
                name,
                parameters,
                rest_parameter,
                return_type,
                span,
                ..
            } => {
                if *rest_parameter {
                    if let Some(rest) = parameters.last() {
                        check_rest_type(&rest.type_ref, name, *span, resolution, diagnostics);
                    }
                }
                check_promise_result(return_type, *mode, name, *span, resolution, diagnostics);
                let parameters_in_scope = type_parameters
                    .iter()
                    .map(|parameter| parameter.name.clone())
                    .collect::<BTreeSet<_>>();
                let types = parameters
                    .iter()
                    .map(|parameter| &parameter.type_ref)
                    .chain(std::iter::once(return_type));
                for type_ref in types {
                    check_type(
                        type_ref,
                        name,
                        *span,
                        resolution,
                        opaque,
                        &parameters_in_scope,
                        diagnostics,
                    );
                }
            }
            SurfaceForeignMember::Value {
                name,
                type_ref,
                span,
                ..
            } => check_type(
                type_ref,
                name,
                *span,
                resolution,
                opaque,
                &BTreeSet::new(),
                diagnostics,
            ),
            SurfaceForeignMember::Namespace { members, .. } => {
                check_members(members, resolution, opaque, diagnostics)
            }
            SurfaceForeignMember::OpaqueType { .. } => {}
        }
    }
}

fn check_type(
    type_ref: &TypeRef,
    member: &str,
    declaration: ByteSpan,
    resolution: &TypedResolution<'_>,
    opaque: &BTreeSet<String>,
    type_parameters: &BTreeSet<String>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let typed = resolution.semantic_value_from_type_ref(type_ref).type_ref;
    let Some(blocked) = blocked_type(&typed, opaque, type_parameters) else {
        return;
    };
    let span = type_ref_span(type_ref);
    diagnostics.push(Diagnostic {
        type_difference: None,
        inference_conflict: None,
        id: String::new(),
        code: "SES-F0001".to_owned(),
        severity: DiagnosticSeverity::Error,
        message_key: "foreign.boundary-type-unsupported".to_owned(),
        primary: ByteRange {
            start: span.start,
            end: span.end,
        },
        related: vec![RelatedDiagnostic {
            source: None,
            message: format!("{blocked} cannot cross the TypeScript boundary of {member}"),
            primary: ByteRange {
                start: declaration.start,
                end: declaration.end,
            },
        }],
        fixes: Vec::new(),
    });
}

/// A rest parameter's elements are spread into the host call, so its type
/// is `Array<A>` (spec 7.8).
fn check_rest_type(
    type_ref: &TypeRef,
    member: &str,
    declaration: ByteSpan,
    resolution: &TypedResolution<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let typed = resolution.semantic_value_from_type_ref(type_ref).type_ref;
    let is_array = match &typed {
        TypedType::Named { name, arguments } => name == "Array" && arguments.len() == 1,
        TypedType::ExternalNamed {
            canonical,
            arguments,
            ..
        } => canonical == "std/prelude::Array" && arguments.len() == 1,
        TypedType::Hole => true,
        _ => false,
    };
    if is_array {
        return;
    }
    let span = type_ref_span(type_ref);
    diagnostics.push(Diagnostic {
        type_difference: None,
        inference_conflict: None,
        id: String::new(),
        code: "SES-F0001".to_owned(),
        severity: DiagnosticSeverity::Error,
        message_key: "foreign.rest-parameter-not-array".to_owned(),
        primary: ByteRange {
            start: span.start,
            end: span.end,
        },
        related: vec![RelatedDiagnostic {
            source: None,
            message: format!("the rest parameter of {member} must be an Array"),
            primary: ByteRange {
                start: declaration.start,
                end: declaration.end,
            },
        }],
        fixes: Vec::new(),
    });
}

/// A `task` waits for the promise of the host and names the type inside it,
/// and a `pure` function gives no promise (spec 7.3).
fn check_promise_result(
    type_ref: &TypeRef,
    mode: ForeignCallMode,
    member: &str,
    declaration: ByteSpan,
    resolution: &TypedResolution<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let typed = resolution.semantic_value_from_type_ref(type_ref).type_ref;
    if !gives_promise(&typed) {
        return;
    }
    let (message_key, message) = match mode {
        ForeignCallMode::Task => (
            "foreign.task-result-promise",
            format!("the task {member} waits for the promise that the host returns"),
        ),
        ForeignCallMode::Pure => (
            "foreign.pure-result-promise",
            format!("the pure function {member} cannot return a promise"),
        ),
    };
    let span = type_ref_span(type_ref);
    diagnostics.push(Diagnostic {
        type_difference: None,
        inference_conflict: None,
        id: String::new(),
        code: "SES-F0001".to_owned(),
        severity: DiagnosticSeverity::Error,
        message_key: message_key.to_owned(),
        primary: ByteRange {
            start: span.start,
            end: span.end,
        },
        related: vec![RelatedDiagnostic {
            source: None,
            message,
            primary: ByteRange {
                start: declaration.start,
                end: declaration.end,
            },
        }],
        fixes: Vec::new(),
    });
}

/// Whether the value itself can be a promise, and not only something in it.
fn gives_promise(value: &TypedType) -> bool {
    let (name, arguments) = match value {
        TypedType::Named { name, arguments } => (name.as_str(), arguments),
        TypedType::ExternalNamed {
            canonical,
            arguments,
            ..
        } => (
            canonical
                .strip_prefix("std/prelude::")
                .unwrap_or(canonical.as_str()),
            arguments,
        ),
        _ => return false,
    };
    match name {
        "Js.Promise" => true,
        "Js.NullOr" | "Js.Nullable" | "Js.UndefinedOr" => arguments.iter().any(gives_promise),
        _ => false,
    }
}

/// The first type inside `value` that has no foreign codec, named as written.
fn blocked_type(
    value: &TypedType,
    opaque: &BTreeSet<String>,
    type_parameters: &BTreeSet<String>,
) -> Option<String> {
    let inner = |value: &TypedType| blocked_type(value, opaque, type_parameters);
    match value {
        TypedType::Named { name, arguments } => {
            // An opaque type crosses as the host object whatever its type
            // arguments are (spec 7.2).
            if opaque.contains(name) {
                return None;
            }
            match (name.as_str(), arguments.len()) {
                (name, 0) if type_parameters.contains(name) => None,
                (
                    "Unit" | "Bool" | "Char" | "String" | "Int" | "Float" | "BigInt" | "Never"
                    | "Js.Unknown" | "Js.Object" | "Js.Number" | "Js.String" | "Js.Null"
                    | "Js.Undefined",
                    0,
                ) => None,
                ("Array", 1)
                | ("Js.NullOr" | "Js.Nullable" | "Js.UndefinedOr" | "Js.Promise", 1)
                | ("Js.MutableArray", 1) => inner(&arguments[0]),
                ("Js.Callback", 2) => None,
                _ => Some(name.clone()),
            }
        }
        TypedType::ExternalNamed {
            name,
            canonical,
            arguments,
        } => {
            if opaque.contains(canonical) {
                return None;
            }
            match canonical.as_str() {
                "std/bytes::Bytes"
                | "std/big-int::BigInt"
                | "std/decimal::Decimal"
                | "std/prelude::Unit"
                | "std/prelude::Bool"
                | "std/prelude::Char"
                | "std/prelude::String"
                | "std/prelude::Int"
                | "std/prelude::Float"
                | "std/prelude::Never"
                | "std/prelude::Js.Unknown"
                | "std/prelude::Js.Object"
                | "std/prelude::Js.Number"
                | "std/prelude::Js.String"
                | "std/prelude::Js.Null"
                | "std/prelude::Js.Undefined"
                    if arguments.is_empty() =>
                {
                    None
                }
                "std/prelude::Array"
                | "std/prelude::Js.NullOr"
                | "std/prelude::Js.Nullable"
                | "std/prelude::Js.UndefinedOr"
                | "std/prelude::Js.Promise"
                | "std/prelude::Js.MutableArray"
                    if arguments.len() == 1 =>
                {
                    inner(&arguments[0])
                }
                "std/prelude::Js.Callback" if arguments.len() == 2 => None,
                canonical if canonical.starts_with("std/") => Some(name.clone()),
                // Another user module's type may be an opaque type of its
                // foreign block, which crosses as a host object.
                _ => None,
            }
        }
        TypedType::Function { parameter, result } => inner(parameter).or_else(|| inner(result)),
        TypedType::Tuple { elements } => elements.iter().find_map(inner),
        TypedType::Record { fields, .. } => fields.iter().find_map(|field| inner(&field.type_ref)),
        _ => None,
    }
}

fn type_ref_span(type_ref: &TypeRef) -> ByteSpan {
    match type_ref {
        TypeRef::Named { span, .. }
        | TypeRef::Hole { span }
        | TypeRef::Record { span, .. }
        | TypeRef::Tuple { span, .. }
        | TypeRef::Function { span, .. }
        | TypeRef::RequirementMerge { span, .. } => *span,
    }
}
