use super::*;

// The `std/websocket` functions. Each one maps to `native_websocket_operation`
// with its arguments in source order.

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
fn record(fields: Vec<(&str, CoreType)>) -> CoreType {
    CoreType::Record {
        closed: true,
        fields: fields
            .into_iter()
            .map(|(name, type_ref)| seseragi_lowering::CoreRecordField {
                name: name.into(),
                optional: false,
                type_ref,
            })
            .collect(),
    }
}
fn connection() -> CoreType {
    ty("std/websocket::WebSocketConnection")
}
fn event() -> CoreType {
    ty("std/websocket::WebSocketEvent")
}
fn close() -> CoreType {
    ty("std/websocket::WebSocketClose")
}
fn error() -> CoreType {
    ty("std/websocket::WebSocketError")
}
fn effect(environment: CoreType, success: CoreType) -> CoreType {
    applied("std/prelude::Effect", vec![environment, error(), success])
}

pub(super) fn signature(name: &str) -> Option<(Vec<CoreType>, CoreType)> {
    let string = || ty("std/prelude::String");
    let unit = || ty("std/prelude::Unit");
    let sent = || effect(record(vec![]), unit());
    Some(match name {
        "std/websocket::connect" => (
            vec![record(vec![
                ("protocols", applied("std/prelude::Array", vec![string()])),
                ("receiveBuffer", ty("std/stream::BufferCapacity")),
                ("url", string()),
            ])],
            effect(
                record(vec![(
                    "webSocketClient",
                    ty("std/websocket::WebSocketClient"),
                )]),
                connection(),
            ),
        ),
        "std/websocket::messages" => (
            vec![connection()],
            applied("std/stream::Stream", vec![record(vec![]), error(), event()]),
        ),
        "std/websocket::sendText" => (vec![string(), connection()], sent()),
        "std/websocket::sendBytes" => (vec![ty("std/bytes::Bytes"), connection()], sent()),
        "std/websocket::closeConnection" => {
            (vec![ty("std/prelude::Int"), string(), connection()], sent())
        }
        "std/websocket::selectedProtocol" => (vec![connection()], string()),
        "std/websocket::closeCode" => (vec![close()], ty("std/prelude::Int")),
        "std/websocket::closeReason" => (vec![close()], string()),
        "std/websocket::closeWasClean" => (vec![close()], ty("std/prelude::Bool")),
        "std/websocket::errorMessage" => (vec![error()], string()),
        "std/websocket/server::closeServer" => (
            vec![ty("std/websocket/server::WebSocketServerHandle")],
            applied(
                "std/prelude::Effect",
                vec![
                    record(vec![(
                        "webSocketServer",
                        ty("std/websocket/server::WebSocketServer"),
                    )]),
                    ty("std/prelude::Never"),
                    unit(),
                ],
            ),
        ),
        _ => return None,
    })
}

// `foldEvent` takes its result type as a type argument, and `listen` the
// environment of its handler, read from the canonical type in use.
pub(super) fn generic(name: &str) -> bool {
    matches!(
        name,
        "std/websocket::foldEvent" | "std/websocket/server::listen"
    )
}

pub(super) fn generic_signature(name: &str, full: &CoreType) -> Result<(Vec<CoreType>, CoreType)> {
    if name == "std/websocket/server::listen" {
        return listen_signature(full);
    }
    let mut rest = full;
    for _ in 0..4 {
        let CoreType::Function { result, .. } = rest else {
            return Err("Rust backend: std/websocket::foldEvent needs an applied type".into());
        };
        rest = result;
    }
    let value = rest.clone();
    let handler = |input: CoreType| CoreType::Function {
        parameter: Box::new(input),
        result: Box::new(value.clone()),
    };
    Ok((
        vec![
            handler(ty("std/prelude::String")),
            handler(ty("std/bytes::Bytes")),
            handler(close()),
            event(),
        ],
        value.clone(),
    ))
}

// listen: the options record of the call, whose handler gives the
// environment, and an Effect that also needs the WebSocketServer.
fn listen_signature(full: &CoreType) -> Result<(Vec<CoreType>, CoreType)> {
    let CoreType::Function { parameter, .. } = full else {
        return Err("Rust backend: std/websocket/server::listen needs an applied type".into());
    };
    let CoreType::Record {
        closed: true,
        fields,
    } = &**parameter
    else {
        return Err("Rust backend: expected std/websocket/server options".into());
    };
    let handler = fields
        .iter()
        .find(|field| field.name == "handler")
        .ok_or("Rust backend: std/websocket/server options need a handler")?;
    let CoreType::Function { result, .. } = &handler.type_ref else {
        return Err("Rust backend: expected a std/websocket/server Handler".into());
    };
    let environment = match &**result {
        CoreType::Named { name, arguments }
            if name == "std/prelude::Effect" && arguments.len() == 3 =>
        {
            arguments[0].clone()
        }
        _ => return Err("Rust backend: expected a std/websocket/server Handler".into()),
    };
    let expected_handler = CoreType::Function {
        parameter: Box::new(connection()),
        result: Box::new(applied(
            "std/prelude::Effect",
            vec![
                environment.clone(),
                ty("std/prelude::Never"),
                ty("std/prelude::Unit"),
            ],
        )),
    };
    // A call passes its record literal, where `hostname` may be given or
    // left out.
    let valid = fields.iter().all(|field| match field.name.as_str() {
        "hostname" => field.type_ref == ty("std/prelude::String"),
        "port" => !field.optional && field.type_ref == ty("std/prelude::Int"),
        "path" => !field.optional && field.type_ref == ty("std/prelude::String"),
        "protocols" => {
            !field.optional
                && field.type_ref == applied("std/prelude::Array", vec![ty("std/prelude::String")])
        }
        "receiveBuffer" => !field.optional && field.type_ref == ty("std/stream::BufferCapacity"),
        "handler" => !field.optional && field.type_ref == expected_handler,
        _ => false,
    }) && ["port", "path", "protocols", "receiveBuffer", "handler"]
        .iter()
        .all(|name| fields.iter().any(|field| field.name == *name));
    if !valid {
        return Err("Rust backend: unproven std/websocket/server options".into());
    }
    Ok((
        vec![(**parameter).clone()],
        applied(
            "std/prelude::Effect",
            vec![
                super::http::service_requirements(
                    environment,
                    "webSocketServer",
                    ty("std/websocket/server::WebSocketServer"),
                )?,
                error(),
                ty("std/websocket/server::WebSocketServerHandle"),
            ],
        ),
    ))
}
