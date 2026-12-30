fn native_error_tag(value: &V) -> &'static str {
    let V::Adt(value) = value else {
        panic!("Rust ABI: standard error variant")
    };
    value.get().0.rsplit("::").next().unwrap()
}

// Show gives a String as it is; Debug quotes and escapes it.
fn native_error_string(debug: bool, value: &str) -> String {
    if debug {
        let mut output = String::new();
        native_string_debug_into(value, &mut output);
        output
    } else {
        value.to_owned()
    }
}

fn native_error_record(debug: bool, tag: &str, value: &V, fields: &[(&str, bool)]) -> String {
    let fields = fields
        .iter()
        .map(|(name, is_string)| {
            let field = value.field(name);
            let text = if *is_string {
                native_error_string(debug, native_text(&field))
            } else {
                field.render()
            };
            format!("{name}: {text}")
        })
        .collect::<Vec<_>>()
        .join(", ");
    format!("{tag} {{ {fields} }}")
}

fn native_error_scalar(value: V, debug: bool) -> String {
    match value {
        V::Text(_) if debug => native_primitive_display_dictionary("Debug<std/prelude::String>")
            .field("debug")
            .apply(value)
            .render(),
        V::Char(_) if debug => native_display(|| native_char_debug(value)).render(),
        _ => native_display(|| V::text(&value.render())).render(),
    }
}

// A scalar payload of a standard error, parenthesized when it is negative.
// At the depth bound the scalar is elided to a bare "…", as on TS.
fn native_error_payload(value: V, debug: bool) -> String {
    let negative = native_display_within_bound() && native_is_negative(&value);
    native_parenthesized(&native_error_scalar(value, debug), negative)
}

fn native_offset_text(offset: &V) -> String {
    let seconds = native_time_offset_seconds(offset);
    let mut buf = Vec::with_capacity(9);
    native_time_push_offset(&mut buf, seconds);
    String::from_utf8(buf).expect("ASCII offset")
}

fn native_zoned_text(zoned: &V) -> String {
    let [_, local, offset, zone] = native_time_parts::<4>(zoned, "std/time::ZonedDateTime");
    let (id, version) = native_time_zone_fields(zone);
    format!(
        "{}{}[{id}|{version}]",
        native_time_format_local(local),
        native_offset_text(offset)
    )
}

fn native_local_resolution_text(value: &V) -> String {
    let payload = value.payload();
    match native_error_tag(value) {
        "Unique" => format!("Unique {}", native_zoned_text(&payload)),
        "Ambiguous" => format!(
            "Ambiguous {{ earlier: {}, later: {} }}",
            native_zoned_text(&payload.field("earlier")),
            native_zoned_text(&payload.field("later"))
        ),
        "Gap" => format!(
            "Gap {{ transition: {}, offsetBefore: {}, offsetAfter: {} }}",
            native_time_instant(&payload.field("transition")).decimal(),
            native_offset_text(&payload.field("offsetBefore")),
            native_offset_text(&payload.field("offsetAfter"))
        ),
        _ => panic!("Rust ABI: LocalResolution variant"),
    }
}

// Use the same scalar Show for direct calls and nested values. Neither
// headers nor byte buffers contribute their contents to the display.
fn native_value_payload(name: &str, value: &V) -> String {
    native_display(|| V::string(native_standard_error_text(name, value, false, None))).render()
}

fn native_response_head_text(head: &V) -> String {
    format!(
        "ResponseHead {{ version: {}, status: {}, headers: {} }}",
        native_error_tag(&head.field("version")),
        native_value_payload("std/http::Status", &head.field("status")),
        native_value_payload("std/http::Headers", &head.field("headers"))
    )
}

fn native_standard_error_text(
    name: &str,
    value: &V,
    debug: bool,
    child: Option<(&V, &V)>,
) -> String {
    match name {
        "std/bytes::Bytes" => return native_bytes(value).len().to_string(),
        "std/path::Path" => return native_path_text(value).to_owned(),
        "std/time::Duration" => {
            return native_duration_nanoseconds(value)
                .expect("Duration")
                .to_string()
        }
        "std/time::Instant" => return native_time_instant(value).decimal().to_owned(),
        "std/time::UtcOffset" => return native_offset_text(value),
        "std/time::ZonedDateTime" => return native_zoned_text(value),
        "std/time::LocalResolution" => return native_local_resolution_text(value),
        "std/http::Status" => return native_http_int(native_http_inner(value, name)).to_string(),
        "std/http::Headers" => return native_http_header_entries(value).len().to_string(),
        "std/http::ResponseHead" => return native_response_head_text(value),
        "std/http::Response" => {
            return format!(
                "Response {{ head: {}, body: {}, trailers: {} }}",
                native_response_head_text(&value.field("head")),
                native_value_payload("std/bytes::Bytes", &value.field("body")),
                native_value_payload("std/http::Headers", &value.field("trailers"))
            )
        }
        "std/child-process::CapturedProcess" => {
            return format!(
                "CapturedProcess {{ status: {}, stdout: {}, stderr: {} }}",
                native_standard_error_text(
                    "std/child-process::ChildExitStatus",
                    &value.field("status"),
                    debug,
                    None
                ),
                native_value_payload("std/bytes::Bytes", &value.field("stdout")),
                native_value_payload("std/bytes::Bytes", &value.field("stderr"))
            )
        }
        _ => {}
    }
    if matches!(name, "std/prelude::ConsoleError" | "std/log::LogError") {
        let name = if name == "std/log::LogError" {
            "LogError"
        } else {
            "ConsoleError"
        };
        return if debug {
            format!("{name} {{ message: \"<redacted>\" }}")
        } else {
            format!("{name}: {}", native_text(&value.field("message")))
        };
    }
    if name == "std/prelude::Js.Error" {
        return format!(
            "Js.Error({}): {}",
            value.field("phase").render(),
            value.field("message").render()
        );
    }
    if matches!(
        name,
        "std/path::PathError"
            | "std/fs::FileSystemError"
            | "std/fs::FileSystemErrorKind"
            | "std/fs::FileTextError"
            | "std/text::Utf8DecodeError"
    ) {
        return native_filesystem_display(name, value, debug);
    }
    if name == "std/regex::RegexCompileError" {
        return format!(
            "RegexCompileError {{ kind: {}, offset: {} }}",
            native_standard_error_text(
                "std/regex::RegexCompileErrorKind",
                &value.field("kind"),
                debug,
                None
            ),
            value.field("offset").render()
        );
    }
    if name == "std/json::DecodeError" {
        return native_json_decode_error_text(value, debug);
    }
    if name == "std/log::LogEvent" {
        return native_log_event_text(value, debug);
    }
    let tag = native_error_tag(value);
    let payload = value.payload();
    match name {
        "std/effect::ScheduleDecision" => match tag {
            "ScheduleStop" => tag.into(),
            _ => format!(
                "{tag} {}",
                native_value_payload("std/time::Duration", &payload)
            ),
        },
        "std/child-process::Executable" => match tag {
            "SearchPath" => format!("{tag} {}", native_text(&payload)),
            _ => format!("{tag} {}", native_value_payload("std/path::Path", &payload)),
        },
        "std/child-process::ChildInput" => match tag {
            "SignalChild" => format!("{tag} {}", native_error_tag(&payload)),
            "WriteChildStdin" => format!(
                "{tag} {}",
                native_value_payload("std/bytes::Bytes", &payload)
            ),
            _ => tag.into(),
        },
        "std/child-process::ChildEvent" => match tag {
            "ChildExitedWith" => format!(
                "{tag} ({})",
                native_standard_error_text(
                    "std/child-process::ChildExitStatus",
                    &payload,
                    debug,
                    None
                )
            ),
            _ => format!(
                "{tag} {}",
                native_value_payload("std/bytes::Bytes", &payload)
            ),
        },
        "std/http::HttpEvent" => {
            let body = match tag {
                "ResponseBodyChunk" => native_value_payload("std/bytes::Bytes", &payload),
                "ResponseTrailers" => native_value_payload("std/http::Headers", &payload),
                _ => native_response_head_text(&payload),
            };
            format!("{tag} {body}")
        }
        "std/web/file::BlobReadError" if tag == "BlobReadLimitExceeded" => native_error_record(
            debug,
            tag,
            &payload,
            &[("limitBytes", false), ("sizeBytes", false)],
        ),
        "std/http/multipart::MultipartBuildError"
        | "std/web/file::BlobBuildError"
        | "std/web/file::BlobReadError"
        | "std/sse::SseBuildError"
        | "std/websocket::WebSocketError"
        | "std/sse::SseParseError" => match payload {
            V::Unit => tag.into(),
            _ => format!("{tag} {}", native_error_payload(payload, debug)),
        },
        "std/log::LogValue" => format!("{tag} {}", native_error_payload(payload, debug)),
        "std/json::JsonPathSegment" => native_json_path_segment_text(value, debug),
        "std/json::DecodeErrorKind" => {
            format!(
                "{tag} {}",
                native_error_string(debug, native_text(&payload))
            )
        }
        "std/json::JsonParseError" => native_json_parse_error_text(value, debug),
        "std/json::JsonReadError" => match tag {
            "JsonSyntaxFailure" => {
                format!("{tag} ({})", native_json_parse_error_text(&payload, debug))
            }
            _ => format!("{tag} {}", native_json_decode_error_text(&payload, debug)),
        },
        "std/benchmark::BenchmarkFailure" => format!("{tag} {}", native_text(&payload)),
        "std/prelude::StdinError" => match tag {
            "InvalidStdinUtf8" => native_error_record(debug, tag, &payload, &[("offset", false)]),
            "StdinLineTooLong" => {
                native_error_record(debug, tag, &payload, &[("limitBytes", false)])
            }
            "StdinUnavailable"
            | "StdinReadFailure"
            | "ConcurrentStdinRead"
            | "StdinPositionOverflow" => tag.into(),
            _ => panic!("Rust ABI: StdinError variant"),
        },
        "std/int::IntParseError" | "std/big-int::BigIntParseError" => match tag {
            "EmptyInt" | "IntOutsideRange" | "EmptyBigInt" => tag.into(),
            "InvalidIntDigit" | "InvalidBigIntDigit" => {
                native_error_record(debug, tag, &payload, &[("offset", false), ("radix", false)])
            }
            _ => format!("{tag} {}", native_error_payload(payload, false)),
        },
        "std/decimal::DecimalParseError" => {
            native_error_record(debug, tag, &payload, &[("offset", false)])
        }
        "std/big-int::BigIntDivisionError"
        | "std/text/unicode::NormalizationForm"
        | "std/text/unicode::UnicodeGeneralCategory"
        | "std/process::ProcessSignal"
        | "std/big-int::BigIntConversionError"
        | "std/decimal::DecimalArithmeticError"
        | "std/decimal::DecimalConversionError"
        | "std/entropy::EntropyError"
        | "std/queue::QueueClosed" => tag.into(),
        "std/big-int::BigIntPowerError"
        | "std/decimal::DecimalContextError"
        | "std/random::RandomConfigError"
        | "std/entropy::EntropyConfigError"
        | "std/effect::ScheduleError"
        | "std/effect::ParallelismError"
        | "std/collection::SizeError"
        | "std/stream::BufferCapacityError"
        | "std/stream::BufferOverflowError"
        | "std/queue::QueueCreateError"
        | "std/semaphore::SemaphoreCreateError" => {
            format!("{tag} {}", native_error_payload(payload, false))
        }
        "std/stdin::StdinConfigError" | "std/bytes::ByteError" => {
            format!(
                "{tag} {}",
                native_scalar_payload(&payload, payload.render())
            )
        }
        "std/time::DurationError" => {
            if tag == "NegativeDuration" {
                format!("{tag} {}", native_error_payload(payload, false))
            } else {
                tag.into()
            }
        }
        "std/random::RandomRangeError" => {
            if tag == "InvalidProbability" {
                format!("{tag} {}", native_error_payload(payload, false))
            } else {
                native_error_record(
                    debug,
                    tag,
                    &payload,
                    &[("lower", false), ("upperExclusive", false)],
                )
            }
        }
        "std/bytes::BytesSliceError"
        | "std/text::TextSliceError"
        | "std/text/grapheme::GraphemeSliceError" => native_error_record(
            debug,
            tag,
            &payload,
            &[("start", false), ("end", false), ("length", false)],
        ),
        "std/bytes/hex::HexDecodeError" | "std/bytes/base64::Base64DecodeError" => {
            if matches!(tag, "OddHexLength" | "InvalidBase64Length") {
                format!(
                    "{tag} {}",
                    native_scalar_payload(&payload, payload.render())
                )
            } else {
                native_error_record(debug, tag, &payload, &[("offset", false)])
            }
        }
        "std/process::ProcessError" => match tag {
            "UnsupportedProcessSignal" | "ReservedProcessSignal" => {
                format!(
                    "{tag} {}",
                    native_display(|| V::text(native_error_tag(&payload))).render()
                )
            }
            "InvalidArgumentEncoding" => format!("{tag} {}", native_error_payload(payload, debug)),
            "InvalidEnvironmentName" | "InvalidEnvironmentEncoding" => {
                format!("{tag} {}", native_error_payload(payload, debug))
            }
            _ => tag.into(),
        },
        "std/child-process::ChildProcessConfigError" => match tag {
            "EmptyExecutableName" => tag.into(),
            "ArgumentContainsNul" => {
                native_error_record(debug, tag, &payload, &[("index", false), ("offset", false)])
            }
            _ => format!(
                "{tag} {}",
                if matches!(payload, V::Text(_)) {
                    native_error_string(debug, native_text(&payload))
                } else {
                    native_scalar_payload(&payload, payload.render())
                }
            ),
        },
        "std/child-process::ChildExitStatus" => match tag {
            "ChildSignaled" => format!("{tag} {}", native_error_tag(&payload)),
            "ChildHostTerminated" => format!(
                "{tag} {}",
                native_error_string(debug, native_text(&payload))
            ),
            _ => format!(
                "{tag} {}",
                native_scalar_payload(&payload, payload.render())
            ),
        },
        "std/child-process::ChildProcessError" => match tag {
            "ChildInputAfterClose" => tag.into(),
            "UnsupportedChildSignal" => format!("{tag} {}", native_error_tag(&payload)),
            "ChildInputFailed" | "ChildWaitFailed" | "ChildTerminationFailed" => {
                format!(
                    "{tag} {}",
                    native_error_string(debug, native_text(&payload))
                )
            }
            "ChildSpawnFailed" => {
                let executable = payload.field("executable");
                let executable_name = native_error_tag(&executable);
                let path = if executable_name == "SearchPath" {
                    native_text(&executable.payload()).to_owned()
                } else {
                    native_path_text(&executable.payload()).to_owned()
                };
                format!(
                    "{tag} {{ executable: {executable_name} {}, detail: {} }}",
                    native_error_string(debug, &path),
                    native_error_string(debug, native_text(&payload.field("detail")))
                )
            }
            "ChildOutputReadFailed" => format!(
                "{tag} {{ channel: {}, detail: {} }}",
                native_error_tag(&payload.field("channel")),
                native_error_string(debug, native_text(&payload.field("detail")))
            ),
            "ChildOutputLimitExceeded" => format!(
                "{tag} {{ channel: {}, limitBytes: {} }}",
                native_error_tag(&payload.field("channel")),
                payload.field("limitBytes").render()
            ),
            _ => panic!("Rust ABI: ChildProcessError variant"),
        },
        "std/time::DateTimeError" => match tag {
            "InvalidDate" => native_error_record(
                debug,
                tag,
                &payload,
                &[("year", false), ("month", false), ("day", false)],
            ),
            "InvalidTime" => native_error_record(
                debug,
                tag,
                &payload,
                &[
                    ("hour", false),
                    ("minute", false),
                    ("second", false),
                    ("nanosecond", false),
                ],
            ),
            "InvalidUtcOffsetSeconds" => format!(
                "{tag} {}",
                native_scalar_payload(&payload, payload.render())
            ),
            "InvalidDateTimeText" => {
                native_error_record(debug, tag, &payload, &[("offset", false)])
            }
            _ => panic!("Rust ABI: DateTimeError variant"),
        },
        "std/time::TimeZoneError" => {
            if tag == "TimeZoneDatabaseVersionMismatch" {
                native_error_record(
                    debug,
                    tag,
                    &payload,
                    &[("required", true), ("actual", true)],
                )
            } else {
                format!(
                    "{tag} {}",
                    native_error_string(debug, native_text(&payload))
                )
            }
        }
        "std/http::HttpBuildError" => match tag {
            "HttpUrlContainsUserInfo" | "HttpUrlContainsFragment" => tag.into(),
            "InvalidHttpUrl" => native_error_record(debug, tag, &payload, &[("offset", false)]),
            "InvalidHeaderValue" => {
                native_error_record(debug, tag, &payload, &[("name", true), ("offset", false)])
            }
            "InvalidHttpStatus" | "InvalidHttpBodyLimit" => format!(
                "{tag} {}",
                native_scalar_payload(&payload, payload.render())
            ),
            _ => format!(
                "{tag} {}",
                native_error_string(debug, native_text(&payload))
            ),
        },
        "std/http::HttpError" => match tag {
            "HttpClientUnavailable" => tag.into(),
            "HttpRequestLengthMismatch" => native_error_record(
                debug,
                tag,
                &payload,
                &[("declared", false), ("actual", false)],
            ),
            "HttpResponseBodyLimitExceeded" => {
                native_error_record(debug, tag, &payload, &[("limitBytes", false)])
            }
            _ => format!(
                "{tag} {}",
                native_error_string(debug, native_text(&payload))
            ),
        },
        "std/web/navigation::UrlBuildError" => match tag {
            "UrlContainsUserInfo" => tag.into(),
            "InvalidUrl" | "InvalidPercentEncoding" => {
                native_error_record(debug, tag, &payload, &[("offset", false)])
            }
            _ => format!(
                "{tag} {}",
                native_error_string(debug, native_text(&payload))
            ),
        },
        "std/web/navigation::NavigationError" => {
            if tag == "CrossOriginNavigation" {
                native_error_record(
                    debug,
                    tag,
                    &payload,
                    &[("expected", true), ("actual", true)],
                )
            } else {
                format!(
                    "{tag} {}",
                    native_error_string(debug, native_text(&payload))
                )
            }
        }
        "std/web/storage::StorageError" => {
            let area = payload.field("area");
            let area = native_error_tag(&area);
            let message = native_error_string(debug, native_text(&payload.field("message")));
            if tag == "StorageQuotaExceeded" {
                format!(
                    "{tag} {{ area: {area}, key: {}, message: {message} }}",
                    native_error_string(debug, native_text(&payload.field("key")))
                )
            } else {
                format!("{tag} {{ area: {area}, message: {message} }}")
            }
        }
        "std/regex::RegexCompileErrorKind" => match tag {
            "UnexpectedRegexToken" | "DuplicateCaptureName" | "UnsupportedRegexFeature" => {
                format!("{tag} {}", native_error_payload(payload, debug))
            }
            _ => tag.into(),
        },
        "std/prelude::Ordering"
        | "std/effect::LoopControl"
        | "std/log::LogLevel"
        | "std/web/storage::StorageArea"
        | "std/number::RoundingMode"
        | "std/stream::DropStrategy"
        | "std/stream::SignalStart"
        | "std/web/html::LinkTarget"
        | "std/int::IntDivisionError"
        | "std/float::FloatConversionError"
        | "std/child-process::ChildOutputChannel"
        | "std/http::HttpVersion" => tag.into(),
        "std/int::IntPowerError" => match tag {
            "NegativeIntExponent" => format!("{tag} {}", native_error_payload(payload, false)),
            _ => tag.into(),
        },
        "std/float::FloatParseError" => match tag {
            "InvalidFloat" => native_error_record(debug, tag, &payload, &[("offset", false)]),
            _ => tag.into(),
        },
        "std/test::TestFailure" => match tag {
            "AssertionFailed" => {
                let maybe = |value: V| {
                    if value.tagged("std/prelude::Just") {
                        format!(
                            "Just {}",
                            native_error_string(debug, native_text(&value.payload()))
                        )
                    } else {
                        "Nothing".to_owned()
                    }
                };
                format!(
                    "{tag} {{ message: {}, expected: {}, actual: {} }}",
                    native_error_string(debug, native_text(&payload.field("message"))),
                    maybe(payload.field("expected")),
                    maybe(payload.field("actual"))
                )
            }
            "ExpectedTypedFailure" => tag.into(),
            _ => format!(
                "{tag} {}",
                native_error_string(debug, native_text(&payload))
            ),
        },
        "std/web/html::HtmlBuildError" => format!("{tag} {}", native_error_payload(payload, debug)),
        "std/web/dom::DomError" => match tag {
            "DomTargetAlreadyMounted" | "DomTargetRemoved" => tag.into(),
            "HydrationMismatch" => {
                let path = payload.field("path");
                let V::Array(path) = path else {
                    panic!("Rust ABI: hydration path")
                };
                format!(
                    "{tag} {{ path: [{}], expected: {}, actual: {} }}",
                    path.get()
                        .iter()
                        .map(V::render)
                        .collect::<Vec<_>>()
                        .join(", "),
                    native_error_scalar(payload.field("expected"), debug),
                    native_error_scalar(payload.field("actual"), debug)
                )
            }
            _ => format!("{tag} {}", native_error_payload(payload, debug)),
        },
        "std/web/dom::DomRuntimeError" => {
            let text = if tag == "DomFailure" {
                let grouped = native_display_within_bound() && native_is_application(&payload);
                let text = native_display(|| {
                    V::text(&native_standard_error_text(
                        "std/web/dom::DomError",
                        &payload,
                        debug,
                        None,
                    ))
                })
                .render();
                native_parenthesized(&text, grouped)
            } else {
                let (render, grouping) = child.expect("Rust ABI: dispatch failure dictionary");
                native_payload_text(render, grouping, payload)
            };
            format!("{tag} {text}")
        }
        _ => panic!("Rust ABI: standard error display type {name}"),
    }
}

// A path is an Array, so its segments are not parenthesized; a negative index
// is.
// Nothing in a LogEvent is redacted.
fn native_log_event_text(event: &V, debug: bool) -> String {
    let method = if debug { "debug" } else { "show" };
    let string = native_primitive_display_dictionary(if debug {
        "Debug<std/prelude::String>"
    } else {
        "Show<std/prelude::String>"
    });
    let message = string.field(method).apply(event.field("message")).render();
    let value = native_standard_error_dictionary("std/log::LogValue", method, vec![]);
    let pair = native_tuple_display_dictionary(vec![string, value], debug);
    let fields = native_list_display_dictionary(pair, debug)
        .field(method)
        .apply(event.field("fields"))
        .render();
    format!(
        "LogEvent {{ level: {}, message: {message}, fields: {fields} }}",
        native_error_tag(&event.field("level"))
    )
}

fn native_json_path_segment_text(segment: &V, debug: bool) -> String {
    let tag = native_error_tag(segment);
    let payload = segment.payload();
    if tag == "JsonField" {
        format!(
            "{tag} {}",
            native_error_string(debug, native_text(&payload))
        )
    } else {
        format!("{tag} {}", native_error_payload(payload, false))
    }
}

fn native_json_path_text(path: &V, debug: bool) -> String {
    let V::Array(path) = path else {
        panic!("Rust ABI: expected a JSON path")
    };
    let segments = path
        .get()
        .iter()
        .map(|segment| native_json_path_segment_text(segment, debug))
        .collect::<Vec<_>>();
    format!("[{}]", segments.join(", "))
}

// DecodeError is a struct, so it is not parenthesized as a payload.
fn native_json_decode_error_text(error: &V, debug: bool) -> String {
    format!(
        "DecodeError {{ path: {}, kind: {} }}",
        native_json_path_text(&error.field("path"), debug),
        native_standard_error_text(
            "std/json::DecodeErrorKind",
            &error.field("kind"),
            debug,
            None
        )
    )
}

fn native_json_parse_error_text(error: &V, debug: bool) -> String {
    let tag = native_error_tag(error);
    let payload = error.payload();
    if tag == "InvalidJsonSyntax" {
        native_error_record(
            debug,
            tag,
            &payload,
            &[("offset", false), ("message", true)],
        )
    } else {
        format!(
            "{tag} {{ path: {}, field: {} }}",
            native_json_path_text(&payload.field("path"), debug),
            native_error_string(debug, native_text(&payload.field("field")))
        )
    }
}

// Eq of the std/json errors. A record compares only the fields it declares,
// as a derived Eq does, also inside a nested payload.
pub fn native_json_error_eq_dictionary(name: &'static str) -> V {
    V::dict(vec![(
        "eq",
        V::fun(vec![V::text(name)], |c, left| {
            V::fun(vec![c[0].clone(), left], |c, right| {
                V::Bool(native_json_error_equal(native_text(&c[0]), &c[1], &right))
            })
        }),
    )])
}

fn native_json_path_equal(left: &V, right: &V) -> bool {
    let (V::Array(left), V::Array(right)) = (left, right) else {
        panic!("Rust ABI: expected a JSON path")
    };
    let (left, right) = (left.get(), right.get());
    left.len() == right.len()
        && left
            .iter()
            .zip(right.iter())
            .all(|(x, y)| native_standard_error_equal(x, y))
}

fn native_json_error_equal(name: &str, left: &V, right: &V) -> bool {
    match name {
        "std/json::DecodeError" => {
            native_json_path_equal(&left.field("path"), &right.field("path"))
                && native_standard_error_equal(&left.field("kind"), &right.field("kind"))
        }
        "std/json::JsonParseError" => {
            let tag = native_error_tag(left);
            if tag != native_error_tag(right) {
                return false;
            }
            let (x, y) = (left.payload(), right.payload());
            if tag == "InvalidJsonSyntax" {
                native_standard_error_equal(&x.field("offset"), &y.field("offset"))
                    && native_standard_error_equal(&x.field("message"), &y.field("message"))
            } else {
                native_json_path_equal(&x.field("path"), &y.field("path"))
                    && native_standard_error_equal(&x.field("field"), &y.field("field"))
            }
        }
        "std/json::JsonReadError" => {
            let tag = native_error_tag(left);
            tag == native_error_tag(right)
                && native_json_error_equal(
                    if tag == "JsonSyntaxFailure" {
                        "std/json::JsonParseError"
                    } else {
                        "std/json::DecodeError"
                    },
                    &left.payload(),
                    &right.payload(),
                )
        }
        _ => native_standard_error_equal(left, right),
    }
}

fn native_standard_error_equal(left: &V, right: &V) -> bool {
    match (left, right) {
        (V::Unit, V::Unit) => true,
        (V::Int(a), V::Int(b)) => a == b,
        (V::Char(a), V::Char(b)) => a == b,
        (V::Text(a), V::Text(b)) => a.get() == b.get(),
        // An Instant carries its nanoseconds as a BigInt.
        (V::BigInt(a), V::BigInt(b)) => a.get().compare(b.get()).is_eq(),
        (V::Adt(a), V::Adt(b)) => {
            a.get().0 == b.get().0 && native_standard_error_equal(&a.get().1, &b.get().1)
        }
        // The path of a hydration mismatch.
        (V::Array(a), V::Array(b)) => {
            a.get().len() == b.get().len()
                && a.get()
                    .iter()
                    .zip(b.get())
                    .all(|(x, y)| native_standard_error_equal(x, y))
        }
        (V::Record(_) | V::HtmlStyleRecord(_), V::Record(_) | V::HtmlStyleRecord(_)) => {
            let a = left.record_fields();
            let b = right.record_fields();
            a.len() == b.len()
                && a.iter().all(|(key, value)| {
                    b.get(key)
                        .is_some_and(|right| native_standard_error_equal(value, right))
                })
        }
        _ => false,
    }
}

// A record payload compares only the fields its constructor declares, as a
// derived Eq does: a wider record passed through width subtyping keeps its
// extra fields at run time, and they must not decide equality.
pub fn native_standard_error_eq_dictionary(record_fields: &[(&'static str, &[&'static str])]) -> V {
    let declared = record_fields
        .iter()
        .map(|(tag, fields)| {
            V::Array(Shared::new(
                std::iter::once(V::text(tag))
                    .chain(fields.iter().map(|field| V::text(field)))
                    .collect(),
            ))
        })
        .collect();
    V::dict(vec![(
        "eq",
        V::fun(vec![V::Array(Shared::new(declared))], |c, left| {
            V::fun(vec![c[0].clone(), left], |c, right| {
                V::Bool(native_standard_error_declared_equal(&c[1], &right, &c[0]))
            })
        }),
    )])
}

// `declared` lists the record payloads of the compared type and of the
// standard types nested in it, so a nested payload such as the InvalidUtf8
// of a FileTextError also compares only its declared fields.
fn native_standard_error_declared_equal(left: &V, right: &V, declared: &V) -> bool {
    match (left, right) {
        (V::Adt(a), V::Adt(b)) => {
            let ((tag, x), (other, y)) = (a.get(), b.get());
            if tag != other {
                return false;
            }
            match *tag {
                "std/random::InvalidProbability" => {
                    return native_float_compare(native_float(x), native_float(y)).is_eq();
                }
                "std/time::Duration" => {
                    return native_duration_nanoseconds(left).expect("Duration")
                        == native_duration_nanoseconds(right).expect("Duration");
                }
                "std/time::ZonedDateTime" => {
                    let [a, _, offset_a, zone_a] = native_time_parts::<4>(left, tag);
                    let [b, _, offset_b, zone_b] = native_time_parts::<4>(right, tag);
                    return native_time_instant(a)
                        .compare(native_time_instant(b))
                        .is_eq()
                        && native_time_offset_seconds(offset_a)
                            == native_time_offset_seconds(offset_b)
                        && native_time_zone_fields(zone_a) == native_time_zone_fields(zone_b);
                }
                "std/http::Headers" => {
                    let a = native_http_header_entries(left);
                    let b = native_http_header_entries(right);
                    return a.len() == b.len()
                        && a.iter().zip(b).all(|(x, y)| {
                            let (name_a, value_a) = native_http_header_entry_parts(x);
                            let (name_b, value_b) = native_http_header_entry_parts(y);
                            name_a == name_b && native_text(value_a) == native_text(value_b)
                        });
                }
                _ => {}
            }
            let V::Array(entries) = declared else {
                return native_standard_error_equal(left, right);
            };
            let fields = entries.get().iter().find_map(|entry| match entry {
                V::Array(entry) if native_text(&entry.get()[0]) == *tag => {
                    Some(entry.get()[1..].to_vec())
                }
                _ => None,
            });
            let Some(fields) = fields else {
                return native_standard_error_declared_equal(x, y, declared);
            };
            let (x, y) = (x.record_fields(), y.record_fields());
            fields.iter().all(|field| {
                let field = native_text(field);
                match (x.get(field), y.get(field)) {
                    (Some(x), Some(y)) => native_standard_error_declared_equal(x, y, declared),
                    (None, None) => true,
                    _ => false,
                }
            })
        }
        (V::Record(_) | V::HtmlStyleRecord(_), V::Record(_) | V::HtmlStyleRecord(_)) => {
            let a = left.record_fields();
            let b = right.record_fields();
            a.len() == b.len()
                && a.iter().all(|(key, value)| {
                    b.get(key).is_some_and(|right| {
                        native_standard_error_declared_equal(value, right, declared)
                    })
                })
        }
        (V::Bytes(a), V::Bytes(b)) => a.get() == b.get(),
        _ => native_standard_error_equal(left, right),
    }
}

/// Orders durations by length.
pub fn native_duration_ord_dictionary() -> V {
    fn order(left: &V, right: &V) -> std::cmp::Ordering {
        native_duration_nanoseconds(left)
            .expect("Duration")
            .cmp(&native_duration_nanoseconds(right).expect("Duration"))
    }
    V::dict(vec![
        (
            "eq",
            V::fun(vec![], |_, left| {
                V::fun(vec![left], |c, right| V::Bool(order(&c[0], &right).is_eq()))
            }),
        ),
        (
            "compare",
            V::fun(vec![], |_, left| {
                V::fun(vec![left], |c, right| {
                    V::adt(
                        match order(&c[0], &right) {
                            std::cmp::Ordering::Less => "std/prelude::Less",
                            std::cmp::Ordering::Equal => "std/prelude::Equal",
                            std::cmp::Ordering::Greater => "std/prelude::Greater",
                        },
                        V::Unit,
                    )
                })
            }),
        ),
    ])
}

/// The hash of the nanoseconds, by the rule of `Hash<BigInt>`.
pub fn native_duration_hash_dictionary() -> V {
    V::dict(vec![(
        "hash",
        V::fun(vec![], |_, value| {
            let mut nanoseconds = native_duration_nanoseconds(&value).expect("Duration");
            let mut state = 0x811c_9dc5_u32.wrapping_mul(0x0100_0193);
            loop {
                state = (state ^ nanoseconds as u32).wrapping_mul(0x0100_0193);
                nanoseconds >>= 32;
                if nanoseconds == 0 {
                    return V::Int(i64::from(state as i32));
                }
            }
        }),
    )])
}

// Ord of a standard enumeration: constructors compare in declaration order.
pub fn native_standard_declaration_ord_dictionary(tags: &[&'static str]) -> V {
    fn index(order: &V, value: &V) -> usize {
        let (V::Array(order), V::Adt(value)) = (order, value) else {
            panic!("Rust ABI: expected a standard enumeration")
        };
        order
            .get()
            .iter()
            .position(|tag| native_text(tag) == value.get().0)
            .expect("Rust ABI: expected a declared constructor")
    }
    let order = V::Array(Shared::new(tags.iter().map(|tag| V::text(tag)).collect()));
    V::dict(vec![
        (
            "eq",
            V::fun(vec![order.clone()], |c, left| {
                V::fun(vec![c[0].clone(), left], |c, right| {
                    V::Bool(index(&c[0], &c[1]) == index(&c[0], &right))
                })
            }),
        ),
        (
            "compare",
            V::fun(vec![order], |c, left| {
                V::fun(vec![c[0].clone(), left], |c, right| {
                    V::adt(
                        match index(&c[0], &c[1]).cmp(&index(&c[0], &right)) {
                            std::cmp::Ordering::Less => "std/prelude::Less",
                            std::cmp::Ordering::Equal => "std/prelude::Equal",
                            std::cmp::Ordering::Greater => "std/prelude::Greater",
                        },
                        V::Unit,
                    )
                })
            }),
        ),
    ])
}

pub fn native_standard_error_dictionary(
    name: &'static str,
    method: &'static str,
    children: Vec<V>,
) -> V {
    if method == "eq" {
        return V::dict(vec![(
            "eq",
            V::fun(vec![], |_, left| {
                V::fun(vec![left], |c, right| {
                    V::Bool(native_standard_error_equal(&c[0], &right))
                })
            }),
        )]);
    }
    let mut captures = vec![V::text(name), V::Bool(method == "debug")];
    for child in children {
        captures.push(child.field(method));
        captures.push(native_display_grouping(&child));
    }
    // Opaque scalars can use Adt internally without displaying a constructor.
    let grouping = match name {
        "std/time::Instant" => V::fun(vec![], |_, v| V::Bool(native_time_instant(&v).negative)),
        "std/path::Path"
        | "std/time::Duration"
        | "std/time::UtcOffset"
        | "std/time::ZonedDateTime"
        | "std/http::Status"
        | "std/http::Headers" => V::Unit,
        _ => native_grouped_variant(),
    };
    V::dict(vec![
        (
            method,
            V::fun(captures, |c, value| {
                let render = || {
                    V::text(&native_standard_error_text(
                        native_text(&c[0]),
                        &value,
                        c[1].boolean(),
                        c.get(2).zip(c.get(3)),
                    ))
                };
                // BenchmarkFailure's TS Show builds an unbounded document.
                if native_text(&c[0]) == "std/benchmark::BenchmarkFailure" {
                    render()
                } else {
                    native_display(render)
                }
            }),
        ),
        ("grouped", grouping),
    ])
}

#[cfg(test)]
mod standard_error_tests {
    use super::*;

    #[test]
    fn host_error_records_match_ts_including_redaction_and_nested_file_failures() {
        clear_dictionaries();
        let record = |fields: Vec<(&'static str, V)>| {
            V::Record(Shared::new(
                fields
                    .into_iter()
                    .map(|(key, value)| (key.into(), value))
                    .collect(),
            ))
        };
        let actual = {
            let message = "雪🙂\n\t\"\\\0";
            let host = record(vec![("message", V::text(message))]);
            let js = record(vec![
                ("phase", V::text("call")),
                ("message", V::text(message)),
            ]);
            let file = record(vec![
                ("operation", V::adt("std/fs::ReadFile", V::Unit)),
                ("path", native_path("雪/\"source")),
                ("otherPath", native_maybe(Some(native_path("🙂/target")))),
                (
                    "kind",
                    V::adt("std/fs::OtherFileSystemError", V::text(message)),
                ),
            ]);
            let mut output = String::new();
            for (name, value, methods) in [
                (
                    "std/prelude::ConsoleError",
                    host.clone(),
                    &["show", "debug"][..],
                ),
                ("std/log::LogError", host, &["show", "debug"][..]),
                ("std/prelude::Js.Error", js, &["show"][..]),
                (
                    "std/fs::FileSystemError",
                    file.clone(),
                    &["show", "debug"][..],
                ),
                (
                    "std/fs::FileTextError",
                    V::adt("std/fs::FileAccessFailure", file),
                    &["show", "debug"][..],
                ),
            ] {
                for method in methods {
                    let text = native_standard_error_dictionary(name, method, vec![])
                        .field(method)
                        .apply(value.clone())
                        .render();
                    output.push_str(&native_json_string(&text));
                    output.push('\n');
                }
            }
            output
        };
        assert_eq!(LIVE.with(Cell::get), 0);
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(2)
            .unwrap();
        let script = format!(
            r#"
const display = await import({});
const paths = await import({});
const message = "雪🙂\n\t\"\\\0";
const host = {{ message }};
const file = {{ operation: {{ tag: "ReadFile" }}, path: paths.parse('雪/"source').value,
  otherPath: {{ tag: "Just", value: paths.parse("🙂/target").value }},
  kind: {{ tag: "OtherFileSystemError", value: message }} }};
for (const [name, value, methods] of [
  ["consoleError", host, ["show", "debug"]],
  ["logError", host, ["show", "debug"]],
  ["jsError", {{ phase: "call", message }}, ["show"]],
  ["fileSystemError", file, ["show", "debug"]],
  ["fileTextError", {{ tag: "FileAccessFailure", value: file }}, ["show", "debug"]],
]) {{
  for (const method of methods) {{
    const dictionary = display[name + (method === "show" ? "Show" : "Debug")];
    console.log(JSON.stringify(dictionary[method](value)));
  }}
}}
"#,
            native_json_string(&root.join("runtime/ts/src/show.ts").to_string_lossy()),
            native_json_string(&root.join("runtime/ts/src/path.ts").to_string_lossy()),
        );
        let ts = std::process::Command::new("bun")
            .args(["--eval", &script])
            .output()
            .unwrap();
        assert!(
            ts.status.success(),
            "{}",
            String::from_utf8_lossy(&ts.stderr)
        );
        assert!(ts.stderr.is_empty(), "{ts:?}");
        assert_eq!(actual.as_bytes(), ts.stdout);
    }

    #[test]
    fn benchmark_failure_preserves_message_equality_and_saved_dictionary_stages() {
        clear_dictionaries();
        {
            let show =
                native_standard_error_dictionary("std/benchmark::BenchmarkFailure", "show", vec![])
                    .field("show");
            let eq =
                native_standard_error_dictionary("std/benchmark::BenchmarkFailure", "eq", vec![])
                    .field("eq");
            for message in ["", "雪🙂\n\t\"\\\0", "ExplicitBenchmarkFailure"] {
                let value = V::adt("std/benchmark::ExplicitBenchmarkFailure", V::text(message));
                assert_eq!(
                    show.apply(value.clone()).render(),
                    format!("ExplicitBenchmarkFailure {message}")
                );
                let partial = eq.apply(value.clone());
                assert!(partial
                    .apply(V::adt(
                        "std/benchmark::ExplicitBenchmarkFailure",
                        V::text(message)
                    ))
                    .boolean());
                assert!(!partial
                    .apply(V::adt(
                        "std/benchmark::ExplicitBenchmarkFailure",
                        V::text(&format!("{message}x"))
                    ))
                    .boolean());
            }
        }
        assert_eq!(LIVE.with(Cell::get), 0);
    }

    #[test]
    fn benchmark_failure_keeps_ts_unbounded_display_at_the_standard_depth_limit() {
        clear_dictionaries();
        {
            struct Restore(usize);
            impl Drop for Restore {
                fn drop(&mut self) {
                    DISPLAY_DEPTH.with(|depth| depth.set(self.0));
                }
            }
            let _restore = Restore(DISPLAY_DEPTH.with(|depth| depth.replace(128)));
            let show =
                native_standard_error_dictionary("std/benchmark::BenchmarkFailure", "show", vec![]);
            assert_eq!(
                show.field("show")
                    .apply(V::adt(
                        "std/benchmark::ExplicitBenchmarkFailure",
                        V::text("雪🙂")
                    ))
                    .render(),
                "ExplicitBenchmarkFailure 雪🙂"
            );
        }
        assert_eq!(LIVE.with(Cell::get), 0);
    }
}
