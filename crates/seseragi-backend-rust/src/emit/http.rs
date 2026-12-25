use super::*;

// The `std/http` values and functions that need no HttpClient. Each one maps
// to `native_http_operation` with its arguments in source order; the
// `std/http/multipart` functions map to `native_multipart_operation`.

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
fn arrow(parameters: &[CoreType], result: CoreType) -> CoreType {
    parameters
        .iter()
        .rev()
        .fold(result, |result, parameter| CoreType::Function {
            parameter: Box::new(parameter.clone()),
            result: Box::new(result),
        })
}

fn signature(name: &str) -> Option<(Vec<CoreType>, CoreType)> {
    if let Some(signature) = super::http_server::signature(name) {
        return Some(signature);
    }
    if let Some(signature) = super::sse::signature(name) {
        return Some(signature);
    }
    if let Some(signature) = super::websocket::signature(name) {
        return Some(signature);
    }
    let string = || ty("std/prelude::String");
    let int = || ty("std/prelude::Int");
    let bool = || ty("std/prelude::Bool");
    let method = || ty("std/http::Method");
    let status = || ty("std/http::Status");
    let headers = || ty("std/http::Headers");
    let url = || ty("std/http::HttpUrl");
    let request = || ty("std/http::Request");
    let response = || ty("std/http::Response");
    let limit = || ty("std/http::HttpBodyLimit");
    // An exchange needs the HttpClient service and fails with HttpError.
    let sent = || {
        applied(
            "std/prelude::Effect",
            vec![
                CoreType::Record {
                    closed: true,
                    fields: vec![seseragi_lowering::CoreRecordField {
                        name: "httpClient".into(),
                        optional: false,
                        type_ref: ty("std/http::HttpClient"),
                    }],
                },
                ty("std/http::HttpError"),
                response(),
            ],
        )
    };
    let built = |success: CoreType| {
        applied(
            "std/prelude::Either",
            vec![ty("std/http::HttpBuildError"), success],
        )
    };
    Some(match name {
        "std/http::get" | "std/http::head" | "std/http::post" | "std/http::put"
        | "std/http::patch" | "std/http::delete" | "std/http::options" | "std/http::connect"
        | "std/http::trace" => (vec![], method()),
        "std/http::HttpVersionUnknown"
        | "std/http::Http1_0"
        | "std/http::Http1_1"
        | "std/http::Http2"
        | "std/http::Http3" => (vec![], ty("std/http::HttpVersion")),
        "std/http::emptyHeaders" => (vec![], headers()),
        "std/http::customMethod" => (vec![string()], built(method())),
        "std/http::methodText" => (vec![method()], string()),
        "std/http::status" => (vec![int()], built(status())),
        "std/http::statusCode" => (vec![status()], int()),
        "std/http::isInformational"
        | "std/http::isSuccess"
        | "std/http::isRedirection"
        | "std/http::isClientError"
        | "std/http::isServerError" => (vec![status()], bool()),
        "std/http::parseUrl" => (vec![string()], built(url())),
        "std/http::renderUrl" => (vec![url()], string()),
        "std/http::appendHeader" | "std/http::setHeader" => {
            (vec![string(), string(), headers()], built(headers()))
        }
        "std/http::removeHeader" => (vec![string(), headers()], headers()),
        "std/http::headerValues" => (
            vec![string(), headers()],
            applied("std/prelude::Array", vec![string()]),
        ),
        "std/http::headerEntries" => (
            vec![headers()],
            applied(
                "std/prelude::Array",
                vec![CoreType::Tuple {
                    elements: vec![string(), string()],
                }],
            ),
        ),
        "std/http::request" => (vec![method(), url()], request()),
        "std/http::withRequestHeader" => (vec![string(), string(), request()], built(request())),
        "std/http::withoutRequestHeader" => (vec![string(), request()], request()),
        "std/http::bodyLimit" => (vec![int()], built(limit())),
        "std/http::defaultBodyLimit" => (vec![ty("std/prelude::Unit")], limit()),
        "std/http::responseStatus" => (vec![response()], status()),
        "std/http::responseHeaders" => (vec![response()], headers()),
        "std/http::responseBody" => (vec![response()], ty("std/bytes::Bytes")),
        "std/http::errorMessage" => (vec![ty("std/http::HttpError")], string()),
        "std/http::sendBytes" => (vec![limit(), ty("std/bytes::Bytes"), request()], sent()),
        "std/http::sendEmpty" => (vec![limit(), request()], sent()),
        _ => return None,
    })
}

// The Body and exchange functions take the environment and failure of the
// request body Stream as type arguments, read from the canonical type in use.
fn generic(name: &str) -> bool {
    super::http_server::generic(name)
        || super::sse::generic(name)
        || super::websocket::generic(name)
        || matches!(
            name,
            "std/http::emptyBody"
                | "std/http::bytesBody"
                | "std/http::streamBody"
                | "std/http::exchange"
        )
        || multipart(name)
}

fn multipart(name: &str) -> bool {
    matches!(
        name,
        "std/http/multipart::empty"
            | "std/http/multipart::appendText"
            | "std/http/multipart::appendBytes"
            | "std/http/multipart::appendBody"
            | "std/http/multipart::contentType"
            | "std/http/multipart::body"
    )
}

// The parameters of a curried function type, up to `count` of them, and what
// remains.
fn uncurried(full: &CoreType, count: usize) -> Option<(Vec<CoreType>, CoreType)> {
    let mut parameters = Vec::new();
    let mut rest = full;
    while parameters.len() < count {
        let CoreType::Function { parameter, result } = rest else {
            return None;
        };
        parameters.push((**parameter).clone());
        rest = result;
    }
    Some((parameters, rest.clone()))
}

// Every multipart function is generic over the environment and failure of
// the Bodies it holds, read from the Multipart in its canonical type.
fn multipart_signature(name: &str, full: &CoreType) -> Result<(Vec<CoreType>, CoreType)> {
    let (count, position) = match name {
        "std/http/multipart::empty" => (1, None),
        "std/http/multipart::appendText" => (3, Some(2)),
        "std/http/multipart::appendBytes" | "std/http/multipart::appendBody" => (5, Some(4)),
        _ => (1, Some(0)),
    };
    let (parameters, result) = uncurried(full, count)
        .ok_or("Rust backend: std/http/multipart functions need an applied type")?;
    let value = position.map_or(&result, |index| &parameters[index]);
    let CoreType::Named {
        name: owner,
        arguments,
    } = value
    else {
        return Err("Rust backend: expected canonical std/http/multipart::Multipart".into());
    };
    if owner != "std/http/multipart::Multipart" || arguments.len() != 2 {
        return Err("Rust backend: expected canonical std/http/multipart::Multipart".into());
    }
    let multipart = || applied("std/http/multipart::Multipart", arguments.clone());
    let string = || ty("std/prelude::String");
    let maybe = || applied("std/prelude::Maybe", vec![string()]);
    let built = || {
        applied(
            "std/prelude::Either",
            vec![ty("std/http/multipart::MultipartBuildError"), multipart()],
        )
    };
    Ok(match name {
        "std/http/multipart::empty" => (vec![ty("std/prelude::Unit")], multipart()),
        "std/http/multipart::appendText" => (vec![string(), string(), multipart()], built()),
        "std/http/multipart::appendBytes" => (
            vec![
                string(),
                maybe(),
                maybe(),
                ty("std/bytes::Bytes"),
                multipart(),
            ],
            built(),
        ),
        "std/http/multipart::appendBody" => (
            vec![
                string(),
                maybe(),
                maybe(),
                applied("std/http::Body", arguments.clone()),
                multipart(),
            ],
            built(),
        ),
        "std/http/multipart::contentType" => (vec![multipart()], string()),
        _ => (
            vec![multipart()],
            applied("std/http::Body", arguments.clone()),
        ),
    })
}

// R & { httpClient: HttpClient }, with closed records merged as the checker does.
fn http_requirements(environment: CoreType) -> Result<CoreType> {
    service_requirements(environment, "httpClient", ty("std/http::HttpClient"))
}

// R & { field: service }, with closed records merged as the checker does.
pub(super) fn service_requirements(
    environment: CoreType,
    field: &str,
    service: CoreType,
) -> Result<CoreType> {
    let mut operands = match environment {
        CoreType::RequirementMerge { operands } => operands,
        environment => vec![environment],
    };
    operands.push(CoreType::Record {
        closed: true,
        fields: vec![seseragi_lowering::CoreRecordField {
            name: field.into(),
            optional: false,
            type_ref: service,
        }],
    });
    let mut fields = BTreeMap::new();
    let mut other = Vec::new();
    for operand in operands {
        match operand {
            CoreType::Record {
                closed: true,
                fields: row,
            } => {
                for field in row {
                    if let Some(previous) = fields.insert(field.name.clone(), field.clone()) {
                        if previous != field {
                            return Err("Rust backend: conflicting HTTP service requirement".into());
                        }
                    }
                }
            }
            operand => other.push(operand),
        }
    }
    let row = CoreType::Record {
        closed: true,
        fields: fields.into_values().collect(),
    };
    if other.is_empty() {
        Ok(row)
    } else {
        other.push(row);
        Ok(CoreType::RequirementMerge { operands: other })
    }
}

fn generic_signature(name: &str, full: &CoreType) -> Result<(Vec<CoreType>, CoreType)> {
    if super::http_server::generic(name) {
        return super::http_server::generic_signature(name, full);
    }
    if super::sse::generic(name) {
        return super::sse::generic_signature(name, full);
    }
    if super::websocket::generic(name) {
        return super::websocket::generic_signature(name, full);
    }
    if multipart(name) {
        return multipart_signature(name, full);
    }
    let body = |environment: CoreType, failure: CoreType| {
        applied("std/http::Body", vec![environment, failure])
    };
    let CoreType::Function { parameter, result } = full else {
        return Err("Rust backend: std/http body functions need an applied type".into());
    };
    let arguments = |value: &CoreType, owner: &str, count: usize| match value {
        CoreType::Named { name, arguments } if name == owner && arguments.len() == count => {
            Ok(arguments.clone())
        }
        _ => Err(format!("Rust backend: expected canonical {owner}")),
    };
    Ok(match name {
        "std/http::emptyBody" => {
            let types = arguments(result, "std/http::Body", 2)?;
            (
                vec![ty("std/prelude::Unit")],
                body(types[0].clone(), types[1].clone()),
            )
        }
        "std/http::bytesBody" => {
            let types = arguments(result, "std/http::Body", 2)?;
            (
                vec![ty("std/bytes::Bytes")],
                body(types[0].clone(), types[1].clone()),
            )
        }
        "std/http::streamBody" => {
            let types = arguments(parameter, "std/stream::Stream", 3)?;
            (
                vec![applied(
                    "std/stream::Stream",
                    vec![types[0].clone(), types[1].clone(), ty("std/bytes::Bytes")],
                )],
                body(types[0].clone(), types[1].clone()),
            )
        }
        "std/http::exchange" => {
            let types = arguments(parameter, "std/http::Body", 2)?;
            (
                vec![
                    body(types[0].clone(), types[1].clone()),
                    ty("std/http::Request"),
                ],
                applied(
                    "std/stream::Stream",
                    vec![
                        http_requirements(types[0].clone())?,
                        applied(
                            "std/prelude::Either",
                            vec![types[1].clone(), ty("std/http::HttpError")],
                        ),
                        ty("std/http::HttpEvent"),
                    ],
                ),
            )
        }
        _ => unreachable!(),
    })
}

impl Backend<'_> {
    fn http_signature(
        &self,
        name: &str,
        full: &CoreType,
        scope: &Scope,
    ) -> Result<Option<(Vec<CoreType>, CoreType)>> {
        if !generic(name) {
            return Ok(signature(name));
        }
        if scope.has_unproven_type_scope() {
            return Err("Rust backend: unproven std/http body type scope".into());
        }
        Ok(Some(generic_signature(
            name,
            &self.local_canonical_type(full, scope)?,
        )?))
    }

    pub(super) fn http_reference(
        &mut self,
        name: &str,
        evidence: &[CoreCallEvidence],
        type_ref: &CoreType,
        scope: &Scope,
    ) -> Result<Option<String>> {
        if scope.contains(name) || (signature(name).is_none() && !generic(name)) {
            return Ok(None);
        }
        let Some((parameters, result)) = self.http_signature(name, type_ref, scope)? else {
            return Ok(None);
        };
        if self.program_wasm_library {
            return Err("Rust backend: std/http is not admitted in program WASM".into());
        }
        if !evidence.is_empty()
            // A reference keeps the declaration's record field order; a
            // record type is the same whatever order its fields are written in.
            || effect_control::records_in_name_order(&self.local_canonical_type(type_ref, scope)?)
                != effect_control::records_in_name_order(&arrow(&parameters, result))
        {
            return Err("Rust backend: unproven native std/http reference contract".into());
        }
        self.capabilities.insert("http".into());
        if generic(name) {
            self.capabilities.insert("stream".into());
        }
        if name.starts_with("std/http/server::") {
            self.capabilities.extend([
                "http-server".into(),
                "effect-sync".into(),
                "fiber".into(),
                "stream".into(),
            ]);
            // The Contract operations an external provider runs for it.
            if matches!(
                name,
                "std/http/server::listen" | "std/http/server::serveOnce" | "std/http/server::close"
            ) {
                self.provider_operations
                    .entry(crate::HTTP_SERVER_SERVICE)
                    .or_default()
                    .extend(["listen", "close"]);
            }
        }
        if matches!(name, "std/sse::events" | "std/sse::response") {
            self.capabilities.insert("effect-sync".into());
        }
        if matches!(
            name,
            "std/websocket::connect"
                | "std/websocket::messages"
                | "std/websocket::sendText"
                | "std/websocket::sendBytes"
                | "std/websocket::closeConnection"
        ) {
            self.capabilities
                .extend(["effect-sync".into(), "stream".into()]);
            // A server's connections take the other functions too, and a
            // program that only serves links no client.
            if name == "std/websocket::connect" {
                self.capabilities.insert("websocket-client".into());
            }
            // The Contract operations an external provider runs for it.
            let operations: &[&'static str] = match name {
                "std/websocket::connect" => &["connect", "protocol", "closeConnection"],
                "std/websocket::messages" => &["receive"],
                "std/websocket::closeConnection" => &["closeConnection"],
                _ => &["send"],
            };
            self.provider_operations
                .entry(crate::WEBSOCKET_CLIENT_SERVICE)
                .or_default()
                .extend(operations.iter().copied());
            // A server's connections take the same functions; an
            // overflowed `messages` Stream closes its connection.
            let operations: &[&'static str] = match name {
                "std/websocket::connect" => &[],
                "std/websocket::messages" => &["receive", "closeConnection"],
                "std/websocket::closeConnection" => &["closeConnection"],
                _ => &["send"],
            };
            self.provider_operations
                .entry(crate::WEBSOCKET_SERVER_SERVICE)
                .or_default()
                .extend(operations.iter().copied());
        }
        if name.starts_with("std/websocket/server::") {
            self.capabilities.extend([
                "effect-sync".into(),
                "fiber".into(),
                "stream".into(),
                "websocket-server".into(),
            ]);
            self.provider_operations
                .entry(crate::WEBSOCKET_SERVER_SERVICE)
                .or_default()
                .extend(["listen", "closeServer"]);
        }
        if matches!(
            name,
            "std/http::sendBytes" | "std/http::sendEmpty" | "std/http::exchange"
        ) {
            self.capabilities.insert("effect-sync".into());
            self.capabilities.insert("http-client".into());
            // All three collect or expose the events of `exchange`.
            self.provider_operations
                .entry(crate::HTTP_CLIENT_SERVICE)
                .or_default()
                .extend(["exchange"]);
        }
        let names: Vec<_> = (0..parameters.len())
            .map(|i| format!("\0http_argument_{i}"))
            .collect();
        let arguments = names
            .iter()
            .map(|name| format!("{}.clone()", id(name)))
            .collect::<Vec<_>>()
            .join(",");
        let operation = if name.starts_with("std/http/server::") {
            "native_http_server_operation"
        } else if name.starts_with("std/sse::") {
            "native_sse_operation"
        } else if name.starts_with("std/websocket::") {
            "native_websocket_operation"
        } else if name.starts_with("std/websocket/server::") {
            "native_websocket_server_operation"
        } else if multipart(name) {
            "native_multipart_operation"
        } else {
            "native_http_operation"
        };
        let mut body = format!("{operation}({}, vec![{arguments}])", quoted(name));
        for i in (0..names.len()).rev() {
            body = Self::closure(&names[i], &body, &names[..i].iter().cloned().collect());
        }
        Ok(Some(body))
    }

    pub(super) fn http_call(&mut self, expr: &CoreExpr, scope: &Scope) -> Result<Option<String>> {
        let (callee, arguments, type_ref, valid) = match expr {
            CoreExpr::Call {
                callee,
                arguments,
                type_ref,
                evidence,
                trait_dispatch,
                deferred_evidence_parameters,
                deferred_evidence_type_constructor_parameters,
                evidence_argument_index,
                ..
            } => (
                callee,
                arguments,
                type_ref.clone(),
                evidence.is_empty()
                    && trait_dispatch.is_none()
                    && deferred_evidence_parameters.is_empty()
                    && deferred_evidence_type_constructor_parameters.is_empty()
                    && evidence_argument_index.is_none(),
            ),
            CoreExpr::EffectInvoke {
                callee,
                arguments,
                requirements,
                failure,
                success,
                evidence,
                ..
            } => (
                callee,
                arguments,
                applied(
                    "std/prelude::Effect",
                    vec![requirements.clone(), failure.clone(), success.clone()],
                ),
                evidence.is_empty(),
            ),
            _ => return Ok(None),
        };
        if scope.contains(callee) || (signature(callee).is_none() && !generic(callee)) {
            return Ok(None);
        }
        let supplied = arguments
            .iter()
            .map(|argument| {
                local::method_argument_type(argument)
                    .ok_or_else(|| "Rust backend: missing std/http argument type".into())
            })
            .collect::<Result<Vec<_>>>()?;
        let Some((parameters, expected)) =
            self.http_signature(callee, &arrow(&supplied, type_ref.clone()), scope)?
        else {
            return Ok(None);
        };
        if !valid || arguments.len() > parameters.len() {
            return Err("Rust backend: unproven native std/http call".into());
        }
        for (argument, parameter) in arguments.iter().zip(&parameters) {
            let actual = local::method_argument_type(argument)
                .ok_or("Rust backend: missing std/http argument type")?;
            if self.local_canonical_type(&actual, scope)? != *parameter {
                return Err("Rust backend: native std/http canonical argument mismatch".into());
            }
        }
        if self.local_canonical_type(&type_ref, scope)?
            != arrow(&parameters[arguments.len()..], expected.clone())
        {
            return Err("Rust backend: native std/http canonical result mismatch".into());
        }
        let function = self
            .http_reference(callee, &[], &arrow(&parameters, expected), scope)?
            .unwrap();
        let temporary = self.fresh();
        let mut value = format!("{{ let mut {temporary} = {function};");
        for argument in arguments {
            value.push_str(&format!(
                "{temporary} = {temporary}.apply({});",
                self.expr(argument, scope)?
            ));
        }
        value.push_str(&format!("{temporary} }}"));
        Ok(Some(value))
    }
}
