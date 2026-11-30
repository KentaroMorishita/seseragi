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
        _ => return None,
    })
}

// `foldEvent` takes its result type as a type argument, read from the
// canonical type in use.
pub(super) fn generic(name: &str) -> bool {
    name == "std/websocket::foldEvent"
}

pub(super) fn generic_signature(full: &CoreType) -> Result<(Vec<CoreType>, CoreType)> {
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
