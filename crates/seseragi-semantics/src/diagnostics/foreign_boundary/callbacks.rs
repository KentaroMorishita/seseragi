//! The written lifetimes of callbacks and the release Tasks of `retained`
//! ones (spec 7.11, `SES-F0001`).

use seseragi_syntax::{
    ByteRange, ByteSpan, CallbackLifetime, Diagnostic, DiagnosticSeverity, ForeignCallMode,
    ForeignRelease, RelatedDiagnostic, SurfaceForeignMember, SurfaceParameter, TypeRef,
};

use super::{type_ref_span, TypedResolution};
use crate::TypedType;

struct Registering<'a> {
    name: &'a str,
    return_type: &'a TypeRef,
    span: ByteSpan,
}

/// Checks the functions of one block or namespace: a registration and its
/// release Task are always written side by side. `blocks` are the members of
/// every block of the module, where another member may yield a registration.
pub(super) fn check(
    members: &[SurfaceForeignMember],
    blocks: &[&[SurfaceForeignMember]],
    resolution: &TypedResolution<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let mut registering = Vec::new();
    for member in members {
        match member {
            SurfaceForeignMember::Function {
                mode,
                name,
                parameters,
                callback_lifetimes,
                return_type,
                span,
                ..
            } => {
                for written in callback_lifetimes {
                    let parameter = &parameters[written.parameter];
                    let typed = resolution
                        .semantic_value_from_type_ref(&parameter.type_ref)
                        .type_ref;
                    if !matches!(typed, TypedType::Function { .. } | TypedType::Hole) {
                        diagnostics.push(error(
                            "foreign.callback-lifetime-not-function",
                            type_ref_span(&parameter.type_ref),
                            *span,
                            format!("`{}` of {name} is not a function", parameter.name),
                        ));
                    } else if written.lifetime != CallbackLifetime::DuringCall
                        && *mode != ForeignCallMode::Task
                    {
                        diagnostics.push(error(
                            "foreign.callback-lifetime-requires-task",
                            written.span,
                            *span,
                            format!("{name} is a pure function"),
                        ));
                    }
                }
                if *mode == ForeignCallMode::Task
                    && callback_lifetimes
                        .iter()
                        .any(|written| written.lifetime == CallbackLifetime::Retained)
                {
                    registering.push(Registering {
                        name,
                        return_type,
                        span: *span,
                    });
                }
            }
            SurfaceForeignMember::Namespace { members, .. } => {
                check(members, blocks, resolution, diagnostics)
            }
            SurfaceForeignMember::OpaqueType { .. } | SurfaceForeignMember::Value { .. } => {}
        }
    }

    for registration in &registering {
        let releases = releases(members)
            .filter(|(release, ..)| release.registration == registration.name)
            .collect::<Vec<_>>();
        let Some((first, rest)) = releases.split_first() else {
            diagnostics.push(error(
                "foreign.retained-without-release",
                registration.span,
                registration.span,
                format!("{} registers a retained callback", registration.name),
            ));
            continue;
        };
        for (release, ..) in rest {
            diagnostics.push(error(
                "foreign.release-duplicate",
                release.registration_span,
                first.3,
                format!("{} already has this release Task", registration.name),
            ));
        }
        let token = resolution
            .semantic_value_from_type_ref(registration.return_type)
            .type_ref;
        if !is_opaque(members, &token) {
            diagnostics.push(error(
                "foreign.registration-type",
                type_ref_span(registration.return_type),
                registration.span,
                format!("{} registers a retained callback", registration.name),
            ));
        } else if let Some(other) = blocks
            .iter()
            .find_map(|members| other_producer(members, registration.span, &token, resolution))
        {
            diagnostics.push(error(
                "foreign.registration-type",
                type_ref_span(registration.return_type),
                other,
                "the host can also pass this type to the program here".to_owned(),
            ));
        }
    }

    for (release, parameters, return_type, span) in releases(members) {
        let Some(registration) = registering
            .iter()
            .find(|registration| registration.name == release.registration)
        else {
            diagnostics.push(error(
                "foreign.release-target",
                release.registration_span,
                span,
                "this Task releases a registration".to_owned(),
            ));
            continue;
        };
        let typed = |type_ref: &TypeRef| resolution.semantic_value_from_type_ref(type_ref).type_ref;
        let takes_registration = matches!(parameters, [parameter]
            if typed(&parameter.type_ref) == typed(registration.return_type));
        if !takes_registration || !is_unit(&typed(return_type)) {
            diagnostics.push(error(
                "foreign.release-signature",
                span,
                registration.span,
                format!("{} returns the registration", registration.name),
            ));
        }
    }
}

fn releases(
    members: &[SurfaceForeignMember],
) -> impl Iterator<Item = (&ForeignRelease, &[SurfaceParameter], &TypeRef, ByteSpan)> {
    members.iter().filter_map(|member| match member {
        SurfaceForeignMember::Function {
            release: Some(release),
            parameters,
            return_type,
            span,
            ..
        } => Some((release, parameters.as_slice(), return_type, *span)),
        _ => None,
    })
}

/// Whether `type_ref` is an opaque type of this block without parameters.
fn is_opaque(members: &[SurfaceForeignMember], type_ref: &TypedType) -> bool {
    let TypedType::Named { name, arguments } = type_ref else {
        return *type_ref == TypedType::Hole;
    };
    arguments.is_empty()
        && members.iter().any(|member| {
            matches!(member, SurfaceForeignMember::OpaqueType { name: opaque, type_parameters, .. }
                if type_parameters.is_empty()
                    && (opaque == name || name.ends_with(&format!(".{opaque}"))))
        })
}

/// Another place where the host passes the registration type to the program:
/// such a value would have no release.
fn other_producer(
    members: &[SurfaceForeignMember],
    registering: ByteSpan,
    token: &TypedType,
    resolution: &TypedResolution<'_>,
) -> Option<ByteSpan> {
    let typed = |type_ref: &TypeRef| resolution.semantic_value_from_type_ref(type_ref).type_ref;
    members.iter().find_map(|member| match member {
        SurfaceForeignMember::Function {
            parameters,
            return_type,
            span,
            ..
        } => {
            let returned = *span != registering && passes(&typed(return_type), token, true);
            (returned
                || parameters
                    .iter()
                    .any(|parameter| passes(&typed(&parameter.type_ref), token, false)))
            .then_some(*span)
        }
        SurfaceForeignMember::Value { type_ref, span, .. } => {
            passes(&typed(type_ref), token, true).then_some(*span)
        }
        SurfaceForeignMember::Namespace { members, .. } => {
            other_producer(members, registering, token, resolution)
        }
        SurfaceForeignMember::OpaqueType { .. } => None,
    })
}

/// Whether a value of `type_ref` lets the host pass `token` to the program.
/// `from_host` says which side the value comes from; the parameter of a
/// function goes the other way.
fn passes(type_ref: &TypedType, token: &TypedType, from_host: bool) -> bool {
    if type_ref == token {
        return from_host;
    }
    match type_ref {
        TypedType::Named { name, arguments }
        | TypedType::ExternalNamed {
            canonical: name,
            arguments,
            ..
        } => {
            if name.ends_with("Js.Callback") {
                return arguments.iter().enumerate().any(|(index, argument)| {
                    passes(argument, token, from_host == (index + 1 == arguments.len()))
                });
            }
            // The host can add elements to an array that the program shares.
            let shared = name.ends_with("Js.MutableArray");
            arguments.iter().any(|argument| {
                passes(argument, token, from_host) || shared && passes(argument, token, true)
            })
        }
        TypedType::Record { fields, .. } => fields
            .iter()
            .any(|field| passes(&field.type_ref, token, from_host)),
        TypedType::Tuple { elements } => elements
            .iter()
            .any(|element| passes(element, token, from_host)),
        TypedType::Function { parameter, result } => {
            passes(parameter, token, !from_host) || passes(result, token, from_host)
        }
        _ => false,
    }
}

fn is_unit(type_ref: &TypedType) -> bool {
    match type_ref {
        TypedType::Named { name, arguments } => name == "Unit" && arguments.is_empty(),
        TypedType::ExternalNamed { canonical, .. } => canonical == "std/prelude::Unit",
        TypedType::Tuple { elements } => elements.is_empty(),
        TypedType::Hole => true,
        _ => false,
    }
}

fn error(key: &str, primary: ByteSpan, related: ByteSpan, message: String) -> Diagnostic {
    let range = |span: ByteSpan| ByteRange {
        start: span.start,
        end: span.end,
    };
    Diagnostic {
        type_difference: None,
        inference_conflict: None,
        id: String::new(),
        code: "SES-F0001".to_owned(),
        severity: DiagnosticSeverity::Error,
        message_key: key.to_owned(),
        primary: range(primary),
        related: vec![RelatedDiagnostic {
            source: None,
            message,
            primary: range(related),
        }],
        fixes: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    fn keys(members: &str) -> Vec<String> {
        let source = format!("foreign \"typescript\" from \"./host.mjs\" {{\n{members}\n}}\n");
        crate::semantic_diagnostics("artifact/foreign/main.ssrg", &source)
            .diagnostics
            .into_iter()
            .map(|diagnostic| diagnostic.message_key)
            .collect()
    }

    const ON: &str = "  opaque type R\n  task fn on listener: retained (String -> Unit) -> R\n";
    const OFF: &str = "  task fn off registration: R -> Unit = release on\n";

    #[test]
    fn accepts_a_registration_with_its_release() {
        assert_eq!(keys(&format!("{ON}{OFF}")), Vec::<String>::new());
        assert_eq!(
            keys("  task fn each visit: until-settled (String -> Unit) -> Unit\n  pure fn once visit: during-call (String -> Unit) -> Unit\n"),
            Vec::<String>::new()
        );
    }

    #[test]
    fn a_registration_may_go_back_to_the_host() {
        let inner = "  namespace inner {\n    opaque type S\n    task fn on listener: retained (String -> Unit) -> inner.S\n    task fn off registration: inner.S -> Unit = release on\n  }\n";
        for member in [
            "  task fn describe registration: R -> String\n",
            "  task fn every registrations: Array<R> -> Unit\n",
            "  task fn ask choose: (String -> R) -> Unit\n",
            "  task fn raw choose: Js.Callback<String, R> -> Unit\n",
            inner,
        ] {
            assert_eq!(
                keys(&format!("{ON}{OFF}{member}")),
                Vec::<String>::new(),
                "{member}"
            );
        }
    }

    #[test]
    fn reports_each_broken_rule() {
        for (members, expected) in [
            (ON.to_owned(), "foreign.retained-without-release"),
            (
                "  task fn each visit: until-settled String -> Unit\n".to_owned(),
                "foreign.callback-lifetime-not-function",
            ),
            (
                "  pure fn each visit: until-settled (String -> Unit) -> Unit\n".to_owned(),
                "foreign.callback-lifetime-requires-task",
            ),
            (
                format!("{ON}{OFF}  task fn off2 registration: R -> Unit = release on\n"),
                "foreign.release-duplicate",
            ),
            (
                format!("{ON}{OFF}  task fn other -> R\n"),
                "foreign.registration-type",
            ),
            (
                format!("{ON}{OFF}  namespace inner {{\n    task fn other -> R\n  }}\n"),
                "foreign.registration-type",
            ),
            (
                format!("{ON}{OFF}}}\nforeign \"typescript\" from \"./other.mjs\" {{\n  task fn other -> R\n"),
                "foreign.registration-type",
            ),
            (
                format!("{ON}{OFF}  task fn all -> Array<R>\n"),
                "foreign.registration-type",
            ),
            (
                format!("{ON}{OFF}  task fn maybe -> Js.NullOr<R>\n"),
                "foreign.registration-type",
            ),
            (
                format!("{ON}{OFF}  task fn record -> {{ last: R }}\n"),
                "foreign.registration-type",
            ),
            (
                format!("{ON}{OFF}  task fn give use: (R -> Unit) -> Unit\n"),
                "foreign.registration-type",
            ),
            (
                format!("{ON}{OFF}  task fn raw use: Js.Callback<R, Unit> -> Unit\n"),
                "foreign.registration-type",
            ),
            (
                format!("{ON}{OFF}  task fn fill into: Js.MutableArray<R> -> Unit\n"),
                "foreign.registration-type",
            ),
            (
                "  task fn on listener: retained (String -> Unit) -> String\n  task fn off registration: String -> Unit = release on\n".to_owned(),
                "foreign.registration-type",
            ),
            (
                "  opaque type R\n  task fn open -> R\n  task fn off registration: R -> Unit = release open\n".to_owned(),
                "foreign.release-target",
            ),
            (
                format!("{ON}  task fn off registration: R -> String = release on\n"),
                "foreign.release-signature",
            ),
        ] {
            assert_eq!(keys(&members), [expected], "{members}");
        }
    }
}
