use super::*;

// The `std/sse` functions. Each one maps to `native_sse_operation` with its
// arguments in source order.

fn ty(name: &str) -> CoreType {
    CoreType::Named {
        name: name.into(),
        arguments: vec![],
    }
}
fn applied(name: &str, arguments: Vec<CoreType>) -> CoreType {
    CoreType::Named {
        name: name.into(),
        arguments,
    }
}
fn event() -> CoreType {
    ty("std/sse::Event")
}
fn built(success: CoreType) -> CoreType {
    applied(
        "std/prelude::Either",
        vec![ty("std/sse::SseBuildError"), success],
    )
}
fn stream(environment: CoreType, failure: CoreType, value: CoreType) -> CoreType {
    applied("std/stream::Stream", vec![environment, failure, value])
}

pub(super) fn signature(name: &str) -> Option<(Vec<CoreType>, CoreType)> {
    let string = || ty("std/prelude::String");
    let int = || ty("std/prelude::Int");
    let maybe = |value| applied("std/prelude::Maybe", vec![value]);
    Some(match name {
        "std/sse::event" => (vec![string()], event()),
        "std/sse::withEventName" | "std/sse::withId" => (vec![string(), event()], built(event())),
        "std/sse::withRetryMillis" => (vec![int(), event()], built(event())),
        "std/sse::eventData" => (vec![event()], string()),
        "std/sse::eventName" | "std/sse::eventId" => (vec![event()], maybe(string())),
        "std/sse::eventRetryMillis" => (vec![event()], maybe(int())),
        "std/sse::encode" => (vec![event()], ty("std/bytes::Bytes")),
        "std/sse::keepAlive" => (vec![string()], built(ty("std/bytes::Bytes"))),
        "std/sse::decodeLimit" => (vec![int()], built(ty("std/sse::DecodeLimit"))),
        "std/sse::defaultDecodeLimit" => {
            (vec![ty("std/prelude::Unit")], ty("std/sse::DecodeLimit"))
        }
        "std/sse::withLastEventId" => (
            vec![string(), ty("std/http::Request")],
            built(ty("std/http::Request")),
        ),
        _ => return None,
    })
}

// These take the environment, and the failure, of their Stream as type
// arguments, read from the canonical type in use.
pub(super) fn generic(name: &str) -> bool {
    matches!(name, "std/sse::events" | "std/sse::response")
}

fn stream_types(value: &CoreType) -> Result<(CoreType, CoreType)> {
    match value {
        CoreType::Named { name, arguments }
            if name == "std/stream::Stream" && arguments.len() == 3 =>
        {
            Ok((arguments[0].clone(), arguments[1].clone()))
        }
        _ => Err("Rust backend: expected canonical std/stream::Stream".into()),
    }
}

pub(super) fn generic_signature(name: &str, full: &CoreType) -> Result<(Vec<CoreType>, CoreType)> {
    let CoreType::Function { result, .. } = full else {
        return Err("Rust backend: std/sse functions need an applied type".into());
    };
    let CoreType::Function {
        parameter: source, ..
    } = &**result
    else {
        return Err("Rust backend: std/sse functions need an applied type".into());
    };
    let (environment, failure) = stream_types(source)?;
    Ok(match name {
        "std/sse::events" => (
            vec![
                ty("std/sse::DecodeLimit"),
                stream(
                    environment.clone(),
                    failure.clone(),
                    ty("std/http::HttpEvent"),
                ),
            ],
            stream(
                environment,
                applied(
                    "std/prelude::Either",
                    vec![failure, ty("std/sse::SseParseError")],
                ),
                event(),
            ),
        ),
        "std/sse::response" => {
            let header = CoreType::Record {
                closed: true,
                fields: ["name", "value"]
                    .into_iter()
                    .map(|name| seseragi_lowering::CoreRecordField {
                        name: name.into(),
                        optional: false,
                        type_ref: ty("std/prelude::String"),
                    })
                    .collect(),
            };
            (
                vec![
                    applied("std/prelude::Array", vec![header]),
                    stream(environment.clone(), ty("std/prelude::Never"), event()),
                ],
                applied(
                    "std/prelude::Effect",
                    vec![
                        environment,
                        ty("std/prelude::Never"),
                        ty("std/http/server::HttpServerResponse"),
                    ],
                ),
            )
        }
        _ => unreachable!(),
    })
}
