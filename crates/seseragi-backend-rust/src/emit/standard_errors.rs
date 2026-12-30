use super::*;
use seseragi_syntax::{InterfaceExport, InterfaceType};
use std::sync::OnceLock;

pub(super) const ERROR_TYPES: &[&str] = &[
    "std/benchmark::BenchmarkFailure",
    "std/big-int::BigIntConversionError",
    "std/big-int::BigIntDivisionError",
    "std/big-int::BigIntParseError",
    "std/big-int::BigIntPowerError",
    "std/bytes/base64::Base64DecodeError",
    "std/bytes/hex::HexDecodeError",
    "std/bytes::ByteError",
    "std/bytes::BytesSliceError",
    "std/child-process::ChildProcessConfigError",
    "std/child-process::ChildProcessError",
    "std/child-process::ChildExitStatus",
    "std/collection::SizeError",
    "std/decimal::DecimalArithmeticError",
    "std/decimal::DecimalContextError",
    "std/decimal::DecimalConversionError",
    "std/decimal::DecimalParseError",
    "std/effect::ParallelismError",
    "std/effect::ScheduleError",
    "std/entropy::EntropyConfigError",
    "std/entropy::EntropyError",
    "std/fs::FileSystemError",
    "std/fs::FileSystemErrorKind",
    "std/fs::FileTextError",
    "std/http::HttpBuildError",
    "std/http::HttpError",
    "std/http/multipart::MultipartBuildError",
    "std/int::IntParseError",
    "std/log::LogError",
    "std/path::PathError",
    "std/prelude::ConsoleError",
    "std/prelude::Js.Error",
    "std/prelude::StdinError",
    "std/process::ProcessError",
    "std/queue::QueueClosed",
    "std/queue::QueueCreateError",
    "std/random::RandomConfigError",
    "std/random::RandomRangeError",
    "std/regex::RegexCompileError",
    "std/regex::RegexCompileErrorKind",
    "std/semaphore::SemaphoreCreateError",
    "std/stdin::StdinConfigError",
    "std/stream::BufferCapacityError",
    "std/text/grapheme::GraphemeSliceError",
    "std/text::TextSliceError",
    "std/text::Utf8DecodeError",
    "std/time::DateTimeError",
    "std/time::DurationError",
    "std/time::TimeZoneError",
    "std/web/dom::DomError",
    "std/web/file::BlobBuildError",
    "std/web/file::BlobReadError",
    "std/web/html::HtmlBuildError",
    "std/web/navigation::NavigationError",
    "std/web/navigation::UrlBuildError",
    "std/web/storage::StorageError",
];
const RELATED_TYPES: &[&str] = &[
    "std/text/unicode::NormalizationForm",
    "std/text/unicode::UnicodeGeneralCategory",
    "std/process::ProcessSignal",
    "std/child-process::ChildOutputChannel",
    "std/child-process::Executable",
    "std/child-process::ChildInput",
    "std/child-process::ChildEvent",
    "std/web/storage::StorageArea",
    "std/http::HttpEvent",
    "std/sse::SseBuildError",
    "std/sse::SseParseError",
    "std/stream::DropStrategy",
    "std/stream::BufferOverflowError",
    "std/stream::SignalStart",
    "std/web/html::LinkTarget",
    "std/websocket::WebSocketError",
];
// The std/regex records share the standard error evidence checks; their
// dictionaries come from native_regex_record_dictionary.
const REGEX_RECORDS: &[&str] = &[
    "std/regex::RegexOptions",
    "std/regex::RegexSpan",
    "std/regex::RegexCapture",
    "std/regex::RegexMatch",
];
// Standard enumerations and errors whose derived instances share the
// standard error evidence checks. Ord compares constructors in the order
// listed here, which is their declaration order.
const DERIVED_TYPES: &[(&str, &[&str], &[&str])] = &[
    ("std/prelude::Ordering", &["Eq", "Show", "Debug"], &[]),
    ("std/effect::LoopControl", &["Eq", "Show", "Debug"], &[]),
    ("std/log::LogLevel", &["Eq", "Show", "Debug"], &[]),
    ("std/log::LogValue", &["Show", "Debug"], &[]),
    ("std/log::LogEvent", &["Show", "Debug"], &[]),
    (
        "std/web/storage::StorageArea",
        &["Eq", "Show", "Debug"],
        &[],
    ),
    ("std/sse::SseBuildError", &["Eq", "Show", "Debug"], &[]),
    (
        "std/websocket::WebSocketError",
        &["Eq", "Show", "Debug"],
        &[],
    ),
    ("std/sse::SseParseError", &["Eq", "Show", "Debug"], &[]),
    ("std/number::RoundingMode", &["Eq", "Show"], &[]),
    ("std/stream::DropStrategy", &["Eq", "Show"], &[]),
    ("std/stream::BufferOverflowError", &["Eq", "Show"], &[]),
    ("std/stream::SignalStart", &["Eq", "Show"], &[]),
    ("std/web/html::LinkTarget", &["Eq", "Show"], &[]),
    ("std/int::IntDivisionError", &["Eq", "Show"], &[]),
    ("std/int::IntPowerError", &["Eq", "Show"], &[]),
    ("std/float::FloatParseError", &["Eq", "Show"], &[]),
    ("std/float::FloatConversionError", &["Eq", "Show"], &[]),
    (
        "std/child-process::ChildOutputChannel",
        &["Eq", "Ord", "Show"],
        &[
            "std/child-process::ChildStdout",
            "std/child-process::ChildStderr",
        ],
    ),
    (
        "std/http::HttpVersion",
        &["Eq", "Ord", "Show"],
        &[
            "std/http::HttpVersionUnknown",
            "std/http::Http1_0",
            "std/http::Http1_1",
            "std/http::Http2",
            "std/http::Http3",
        ],
    ),
    ("std/test::TestFailure", &["Eq", "Show"], &[]),
    ("std/bytes::Bytes", &["Show"], &[]),
    ("std/path::Path", &["Eq", "Show"], &[]),
    ("std/time::Instant", &["Eq", "Show"], &[]),
    ("std/time::Duration", &["Eq", "Ord", "Hash", "Show"], &[]),
    ("std/time::UtcOffset", &["Eq", "Show"], &[]),
    ("std/time::ZonedDateTime", &["Eq", "Show"], &[]),
    ("std/time::LocalResolution", &["Eq", "Show"], &[]),
    ("std/effect::ScheduleDecision", &["Eq", "Show"], &[]),
    ("std/child-process::ChildInput", &["Eq", "Show"], &[]),
    ("std/child-process::ChildEvent", &["Eq", "Show"], &[]),
    ("std/child-process::CapturedProcess", &["Eq", "Show"], &[]),
    ("std/http::Status", &["Eq", "Show"], &[]),
    ("std/http::Headers", &["Eq", "Show"], &[]),
    ("std/http::ResponseHead", &["Eq", "Show"], &[]),
    ("std/http::Response", &["Eq", "Show"], &[]),
    ("std/http::HttpEvent", &["Eq", "Show"], &[]),
    ("std/fs::FileMetadata", &["Eq"], &[]),
    ("std/fs::DirectoryEntry", &["Eq"], &[]),
    ("std/child-process::Executable", &["Eq", "Show"], &[]),
    ("std/json::Json", &["Eq"], &[]),
    ("std/json::JsonPathSegment", &["Eq", "Show"], &[]),
    ("std/json::DecodeErrorKind", &["Eq", "Show"], &[]),
    ("std/json::DecodeError", &["Eq", "Show"], &[]),
    ("std/json::JsonParseError", &["Eq", "Show"], &[]),
    ("std/json::JsonReadError", &["Eq", "Show"], &[]),
    (
        "std/fs::FileType",
        &["Eq", "Ord"],
        &[
            "std/fs::RegularFile",
            "std/fs::Directory",
            "std/fs::SymbolicLink",
            "std/fs::OtherFileType",
        ],
    ),
    (
        "std/fs::FileSystemOperation",
        &["Eq", "Ord"],
        &[
            "std/fs::ReadFile",
            "std/fs::WriteFile",
            "std/fs::OpenDirectory",
            "std/fs::ReadMetadata",
            "std/fs::CreateDirectory",
            "std/fs::RemovePath",
            "std/fs::MovePath",
            "std/fs::CanonicalizePath",
            "std/fs::CreateTemporary",
        ],
    ),
    ("std/fs::WriteMode", &["Eq"], &[]),
    (
        "std/process::ProcessSignal",
        &["Eq", "Ord"],
        &[
            "std/process::Interrupt",
            "std/process::Terminate",
            "std/process::Hangup",
            "std/process::Quit",
            "std/process::User1",
            "std/process::User2",
        ],
    ),
];
pub(super) fn constructor_slots(name: &str) -> Option<Vec<u32>> {
    if name == "std/web/dom::DomRuntimeError" {
        return Some(vec![0]);
    }
    (ERROR_TYPES.contains(&name) || RELATED_TYPES.contains(&name)).then(Vec::new)
}
fn eq_type(name: &str) -> bool {
    matches!(
        name,
        "std/benchmark::BenchmarkFailure"
            | "std/decimal::DecimalParseError"
            | "std/decimal::DecimalContextError"
            | "std/decimal::DecimalArithmeticError"
            | "std/decimal::DecimalConversionError"
            | "std/big-int::BigIntParseError"
            | "std/big-int::BigIntDivisionError"
            | "std/big-int::BigIntPowerError"
            | "std/big-int::BigIntConversionError"
            | "std/text::TextSliceError"
            | "std/text/grapheme::GraphemeSliceError"
            | "std/regex::RegexCompileError"
            | "std/regex::RegexCompileErrorKind"
            | "std/bytes/hex::HexDecodeError"
            | "std/bytes/base64::Base64DecodeError"
            | "std/collection::SizeError"
            | "std/int::IntParseError"
            | "std/bytes::ByteError"
            | "std/bytes::BytesSliceError"
            | "std/text::Utf8DecodeError"
            | "std/time::DateTimeError"
            | "std/time::DurationError"
            | "std/time::TimeZoneError"
            | "std/random::RandomRangeError"
            | "std/random::RandomConfigError"
            | "std/entropy::EntropyConfigError"
            | "std/entropy::EntropyError"
            | "std/effect::ScheduleError"
            | "std/effect::ParallelismError"
            | "std/queue::QueueCreateError"
            | "std/queue::QueueClosed"
            | "std/semaphore::SemaphoreCreateError"
            | "std/stream::BufferCapacityError"
            | "std/stdin::StdinConfigError"
            | "std/prelude::StdinError"
            | "std/path::PathError"
            | "std/fs::FileSystemErrorKind"
            | "std/child-process::ChildProcessConfigError"
            | "std/http::HttpBuildError"
            | "std/http/multipart::MultipartBuildError"
            | "std/web/dom::DomError"
            | "std/web/file::BlobBuildError"
            | "std/web/file::BlobReadError"
            | "std/web/navigation::NavigationError"
            | "std/web/navigation::UrlBuildError"
            | "std/web/storage::StorageError"
            | "std/web/html::HtmlBuildError"
            | "std/http::HttpError"
            | "std/process::ProcessError"
            | "std/child-process::ChildExitStatus"
            | "std/fs::FileSystemError"
            | "std/fs::FileTextError"
            | "std/child-process::ChildProcessError"
    )
}
fn contract(identity: &str) -> Option<(&'static str, &'static str)> {
    for name in [
        "std/text/unicode::NormalizationForm",
        "std/text/unicode::UnicodeGeneralCategory",
    ] {
        for class in ["Eq", "Show", "Debug", "Ord"] {
            if class == "Ord" && name.ends_with("::NormalizationForm") {
                continue;
            }
            if identity == format!("{class}<{name}>") {
                return Some((class, name));
            }
        }
    }
    for &name in REGEX_RECORDS {
        for class in ["Show", "Debug", "Eq", "Ord"] {
            if class == "Ord" && name != "std/regex::RegexSpan" {
                continue;
            }
            if identity == format!("{class}<{name}>") {
                return Some((class, name));
            }
        }
    }
    for &(name, classes, _) in DERIVED_TYPES {
        for &class in classes {
            if identity == format!("{class}<{name}>") {
                return Some((class, name));
            }
        }
    }
    for class in ["Show", "Debug"] {
        if identity == format!("{class}<std/process::ProcessSignal>") {
            return Some((class, "std/process::ProcessSignal"));
        }
    }
    for &name in ERROR_TYPES {
        for class in ["Show", "Debug", "Eq"] {
            if class == "Debug"
                && matches!(
                    name,
                    "std/benchmark::BenchmarkFailure"
                        | "std/int::IntParseError"
                        | "std/prelude::Js.Error"
                )
            {
                continue;
            }
            if class == "Eq" && !eq_type(name) {
                continue;
            }
            let expected = match (class, name) {
                ("Eq", "std/benchmark::BenchmarkFailure") => {
                    "std/benchmark::EqBenchmarkFailure".to_owned()
                }
                ("Eq", "std/collection::SizeError") => "std/collection::EqSizeError".to_owned(),
                _ => format!("{class}<{name}>"),
            };
            if identity == expected {
                return Some((class, name));
            }
        }
    }
    match identity {
        "std/web/dom::DomRuntimeError::Show" => Some(("Show", "std/web/dom::DomRuntimeError")),
        "std/web/dom::DomRuntimeError::Debug" => Some(("Debug", "std/web/dom::DomRuntimeError")),
        _ => None,
    }
}
pub(super) fn interface_type(
    ty: &InterfaceType,
    module: &str,
    parameters: &BTreeSet<String>,
) -> Option<CoreType> {
    let recur = |ty| interface_type(ty, module, parameters);
    Some(match ty {
        InterfaceType::Named { name, arguments } => CoreType::Named {
            name: if parameters.contains(name) || name.contains("::") {
                name.clone()
            } else if matches!(
                name.as_str(),
                "Unit"
                    | "Int"
                    | "Bool"
                    | "String"
                    | "Char"
                    | "Float"
                    | "Array"
                    | "List"
                    | "Maybe"
                    | "Either"
                    | "StdinError"
                    | "ConsoleError"
            ) {
                format!("std/prelude::{name}")
            } else {
                format!("{module}::{name}")
            },
            arguments: arguments.iter().map(recur).collect::<Option<_>>()?,
        },
        InterfaceType::ExternalNamed {
            canonical,
            arguments,
            ..
        } => CoreType::Named {
            name: canonical.clone(),
            arguments: arguments.iter().map(recur).collect::<Option<_>>()?,
        },
        InterfaceType::Function { parameter, result } => CoreType::Function {
            parameter: Box::new(recur(parameter)?),
            result: Box::new(recur(result)?),
        },
        InterfaceType::Record { closed, fields } => CoreType::Record {
            closed: *closed,
            fields: fields
                .iter()
                .map(|f| {
                    Some(seseragi_lowering::CoreRecordField {
                        name: f.name.clone(),
                        optional: f.optional,
                        type_ref: recur(&f.type_ref)?,
                    })
                })
                .collect::<Option<_>>()?,
        },
        InterfaceType::Tuple { elements } => CoreType::Tuple {
            elements: elements.iter().map(recur).collect::<Option<_>>()?,
        },
        _ => return None,
    })
}
// The constructors of `owner` whose payload is a record, each with the fields
// it declares, as Rust source for `native_standard_error_eq_dictionary`.
fn record_payload_fields(owner: &str) -> String {
    static FIELDS: OnceLock<BTreeMap<String, Vec<String>>> = OnceLock::new();
    FIELDS
        .get_or_init(|| {
            let mut result = BTreeMap::<String, Vec<String>>::new();
            for module in seseragi_project::standard_module_interfaces() {
                for export in module.exports {
                    let Some(owner) = export.constructor_of else {
                        continue;
                    };
                    let InterfaceType::Function { parameter, .. } = &export.scheme.type_ref else {
                        continue;
                    };
                    let InterfaceType::Record { fields, .. } = parameter.as_ref() else {
                        continue;
                    };
                    let fields = fields
                        .iter()
                        .map(|field| quoted(&field.name))
                        .collect::<Vec<_>>()
                        .join(", ");
                    result
                        .entry(owner)
                        .or_default()
                        .push(format!("({}, &[{fields}][..])", quoted(&export.symbol)));
                }
            }
            result
        })
        .get(owner)
        .map(|fields| fields.join(", "))
        .unwrap_or_default()
}
/// The `Eq` of a standard error, as Rust source.
pub(super) fn error_eq_dictionary(name: &str) -> String {
    // A nested standard error with record payloads brings its field
    // declarations along, so the nested payload compares as its own derived Eq
    // does.
    let nested: &[&str] = match name {
        "std/fs::FileTextError" => &["std/text::Utf8DecodeError"],
        _ => &[],
    };
    let fields = std::iter::once(name)
        .chain(nested.iter().copied())
        .map(record_payload_fields)
        .filter(|fields| !fields.is_empty())
        .collect::<Vec<_>>()
        .join(", ");
    format!("native_standard_error_eq_dictionary(&[{fields}])")
}
fn constructors() -> &'static BTreeMap<String, (InterfaceExport, CoreType)> {
    static CONSTRUCTORS: OnceLock<BTreeMap<String, (InterfaceExport, CoreType)>> = OnceLock::new();
    CONSTRUCTORS.get_or_init(|| {
        let mut result = BTreeMap::new();
        for module in seseragi_project::standard_module_interfaces() {
            for export in module.exports {
                if !export
                    .constructor_of
                    .as_deref()
                    .is_some_and(|name| constructor_slots(name).is_some())
                {
                    continue;
                }
                let parameters = export
                    .scheme
                    .type_parameters
                    .iter()
                    .map(|p| p.name.clone())
                    .collect();
                if let Some(ty) =
                    interface_type(&export.scheme.type_ref, &module.module, &parameters)
                {
                    result.insert(export.symbol.clone(), (export, ty));
                }
            }
        }
        result
    })
}
impl Backend<'_> {
    pub(super) fn validate_standard_error_evidence(
        &self,
        selected: &CoreCallEvidence,
        scope: &Scope,
    ) -> Result<bool> {
        let CoreInstanceEvidence::Standard {
            identity,
            type_arguments,
            evidence_arguments,
        } = &selected.evidence
        else {
            return Ok(false);
        };
        let Some((class, name)) = contract(identity) else {
            return Ok(false);
        };
        let generic = name == "std/web/dom::DomRuntimeError";
        let expected = CoreType::Named {
            name: name.into(),
            arguments: type_arguments.clone(),
        };
        if type_arguments.len() != usize::from(generic)
            || evidence_arguments.len() != usize::from(generic)
            || selected.constraint.name != class
            || selected.constraint.trait_identity.as_deref()
                != Some(format!("std/prelude::{class}").as_str())
            || selected.constraint.arguments.len() != 1
            || (!self.standard_member_spelling(&selected.constraint.arguments[0], name, scope)
                && (self.declared_method_type_kind(&selected.constraint.arguments[0], scope)
                    != Some(0)
                    || self.local_canonical_type(&selected.constraint.arguments[0], scope)?
                        != self.local_canonical_type(&expected, scope)?))
        {
            return Err(
                "Rust backend: standard error dictionary identity, type or children mismatch"
                    .into(),
            );
        }
        if generic {
            let child = &evidence_arguments[0];
            if !lists::standard_trait(child, class, &type_arguments[0]) {
                return Err("Rust backend: standard error child mismatch".into());
            }
            self.validate_display_child(child, class, scope)?;
        }
        Ok(true)
    }
    pub(super) fn standard_error_dictionary(
        &mut self,
        selected: &CoreCallEvidence,
        scope: &Scope,
    ) -> Result<Option<String>> {
        if !self.validate_standard_error_evidence(selected, scope)? {
            return Ok(None);
        }
        let CoreInstanceEvidence::Standard {
            identity,
            evidence_arguments,
            ..
        } = &selected.evidence
        else {
            unreachable!()
        };
        let (class, name) = contract(identity).unwrap();
        if name == "std/time::Duration" {
            match class {
                "Ord" => return Ok(Some("native_duration_ord_dictionary()".into())),
                "Hash" => return Ok(Some("native_duration_hash_dictionary()".into())),
                _ => {}
            }
        }
        if REGEX_RECORDS.contains(&name) {
            return Ok(Some(format!(
                "native_regex_record_dictionary({}, {})",
                quoted(name),
                quoted(match class {
                    "Show" => "show",
                    "Debug" => "debug",
                    "Ord" => "compare",
                    _ => "eq",
                })
            )));
        }
        if let Some((_, _, order)) = DERIVED_TYPES.iter().find(|(owner, ..)| *owner == name) {
            if class == "Ord" {
                return Ok(Some(format!(
                    "native_standard_declaration_ord_dictionary(&[{}])",
                    order
                        .iter()
                        .map(|tag| quoted(tag))
                        .collect::<Vec<_>>()
                        .join(", ")
                )));
            }
        }
        if class == "Ord" {
            return Ok(Some("native_unicode_category_ord_dictionary()".into()));
        }
        if class == "Eq" && name == "std/json::Json" {
            return Ok(Some("native_json_eq_dictionary()".into()));
        }
        if class == "Eq" && name.starts_with("std/json::") {
            return Ok(Some(format!(
                "native_json_error_eq_dictionary({})",
                quoted(name)
            )));
        }
        if class == "Eq" {
            return Ok(Some(error_eq_dictionary(name)));
        }
        let children = self.evidence(evidence_arguments, scope)?;
        Ok(Some(format!(
            "native_standard_error_dictionary({}, {}, {children})",
            quoted(name),
            quoted(match class {
                "Show" => "show",
                "Debug" => "debug",
                _ => "eq",
            })
        )))
    }
    pub(super) fn standard_error_constructor(
        &mut self,
        name: &str,
        arguments: &[CoreExpr],
        evidence: &[CoreCallEvidence],
        actual: &CoreType,
        scope: &Scope,
    ) -> Result<Option<String>> {
        let Some((export, signature)) = constructors().get(name) else {
            return Ok(None);
        };
        if scope.contains(name) {
            return Ok(None);
        }
        if !evidence.is_empty()
            || arguments.len() > usize::from(matches!(signature, CoreType::Function { .. }))
        {
            return Err(
                "Rust backend: standard error constructor arity or evidence mismatch".into(),
            );
        }
        let variables = export
            .scheme
            .type_parameters
            .iter()
            .map(|p| (p.name.clone(), p.arity))
            .collect();
        let mut bindings = BTreeMap::new();
        let mut remaining = signature;
        for argument in arguments {
            let CoreType::Function { parameter, result } = remaining else {
                unreachable!()
            };
            let ty = local::method_argument_type(argument)
                .ok_or("Rust backend: missing error constructor payload type")?;
            self.match_local_type(parameter, &ty, &variables, &mut bindings, scope)?;
            remaining = result;
        }
        self.match_local_type(remaining, actual, &variables, &mut bindings, scope)?;
        let value = if matches!(signature, CoreType::Function { .. }) {
            format!("V::fun(vec![], |_, value| V::adt({}, value))", quoted(name))
        } else {
            format!("V::adt({}, V::Unit)", quoted(name))
        };
        Ok(Some(if arguments.is_empty() {
            value
        } else {
            format!("({value}).apply({})", self.expr(&arguments[0], scope)?)
        }))
    }
}
