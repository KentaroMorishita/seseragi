use super::*;

// The `std/http/server` functions. Each one maps to
// `native_http_server_operation` with its arguments in source order.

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
fn field(name: &str, optional: bool, type_ref: CoreType) -> seseragi_lowering::CoreRecordField {
    seseragi_lowering::CoreRecordField {
        name: name.into(),
        optional,
        type_ref,
    }
}
fn effect(environment: CoreType, failure: CoreType, success: CoreType) -> CoreType {
    applied("std/prelude::Effect", vec![environment, failure, success])
}
fn request() -> CoreType {
    ty("std/http/server::HttpServerRequest")
}
fn response() -> CoreType {
    ty("std/http/server::HttpServerResponse")
}
fn header() -> CoreType {
    CoreType::Record {
        closed: true,
        fields: vec![
            field("name", false, ty("std/prelude::String")),
            field("value", false, ty("std/prelude::String")),
        ],
    }
}
fn headers() -> CoreType {
    applied("std/prelude::Array", vec![header()])
}
fn handler(environment: CoreType, failure: CoreType) -> CoreType {
    CoreType::Function {
        parameter: Box::new(request()),
        result: Box::new(effect(environment, failure, response())),
    }
}
fn never() -> CoreType {
    ty("std/prelude::Never")
}
fn server_record() -> CoreType {
    CoreType::Record {
        closed: true,
        fields: vec![field(
            "httpServer",
            false,
            ty("std/http/server::HttpServer"),
        )],
    }
}

pub(super) fn signature(name: &str) -> Option<(Vec<CoreType>, CoreType)> {
    let string = || ty("std/prelude::String");
    let int = || ty("std/prelude::Int");
    Some(match name {
        "std/http/server::requestMethod"
        | "std/http/server::requestUrl"
        | "std/http/server::requestPath" => (vec![request()], string()),
        "std/http/server::requestQuery" => (
            vec![request()],
            applied("std/prelude::Maybe", vec![string()]),
        ),
        "std/http/server::requestHeaders" => (vec![request()], headers()),
        "std/http/server::requestHeaderValues" => (
            vec![string(), request()],
            applied("std/prelude::Array", vec![string()]),
        ),
        "std/http/server::requestBody" => (vec![request()], ty("std/bytes::Bytes")),
        "std/http/server::header" => (vec![string(), string()], header()),
        "std/http/server::emptyResponse" => (vec![int(), headers()], response()),
        "std/http/server::bytesResponse" => {
            (vec![int(), headers(), ty("std/bytes::Bytes")], response())
        }
        "std/http/server::textResponse" | "std/http/server::jsonResponse" => {
            (vec![int(), headers(), string()], response())
        }
        "std/http/server::pureHandler" => (
            vec![CoreType::Function {
                parameter: Box::new(request()),
                result: Box::new(response()),
            }],
            handler(
                CoreType::Record {
                    closed: true,
                    fields: vec![],
                },
                never(),
            ),
        ),
        "std/http/server::errorMessage" => (vec![ty("std/http/server::HttpServerError")], string()),
        "std/http/server::close" => (
            vec![ty("std/http/server::HttpServerHandle")],
            effect(server_record(), never(), ty("std/prelude::Unit")),
        ),
        _ => return None,
    })
}

// These take the environment, and the failure, of the handler or body Stream
// as type arguments, read from the canonical type in use.
pub(super) fn generic(name: &str) -> bool {
    matches!(
        name,
        "std/http/server::streamResponse"
            | "std/http/server::recoverHandler"
            | "std/http/server::listen"
            | "std/http/server::serveOnce"
    )
}

fn parameters(full: &CoreType, count: usize) -> Result<Vec<CoreType>> {
    let mut parameters = Vec::new();
    let mut rest = full;
    while parameters.len() < count {
        let CoreType::Function { parameter, result } = rest else {
            return Err("Rust backend: std/http/server functions need an applied type".into());
        };
        parameters.push((**parameter).clone());
        rest = result;
    }
    Ok(parameters)
}

// The environment and failure of a handler type.
fn handler_types(value: &CoreType) -> Result<(CoreType, CoreType)> {
    match value {
        CoreType::Function { result, .. } => match &**result {
            CoreType::Named { name, arguments }
                if name == "std/prelude::Effect" && arguments.len() == 3 =>
            {
                Ok((arguments[0].clone(), arguments[1].clone()))
            }
            _ => Err("Rust backend: expected a canonical std/http/server Handler".into()),
        },
        _ => Err("Rust backend: expected a canonical std/http/server Handler".into()),
    }
}

pub(super) fn generic_signature(name: &str, full: &CoreType) -> Result<(Vec<CoreType>, CoreType)> {
    let int = || ty("std/prelude::Int");
    Ok(match name {
        "std/http/server::streamResponse" => {
            let given = parameters(full, 3)?;
            let environment = match &given[2] {
                CoreType::Named { name, arguments }
                    if name == "std/stream::Stream" && arguments.len() == 3 =>
                {
                    arguments[0].clone()
                }
                _ => return Err("Rust backend: expected canonical std/stream::Stream".into()),
            };
            (
                vec![
                    int(),
                    headers(),
                    applied(
                        "std/stream::Stream",
                        vec![environment.clone(), never(), ty("std/bytes::Bytes")],
                    ),
                ],
                effect(environment, never(), response()),
            )
        }
        "std/http/server::recoverHandler" => {
            let given = parameters(full, 2)?;
            let failure = match &given[0] {
                CoreType::Function { parameter, .. } => (**parameter).clone(),
                _ => return Err("Rust backend: expected a std/http/server render function".into()),
            };
            let (environment, _) = handler_types(&given[1])?;
            (
                vec![
                    CoreType::Function {
                        parameter: Box::new(failure.clone()),
                        result: Box::new(response()),
                    },
                    handler(environment.clone(), failure),
                ],
                handler(environment, never()),
            )
        }
        _ => {
            let given = parameters(full, 1)?;
            let CoreType::Record {
                closed: true,
                fields,
            } = &given[0]
            else {
                return Err("Rust backend: expected std/http/server options".into());
            };
            let handler_field = fields
                .iter()
                .find(|field| field.name == "handler")
                .ok_or("Rust backend: std/http/server options need a handler")?;
            let (environment, _) = handler_types(&handler_field.type_ref)?;
            // A call passes its record literal, where `hostname` may be
            // given or left out.
            let valid = fields.iter().all(|field| match field.name.as_str() {
                "handler" => {
                    !field.optional && field.type_ref == handler(environment.clone(), never())
                }
                "port" => !field.optional && field.type_ref == int(),
                "hostname" => field.type_ref == ty("std/prelude::String"),
                _ => false,
            }) && ["handler", "port"]
                .iter()
                .all(|name| fields.iter().any(|field| field.name == *name));
            if !valid {
                return Err("Rust backend: unproven std/http/server options".into());
            }
            let success = if name == "std/http/server::listen" {
                ty("std/http/server::HttpServerHandle")
            } else {
                ty("std/prelude::Unit")
            };
            (
                vec![given[0].clone()],
                effect(
                    super::http::service_requirements(
                        environment,
                        "httpServer",
                        ty("std/http/server::HttpServer"),
                    )?,
                    ty("std/http/server::HttpServerError"),
                    success,
                ),
            )
        }
    })
}
