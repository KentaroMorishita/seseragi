// `std/http.exchange`, `sendBytes` and `sendEmpty` through an external
// provider (spec 15.58). All three open the subscription `exchange`, whose
// attachment is the request body; the two sends collect its events.

thread_local! {
    static NATIVE_EXTERNAL_HTTP_CLIENT: std::cell::Cell<Option<NativeExternalStart>> = const { std::cell::Cell::new(None) };
}

/// Routes the HTTP client to an external provider. A program calls it once,
/// before `main` runs. The task receives the calls `native_attached_stream`
/// describes.
pub fn native_use_external_http_client(start: NativeExternalStart) {
    NATIVE_EXTERNAL_HTTP_CLIENT.set(Some(start));
}

fn native_http_body(stream: V, length: i64) -> V {
    native_http_value(
        "std/http::Body",
        native_http_record(vec![("stream", stream), ("length", V::Int(length))]),
    )
}

fn native_http_fail(error: V) -> V {
    V::leaf(vec![error], |captures, _| {
        Err(NativeExit::failure(captures[0].clone()))
    })
}

/// A request as an external provider receives it (spec 15.57).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeProviderHttpRequest {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    /// The length of the body when it is known before the body is read.
    pub known_length: Option<i64>,
}

/// Reads the request an `openSession` call carries.
pub fn native_http_request_for_provider(opening: &V) -> NativeProviderHttpRequest {
    let request = opening.field("request");
    let request = native_http_inner(&request, "std/http::Request");
    let length = native_http_int(&opening.field("length"));
    NativeProviderHttpRequest {
        method: native_text(native_http_inner(
            &request.field("method"),
            "std/http::Method",
        ))
        .to_owned(),
        url: native_text(native_http_inner(
            &request.field("url"),
            "std/http::HttpUrl",
        ))
        .to_owned(),
        headers: native_http_headers(&request.field("headers")),
        known_length: (length >= 0).then_some(length),
    }
}

/// The `Headers` a provider returned, with lowercase names; a name or value
/// HTTP does not allow is refused, as on TS.
pub fn native_http_headers_from_provider(entries: Vec<(String, String)>) -> Result<V, String> {
    let entries = entries
        .into_iter()
        .map(|(name, value)| {
            let valid = value.chars().all(|character| {
                character == '\t'
                    || (' '..='~').contains(&character)
                    || ('\u{80}'..='\u{ff}').contains(&character)
            });
            if native_http_token(&name) && valid {
                Ok((name.to_ascii_lowercase(), value))
            } else {
                Err("expected a valid HTTP header".to_owned())
            }
        })
        .collect::<Result<_, _>>()?;
    Ok(native_http_headers_value(entries))
}

/// The `ResponseHead` a provider returned.
pub fn native_http_head_from_provider(
    version: &str,
    status: i64,
    headers: Vec<(String, String)>,
) -> Result<V, String> {
    let version = match version {
        "HttpVersionUnknown" => "std/http::HttpVersionUnknown",
        "Http1_0" => "std/http::Http1_0",
        "Http1_1" => "std/http::Http1_1",
        "Http2" => "std/http::Http2",
        "Http3" => "std/http::Http3",
        other => return Err(format!("unknown HttpVersion {other}")),
    };
    if !(100..=999).contains(&status) {
        return Err("expected an HTTP status from 100 to 999".into());
    }
    Ok(native_http_record(vec![
        ("version", V::adt(version, V::Unit)),
        (
            "status",
            native_http_value("std/http::Status", V::Int(status)),
        ),
        ("headers", native_http_headers_from_provider(headers)?),
    ]))
}

// The next chunk of the request body: at most 64 KiB and never empty, as the
// TS client hands a body to its provider. The end of a body shorter or longer
// than its declared length is a failure. Captures: the body cursor, the chunk
// being split, the bytes taken from it, the bytes handed over, and the
// declared length or Unit.
fn native_http_external_chunk(captures: Vec<V>) -> V {
    native_stream_defer(captures, |c, _| {
        let taken = native_http_int(&c[2].read_reference()) as usize;
        if let V::Bytes(pending) = c[1].read_reference() {
            let bytes = pending.get();
            let end = bytes.len().min(taken + NATIVE_HTTP_CHUNK_BYTES);
            let chunk = bytes[taken..end].to_vec();
            if end == bytes.len() {
                c[1].write_reference(V::Unit);
            }
            c[2].write_reference(V::Int(end as i64));
            let sent = native_http_int(&c[3].read_reference());
            c[3].write_reference(V::Int(sent + chunk.len() as i64));
            return stream_pure(stream_item(V::Bytes(Shared::new(chunk))));
        }
        V::bind(
            stream_pull(&c[0]),
            V::fun(c.to_vec(), |c, next| {
                if next.tagged("std/prelude::Nothing") {
                    let sent = native_http_int(&c[3].read_reference());
                    if let V::Int(declared) = c[4] {
                        if declared != sent {
                            return native_http_fail(native_right(native_http_length_mismatch(
                                declared, sent,
                            )));
                        }
                    }
                    return stream_pure(next);
                }
                let bytes = next.payload();
                if !native_bytes(&bytes).is_empty() {
                    c[1].write_reference(bytes);
                    c[2].write_reference(V::Int(0));
                }
                native_http_external_chunk(c.to_vec())
            }),
        )
    })
}

// `std/http.exchange` through the provider. The body opens before the
// declared length is checked, as on TS.
fn native_http_external_exchange(body: V, request: V) -> V {
    let body = native_http_inner(&body, "std/http::Body");
    let content = native_stream_operation(
        "std/stream::mapError",
        vec![
            V::fun(vec![], |_, error| native_left(error)),
            body.field("stream"),
        ],
    );
    let input = V::fun(vec![content, request.clone()], |c, _| {
        V::bind(
            stream_open(&c[0]),
            V::fun(vec![c[1].clone()], |c, cursor| {
                let request = native_http_inner(&c[0], "std/http::Request");
                let declared =
                    match native_http_declared(&native_http_headers(&request.field("headers"))) {
                        Ok(declared) => declared.map_or(V::Unit, V::Int),
                        Err(NativeExit::Failure(error)) => {
                            return native_effect_then(
                                stream_close(&cursor),
                                native_http_fail(native_right(error.value)),
                            )
                        }
                        Err(_) => panic!("Rust ABI: a declared length only fails"),
                    };
                let captures = vec![
                    cursor.clone(),
                    stream_cell(V::Unit),
                    stream_cell(V::Int(0)),
                    stream_cell(V::Int(0)),
                    declared,
                ];
                stream_pure(stream_forward_close(
                    V::fun(captures, |c, _| native_http_external_chunk(c.to_vec())),
                    cursor,
                ))
            }),
        )
    });
    native_attached_stream(
        "std/http::HttpClient",
        input,
        native_http_record(vec![("request", request), ("length", body.field("length"))]),
        native_right(V::adt(
            "std/http::HttpRequestBodyFailure",
            V::text("request body was cancelled"),
        )),
    )
}

// `sendBytes` and `sendEmpty` through the provider: the events of one
// exchange collected into a response, with the body limit checked before each
// chunk is kept.
fn native_http_external_send(limit: V, body: V, request: V) -> V {
    let run = native_stream_defer(vec![limit, body, request], |c, _| {
        let headers =
            native_http_headers(&native_http_inner(&c[2], "std/http::Request").field("headers"));
        let length = native_bytes(&c[1]).len();
        if let Err(NativeExit::Failure(error)) = native_http_declared_length(&headers, length) {
            return native_http_fail(error.value);
        }
        let events = native_stream_operation(
            "std/stream::mapError",
            vec![
                V::fun(vec![], |_, error| error.payload()),
                native_http_external_exchange(
                    native_http_operation("std/http::bytesBody", vec![c[1].clone()]),
                    c[2].clone(),
                ),
            ],
        );
        // The head, the chunks as a list with the last one first, their
        // length, and the trailers.
        let kept = vec![
            c[0].clone(),
            stream_cell(V::Unit),
            stream_cell(V::Unit),
            stream_cell(V::Int(0)),
            stream_cell(native_http_headers_value(vec![])),
        ];
        let keep = V::fun(kept.clone(), |c, event| native_http_external_keep(c, event));
        native_effect_then(
            native_stream_operation("std/stream::runForEach", vec![keep, events]),
            native_stream_defer(kept, |c, _| native_http_external_response(c)),
        )
    });
    V::effect(Instruction::Scoped, vec![run])
}

fn native_http_external_keep(c: &[V], event: V) -> V {
    if event.tagged("std/http::ResponseStarted") {
        c[1].write_reference(event.payload());
    } else if event.tagged("std/http::ResponseTrailers") {
        c[4].write_reference(event.payload());
    } else if event.tagged("std/http::ResponseBodyChunk") {
        let limit = native_http_int(native_http_inner(&c[0], "std/http::HttpBodyLimit"));
        let length = native_http_int(&c[3].read_reference());
        let chunk = event.payload();
        let size = native_bytes(&chunk).len() as i64;
        if size > limit - length {
            return native_http_fail(V::adt(
                "std/http::HttpResponseBodyLimitExceeded",
                native_http_record(vec![("limitBytes", V::Int(limit))]),
            ));
        }
        let previous = c[2].read_reference();
        c[2].write_reference(V::Tuple(Shared::new(vec![chunk, previous])));
        c[3].write_reference(V::Int(length + size));
    }
    stream_pure(V::Unit)
}

fn native_http_external_response(c: &[V]) -> V {
    let protocol =
        |message| native_http_fail(V::adt("std/http::HttpProtocolFailure", V::text(message)));
    let head = c[1].read_reference();
    if matches!(head, V::Unit) {
        return protocol("HTTP response has no final head");
    }
    let mut chunks = Vec::new();
    let mut rest = c[2].read_reference();
    while let V::Tuple(link) = &rest {
        chunks.push(link.get()[0].clone());
        let next = link.get()[1].clone();
        rest = next;
    }
    let mut body = Vec::with_capacity(native_http_int(&c[3].read_reference()) as usize);
    for chunk in chunks.iter().rev() {
        body.extend_from_slice(native_bytes(chunk));
    }
    if native_http_encoded(&native_http_headers(&head.field("headers")), &body) {
        return protocol(NATIVE_HTTP_ENCODED);
    }
    stream_pure(native_http_record(vec![
        ("head", head),
        ("body", V::Bytes(Shared::new(body))),
        ("trailers", c[4].read_reference()),
    ]))
}

#[cfg(test)]
mod http_external_tests {
    use super::*;

    fn chunks(source: Vec<Vec<u8>>, declared: Option<i64>) -> Result<Vec<usize>, String> {
        let source = source
            .into_iter()
            .map(|chunk| V::Bytes(Shared::new(chunk)))
            .collect();
        let source =
            native_stream_operation("std/stream::fromArray", vec![V::Array(Shared::new(source))]);
        let input = V::fun(vec![source, declared.map_or(V::Unit, V::Int)], |c, _| {
            V::bind(
                stream_open(&c[0]),
                V::fun(vec![c[1].clone()], |c, cursor| {
                    let captures = vec![
                        cursor.clone(),
                        stream_cell(V::Unit),
                        stream_cell(V::Int(0)),
                        stream_cell(V::Int(0)),
                        c[0].clone(),
                    ];
                    stream_pure(stream_forward_close(
                        V::fun(captures, |c, _| native_http_external_chunk(c.to_vec())),
                        cursor,
                    ))
                }),
            )
        });
        match NativeContext::default().root(native_stream_operation(
            "std/stream::runCollect",
            vec![input],
        )) {
            Ok(V::Array(chunks)) => Ok(chunks
                .get()
                .iter()
                .map(|chunk| native_bytes(chunk).len())
                .collect()),
            Err(NativeExit::Failure(error)) => Err(error.value.render()),
            _ => panic!("the body ended without a result"),
        }
    }

    #[test]
    fn a_body_reaches_the_provider_in_bounded_chunks_and_keeps_its_length() {
        let large = NATIVE_HTTP_CHUNK_BYTES * 2 + 3;
        assert_eq!(
            chunks(vec![vec![], vec![0; large], vec![], vec![1]], None).unwrap(),
            [NATIVE_HTTP_CHUNK_BYTES, NATIVE_HTTP_CHUNK_BYTES, 3, 1]
        );
        assert_eq!(chunks(vec![vec![0; 4]], Some(4)).unwrap(), [4]);
        let mismatch = chunks(vec![vec![0; 4]], Some(5)).unwrap_err();
        assert!(mismatch.contains("HttpRequestLengthMismatch"), "{mismatch}");
    }

    #[test]
    fn heads_and_headers_from_a_provider_are_checked() {
        let headers = |name: &str, value: &str| vec![(name.to_owned(), value.to_owned())];
        let head = native_http_head_from_provider("Http2", 200, headers("X-A", "é")).unwrap();
        assert_eq!(
            native_http_headers(&head.field("headers")),
            headers("x-a", "é")
        );
        for refused in [
            native_http_head_from_provider("Http4", 200, vec![]),
            native_http_head_from_provider("Http1_1", 99, vec![]),
            native_http_head_from_provider("Http1_1", 200, headers("a b", "x")),
            native_http_head_from_provider("Http1_1", 200, headers("a", "x\r\ny")),
            native_http_head_from_provider("Http1_1", 200, headers("a", "雪")),
        ] {
            assert!(refused.is_err());
        }
    }

    // A defect lets the program close its scopes; a panic would not.
    #[test]
    fn a_call_without_a_provider_is_a_defect() {
        let call = native_attached_call(
            &V::text("std/http::HttpClient"),
            "openSession",
            vec![V::Unit],
        );
        assert!(matches!(
            NativeContext::default().root(call),
            Err(NativeExit::Defect(ref errors))
                if errors == &["Rust ABI: no provider serves std/http::HttpClient"]
        ));
    }
}
