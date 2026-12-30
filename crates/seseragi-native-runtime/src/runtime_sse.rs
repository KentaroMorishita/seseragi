// `std/sse`: Server-Sent Events values, the wire encoding, the event-stream
// parser over HTTP events, and the streaming response. The parser follows the
// TS target's: a fatal UTF-8 decoder that drops one leading BOM, EventSource
// line framing, and a per-event byte limit.

const NATIVE_SSE_EVENT: &str = "std/sse::Event";
const NATIVE_SSE_DECODE_LIMIT: &str = "std/sse::DecodeLimit";
const NATIVE_SSE_DEFAULT_DECODE_LIMIT: i64 = 1024 * 1024;
const NATIVE_SSE_MAX_SAFE_INTEGER: i64 = 9_007_199_254_740_991;

fn native_sse_event(data: V, name: V, id: V, retry: V) -> V {
    V::adt(
        NATIVE_SSE_EVENT,
        V::Record(Shared::new(Fields::from([
            ("data".into(), data),
            ("event".into(), name),
            ("id".into(), id),
            ("retryMillis".into(), retry),
        ]))),
    )
}

fn native_sse_record_field<'a>(record: &'a Fields, field: &str) -> &'a V {
    record
        .get(field)
        .unwrap_or_else(|| panic!("Rust ABI: missing record field {field}"))
}

fn native_sse_maybe_ref(value: &V) -> Option<&V> {
    let V::Adt(adt) = value else {
        return None;
    };
    (adt.get().0 == "std/prelude::Just").then_some(&adt.get().1)
}

fn native_sse_event_field(event: &V, field: &str) -> V {
    native_http_inner(event, NATIVE_SSE_EVENT).field(field)
}

fn native_sse_line_break(text: &str) -> bool {
    text.as_bytes().iter().any(|&b| b == b'\r' || b == b'\n')
}

fn native_sse_error(tag: &'static str, payload: V) -> V {
    V::adt(tag, payload)
}

// Rebuilds an event with one field replaced.
fn native_sse_with(event: &V, field: &str, value: V) -> V {
    let inner = native_http_inner(event, NATIVE_SSE_EVENT);
    let mut fields = ["data", "event", "id", "retryMillis"].map(|name| inner.field(name));
    let index = match field {
        "event" => 1,
        "id" => 2,
        _ => 3,
    };
    fields[index] = value;
    let [data, name, id, retry] = fields;
    native_sse_event(data, name, id, retry)
}

fn native_sse_push_i64(out: &mut Vec<u8>, value: i64) {
    let mut buf = [0u8; 20];
    let mut n = value.unsigned_abs();
    let mut i = buf.len();
    loop {
        i -= 1;
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    if value < 0 {
        i -= 1;
        buf[i] = b'-';
    }
    out.extend_from_slice(&buf[i..]);
}

fn native_sse_encode(event: &V) -> Vec<u8> {
    let V::Record(fields) = native_http_inner(event, NATIVE_SSE_EVENT) else {
        panic!("Rust ABI: expected Record")
    };
    let map = fields.get();
    let event_name = native_sse_maybe_ref(native_sse_record_field(map, "event")).map(native_text);
    let id = native_sse_maybe_ref(native_sse_record_field(map, "id")).map(native_text);
    let retry = native_sse_maybe_ref(native_sse_record_field(map, "retryMillis"));
    let data = native_text(native_sse_record_field(map, "data"));

    let capacity = data.len()
        + 8
        + event_name.map_or(0, |s| s.len() + 8)
        + id.map_or(0, |s| s.len() + 5)
        + retry.map_or(0, |_| 24);
    let mut out = Vec::with_capacity(capacity);

    if let Some(name) = event_name {
        out.extend_from_slice(b"event: ");
        out.extend_from_slice(name.as_bytes());
        out.push(b'\n');
    }
    if let Some(id) = id {
        out.extend_from_slice(b"id: ");
        out.extend_from_slice(id.as_bytes());
        out.push(b'\n');
    }
    if let Some(retry) = retry {
        out.extend_from_slice(b"retry: ");
        match retry {
            V::Int(value) => native_sse_push_i64(&mut out, *value),
            value => out.extend_from_slice(native_text(value).as_bytes()),
        }
        out.push(b'\n');
    }

    let bytes = data.as_bytes();
    let mut start = 0;
    while let Some(offset) = bytes[start..]
        .iter()
        .position(|&b| b == b'\n' || b == b'\r')
    {
        let index = start + offset;
        out.extend_from_slice(b"data: ");
        out.extend_from_slice(&bytes[start..index]);
        out.push(b'\n');
        start = if bytes[index] == b'\r' && bytes.get(index + 1) == Some(&b'\n') {
            index + 2
        } else {
            index + 1
        };
    }
    out.extend_from_slice(b"data: ");
    out.extend_from_slice(&bytes[start..]);
    out.extend_from_slice(b"\n\n");
    out
}

// Splits on CRLF, CR or LF, as `split(/\r\n|\r|\n/u)` does.
#[cfg(test)]
fn native_sse_split_lines(text: &str) -> Vec<&str> {
    let bytes = text.as_bytes();
    let mut lines = Vec::new();
    let (mut start, mut index) = (0, 0);
    while index < bytes.len() {
        match bytes[index] {
            b'\r' => {
                lines.push(&text[start..index]);
                index += if bytes.get(index + 1) == Some(&b'\n') {
                    2
                } else {
                    1
                };
                start = index;
            }
            b'\n' => {
                lines.push(&text[start..index]);
                index += 1;
                start = index;
            }
            _ => index += 1,
        }
    }
    lines.push(&text[start..]);
    lines
}

// The whitespace that JavaScript's `String.prototype.trim` removes.
fn native_sse_js_whitespace(character: char) -> bool {
    (character.is_whitespace() && character != '\u{85}') || character == '\u{feff}'
}

// The parser state between pulls. A cursor keeps it in a reference cell as a
// record, so it lives and dies with the cursor. The events of a chunk are
// moved to the cursor's queue before the next pull.
#[derive(Default)]
struct NativeSseParser {
    // Bytes of a UTF-8 sequence that the next chunk completes.
    partial: Vec<u8>,
    // Whether the first character was decoded, and its BOM dropped.
    decoded: bool,
    // Decoded UTF-8 text after the last line ending.
    text: Vec<u8>,
    // The bytes of the lines of the event being read.
    block: usize,
    data: String,
    has_data: bool,
    event: Option<String>,
    id: Option<String>,
    retry: Option<i64>,
    recognized: bool,
    events: std::collections::VecDeque<V>,
    started: bool,
    trailers: bool,
}

fn native_sse_maybe_owned_text(value: Option<String>) -> V {
    native_maybe(value.map(|text| V::Text(Shared::new(text))))
}

fn native_sse_bytes_ref(value: &V) -> &[u8] {
    let V::Bytes(bytes) = value else {
        panic!("Rust ABI: expected Bytes")
    };
    bytes.get()
}

fn native_sse_list(value: &V) -> Vec<V> {
    let V::Array(values) = value else {
        panic!("Rust ABI: expected Array")
    };
    values.get().clone()
}

impl NativeSseParser {
    fn load(value: &V) -> Self {
        let V::Record(fields) = value else {
            panic!("Rust ABI: expected Record")
        };
        let map = fields.get();
        Self {
            partial: native_sse_bytes_ref(native_sse_record_field(map, "partial")).to_vec(),
            decoded: native_sse_record_field(map, "decoded").boolean(),
            text: native_sse_bytes_ref(native_sse_record_field(map, "text")).to_vec(),
            block: native_http_int(native_sse_record_field(map, "block")) as usize,
            data: native_text(native_sse_record_field(map, "data")).to_owned(),
            has_data: native_sse_record_field(map, "has_data").boolean(),
            event: native_sse_maybe_ref(native_sse_record_field(map, "event"))
                .map(|v| native_text(v).to_owned()),
            id: native_sse_maybe_ref(native_sse_record_field(map, "id"))
                .map(|v| native_text(v).to_owned()),
            retry: native_sse_maybe_ref(native_sse_record_field(map, "retry")).map(native_http_int),
            recognized: native_sse_record_field(map, "recognized").boolean(),
            events: Default::default(),
            started: native_sse_record_field(map, "started").boolean(),
            trailers: native_sse_record_field(map, "trailers").boolean(),
        }
    }

    fn store(self) -> V {
        V::Record(Shared::new(Fields::from([
            ("partial".into(), V::Bytes(Shared::new(self.partial))),
            ("decoded".into(), V::Bool(self.decoded)),
            ("text".into(), V::Bytes(Shared::new(self.text))),
            ("block".into(), V::Int(self.block as i64)),
            ("data".into(), V::Text(Shared::new(self.data))),
            ("has_data".into(), V::Bool(self.has_data)),
            ("event".into(), native_sse_maybe_owned_text(self.event)),
            ("id".into(), native_sse_maybe_owned_text(self.id)),
            ("retry".into(), native_maybe(self.retry.map(V::Int))),
            ("recognized".into(), V::Bool(self.recognized)),
            ("started".into(), V::Bool(self.started)),
            ("trailers".into(), V::Bool(self.trailers)),
        ])))
    }

    // Decodes a chunk. An incomplete sequence at the end waits. An invalid one
    // fails, after the lines before it.
    fn push(&mut self, limit: u64, chunk: &[u8]) -> Result<(), V> {
        if self.partial.is_empty() {
            return self.push_bytes(limit, chunk);
        }
        let mut bytes = std::mem::take(&mut self.partial);
        bytes.extend_from_slice(chunk);
        self.push_bytes(limit, &bytes)
    }

    fn push_bytes(&mut self, limit: u64, bytes: &[u8]) -> Result<(), V> {
        let (text, invalid) = match std::str::from_utf8(bytes) {
            Ok(text) => (text, false),
            Err(error) => {
                let (valid, rest) = bytes.split_at(error.valid_up_to());
                let invalid = error.error_len().is_some();
                if !invalid {
                    self.partial.extend_from_slice(rest);
                }
                let text = std::str::from_utf8(valid).expect("valid UTF-8 prefix");
                (text, invalid)
            }
        };
        self.push_decoded(limit, text)?;
        if invalid {
            return self.invalid_utf8(limit);
        }
        Ok(())
    }

    // No later LF can belong to a CR before the invalid bytes.
    fn invalid_utf8(&mut self, limit: u64) -> Result<(), V> {
        self.drain(limit, true)?;
        Err(native_sse_error("std/sse::SseInvalidUtf8", V::Unit))
    }

    fn push_decoded(&mut self, limit: u64, mut decoded: &str) -> Result<(), V> {
        if !self.decoded && !decoded.is_empty() {
            self.decoded = true;
            decoded = decoded.strip_prefix('\u{feff}').unwrap_or(decoded);
        }
        if self.text.is_empty() {
            match self.drain_str(limit, decoded, false) {
                Ok(consumed) => {
                    if consumed < decoded.len() {
                        self.text.extend_from_slice(&decoded.as_bytes()[consumed..]);
                    }
                    Ok(())
                }
                Err((consumed, error)) => {
                    if consumed < decoded.len() {
                        self.text.extend_from_slice(&decoded.as_bytes()[consumed..]);
                    }
                    Err(error)
                }
            }
        } else {
            self.text.extend_from_slice(decoded.as_bytes());
            self.drain(limit, false)
        }
    }

    fn finish(&mut self, limit: u64) -> Result<(), V> {
        if !self.partial.is_empty() {
            return self.invalid_utf8(limit);
        }
        // EOF is not a blank line, so an incomplete final block is dropped.
        self.drain(limit, true)
    }

    fn drain(&mut self, limit: u64, end: bool) -> Result<(), V> {
        let mut text = std::mem::take(&mut self.text);
        let result = {
            let input = std::str::from_utf8(&text).expect("decoded SSE text is UTF-8");
            self.drain_str(limit, input, end)
        };
        match result {
            Ok(consumed) => {
                if end {
                    text.clear();
                } else if consumed > 0 {
                    text.drain(..consumed);
                }
                self.text = text;
                Ok(())
            }
            Err((consumed, error)) => {
                if consumed > 0 {
                    text.drain(..consumed);
                }
                self.text = text;
                Err(error)
            }
        }
    }

    fn drain_str(&mut self, limit: u64, input: &str, end: bool) -> Result<usize, (usize, V)> {
        let too_large = || native_sse_error("std/sse::SseEventTooLarge", V::Int(limit as i64));
        let bytes = input.as_bytes();
        let mut start = 0;
        loop {
            let rest = &bytes[start..];
            let mut index = 0;
            let mut first_colon = None;
            let mut ending = None;
            while index < rest.len() {
                match rest[index] {
                    b'\n' => {
                        ending = Some((index, 1));
                        break;
                    }
                    b'\r' => {
                        if index + 1 >= rest.len() && !end {
                            break;
                        }
                        let length = if rest.get(index + 1) == Some(&b'\n') {
                            2
                        } else {
                            1
                        };
                        ending = Some((index, length));
                        break;
                    }
                    b':' if first_colon.is_none() => {
                        first_colon = Some(index);
                        index += 1;
                    }
                    _ => index += 1,
                }
            }
            let Some((index, length)) = ending else {
                let pending = bytes.len() - start;
                if (self.block + pending) as u64 > limit {
                    return Err((start, too_large()));
                }
                return Ok(start);
            };
            let line = &input[start..start + index];
            start += index + length;
            self.block += index + length;
            if self.block as u64 > limit {
                return Err((start, too_large()));
            }
            if let Err(error) = self.line(line, first_colon) {
                return Err((start, error));
            }
        }
    }

    fn line(&mut self, line: &str, first_colon: Option<usize>) -> Result<(), V> {
        if line.is_empty() {
            if self.recognized {
                self.events.push_back(native_sse_event(
                    V::Text(Shared::new(std::mem::take(&mut self.data))),
                    native_sse_maybe_owned_text(self.event.take()),
                    native_sse_maybe_owned_text(self.id.take()),
                    native_maybe(self.retry.take().map(V::Int)),
                ));
            } else {
                self.data.clear();
                self.event = None;
                self.id = None;
                self.retry = None;
            }
            self.block = 0;
            self.has_data = false;
            self.recognized = false;
            return Ok(());
        }
        if first_colon == Some(0) {
            return Ok(());
        }
        let (name, raw) = match first_colon {
            Some(separator) => (&line[..separator], &line[separator + 1..]),
            None => (line, ""),
        };
        let value = raw.strip_prefix(' ').unwrap_or(raw);
        match name {
            "data" => {
                self.recognized = true;
                if self.has_data {
                    self.data.push('\n');
                } else {
                    self.has_data = true;
                }
                self.data.push_str(value);
            }
            "event" => {
                self.recognized = true;
                self.event = Some(value.to_owned());
            }
            "id" => {
                if value.as_bytes().contains(&b'\0') {
                    return Err(native_sse_error("std/sse::SseMalformedId", V::Unit));
                }
                self.recognized = true;
                self.id = Some(value.to_owned());
            }
            "retry" => {
                let malformed = || native_sse_error("std/sse::SseMalformedRetry", V::text(value));
                if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(malformed());
                }
                let digits = value.trim_start_matches('0');
                let retry = if digits.is_empty() {
                    0
                } else if digits.len() > 16 {
                    return Err(malformed());
                } else {
                    digits.parse::<i64>().map_err(|_| malformed())?
                };
                if retry > NATIVE_SSE_MAX_SAFE_INTEGER {
                    return Err(malformed());
                }
                self.recognized = true;
                self.retry = Some(retry);
            }
            _ => {}
        }
        Ok(())
    }

    // The failure to report from outside the text: a pending CR ends its line
    // first, and that line may be invalid itself.
    fn after_pending(&mut self, limit: u64, error: V) -> V {
        self.drain(limit, true).err().unwrap_or(error)
    }

    // Applies one HTTP event of the response.
    fn http_event(&mut self, limit: u64, event: &V) -> Result<(), V> {
        let malformed =
            |message: &str| native_sse_error("std/sse::SseMalformedHttpEvents", V::text(message));
        if event.tagged("std/http::InformationalResponse") {
            if self.started {
                return Err(self.after_pending(
                    limit,
                    malformed("informational response followed final response"),
                ));
            }
            return Ok(());
        }
        if event.tagged("std/http::ResponseStarted") {
            if self.started {
                return Err(self.after_pending(limit, malformed("response started twice")));
            }
            self.started = true;
            let head = event.payload();
            let status =
                native_http_int(native_http_inner(&head.field("status"), "std/http::Status"));
            if !(200..=299).contains(&status) {
                return Err(native_sse_error(
                    "std/sse::SseUnexpectedStatus",
                    V::Int(status),
                ));
            }
            let values: Vec<String> = native_http_headers(&head.field("headers"))
                .into_iter()
                .filter(|(name, _)| name == "content-type")
                .map(|(_, value)| value)
                .collect();
            let value = values.first().cloned().unwrap_or_default();
            let media = value
                .split(';')
                .next()
                .unwrap_or("")
                .trim_matches(native_sse_js_whitespace)
                .to_lowercase();
            if values.len() != 1 || media != "text/event-stream" {
                return Err(native_sse_error(
                    "std/sse::SseInvalidContentType",
                    V::text(&value),
                ));
            }
            return Ok(());
        }
        if event.tagged("std/http::ResponseBodyChunk") {
            if !self.started || self.trailers {
                return Err(self.after_pending(
                    limit,
                    malformed(if !self.started {
                        "body arrived before response head"
                    } else {
                        "body arrived after trailers"
                    }),
                ));
            }
            let payload = event.payload();
            return self.push(limit, native_sse_bytes_ref(&payload));
        }
        if !self.started || self.trailers {
            return Err(self.after_pending(limit, malformed("trailers are out of order")));
        }
        self.trailers = true;
        Ok(())
    }
}

fn native_sse_left() -> V {
    V::fun(vec![], |_, failure| native_left(failure))
}

fn native_sse_fail(error: V) -> V {
    V::leaf(vec![error], |c, _| Err(NativeExit::failure(c[0].clone())))
}

fn native_sse_limit(limit: &V) -> u64 {
    native_http_int(native_http_inner(limit, NATIVE_SSE_DECODE_LIMIT)) as u64
}

// The next event. Captures: the limit, the parser state cell, the HTTP event
// cursor and the queue cell, which holds the events of the last chunk, the
// index of the next one, and the failure that follows them. Underlying failures are wrapped in Left, parser
// failures in Right.
fn native_sse_pull(c: &[V]) -> V {
    let queue = c[3].read_reference();
    let (V::Array(events), V::Int(next)) = (queue.field("events"), queue.field("next")) else {
        panic!("Rust ABI: expected the SSE event queue")
    };
    if let Some(event) = events.get().get(next as usize) {
        let failure = queue.field("failure");
        c[3].write_reference(native_sse_queue(events.clone(), next + 1, failure));
        return stream_pure(stream_item(event.clone()));
    }
    if let Some(error) = native_sse_maybe_ref(&queue.field("failure")) {
        return native_sse_fail(error.clone());
    }
    // Once EOF has flushed the queue, never pull the source again.
    if matches!(c[1].read_reference(), V::Unit) {
        return stream_pure(stream_done());
    }
    V::bind(
        V::effect(Instruction::Attempt, vec![stream_pull(&c[2])]),
        V::fun(c.to_vec(), |c, attempted| {
            let limit = native_sse_limit(&c[0]);
            let mut parser = NativeSseParser::load(&c[1].read_reference());
            let next = attempted.payload();
            let disconnected = attempted.tagged("std/prelude::Left");
            let finished = !disconnected && next.tagged("std/prelude::Nothing");
            let result = if disconnected {
                Err(match parser.drain(limit, true) {
                    Ok(()) => native_left(next),
                    Err(earlier) => native_right(earlier),
                })
            } else if finished {
                // EOF may resolve a pending CR as a blank line.
                parser
                    .finish(limit)
                    .and_then(|()| {
                        if parser.started {
                            Ok(())
                        } else {
                            Err(native_sse_error(
                                "std/sse::SseMalformedHttpEvents",
                                V::text("response did not start"),
                            ))
                        }
                    })
                    .map_err(native_right)
            } else {
                parser
                    .http_event(limit, &next.payload())
                    .map_err(native_right)
            };
            let events = std::mem::take(&mut parser.events);
            c[1].write_reference(if finished { V::Unit } else { parser.store() });
            c[3].write_reference(native_sse_queue(
                Shared::new(events.into_iter().collect()),
                0,
                native_maybe(result.err()),
            ));
            native_stream_defer(c.to_vec(), |c, _| native_sse_pull(c))
        }),
    )
}

fn native_sse_queue(events: Shared<Vec<V>>, next: i64, failure: V) -> V {
    native_http_record(vec![
        ("events", V::Array(events)),
        ("next", V::Int(next)),
        ("failure", failure),
    ])
}

fn native_sse_events(limit: V, source: V) -> V {
    V::fun(vec![limit, source], |c, _| {
        V::bind(
            V::effect(
                Instruction::MapError,
                vec![native_sse_left(), stream_open(&c[1])],
            ),
            V::fun(vec![c[0].clone()], |c, cursor| {
                let state = stream_cell(NativeSseParser::default().store());
                let queue = stream_cell(native_sse_queue(
                    Shared::new(Vec::new()),
                    0,
                    native_maybe(None),
                ));
                let pull = V::fun(vec![c[0].clone(), state, cursor.clone(), queue], |c, _| {
                    native_stream_defer(c.to_vec(), |c, _| native_sse_pull(c))
                });
                stream_pure(stream_forward_close(pull, cursor))
            }),
        )
    })
}

// Adds the event-stream content type and `no-cache` unless given.
fn native_sse_response_headers(headers: &V) -> V {
    let mut entries = native_sse_list(headers);
    let has = |entries: &[V], name: &str| {
        entries
            .iter()
            .any(|entry| native_text(&entry.field("name")).to_lowercase() == name)
    };
    for (name, value) in [
        ("content-type", "text/event-stream"),
        ("cache-control", "no-cache"),
    ] {
        if !has(&entries, name) {
            entries.push(native_http_record(vec![
                ("name", V::text(name)),
                ("value", V::text(value)),
            ]));
        }
    }
    V::Array(Shared::new(entries))
}

pub fn native_sse_operation(name: &str, arguments: Vec<V>) -> V {
    let a = &arguments;
    let nothing = || native_maybe(None);
    match name {
        "std/sse::event" => native_sse_event(a[0].clone(), nothing(), nothing(), nothing()),
        "std/sse::withEventName" => {
            if native_sse_line_break(native_text(&a[0])) {
                native_left(native_sse_error(
                    "std/sse::InvalidSseEventName",
                    a[0].clone(),
                ))
            } else {
                native_right(native_sse_with(
                    &a[1],
                    "event",
                    native_maybe(Some(a[0].clone())),
                ))
            }
        }
        "std/sse::withId" => {
            let id = native_text(&a[0]);
            if native_sse_line_break(id) || id.contains('\0') {
                native_left(native_sse_error("std/sse::InvalidSseEventId", a[0].clone()))
            } else {
                native_right(native_sse_with(
                    &a[1],
                    "id",
                    native_maybe(Some(a[0].clone())),
                ))
            }
        }
        "std/sse::withRetryMillis" => {
            let retry = native_http_int(&a[0]);
            if (0..=NATIVE_SSE_MAX_SAFE_INTEGER).contains(&retry) {
                native_right(native_sse_with(
                    &a[1],
                    "retryMillis",
                    native_maybe(Some(a[0].clone())),
                ))
            } else {
                native_left(native_sse_error(
                    "std/sse::InvalidSseRetryMillis",
                    a[0].clone(),
                ))
            }
        }
        "std/sse::eventData" => native_sse_event_field(&a[0], "data"),
        "std/sse::eventName" => native_sse_event_field(&a[0], "event"),
        "std/sse::eventId" => native_sse_event_field(&a[0], "id"),
        "std/sse::eventRetryMillis" => native_sse_event_field(&a[0], "retryMillis"),
        "std/sse::encode" => V::Bytes(Shared::new(native_sse_encode(&a[0]))),
        "std/sse::keepAlive" => {
            let comment = native_text(&a[0]);
            if native_sse_line_break(comment) {
                native_left(native_sse_error("std/sse::InvalidSseComment", a[0].clone()))
            } else {
                let mut out = Vec::with_capacity(comment.len() + 4);
                out.extend_from_slice(b": ");
                out.extend_from_slice(comment.as_bytes());
                out.extend_from_slice(b"\n\n");
                native_right(V::Bytes(Shared::new(out)))
            }
        }
        "std/sse::decodeLimit" => {
            let bytes = native_http_int(&a[0]);
            if (1..=NATIVE_SSE_MAX_SAFE_INTEGER).contains(&bytes) {
                native_right(V::adt(NATIVE_SSE_DECODE_LIMIT, a[0].clone()))
            } else {
                native_left(native_sse_error(
                    "std/sse::InvalidSseDecodeLimit",
                    a[0].clone(),
                ))
            }
        }
        "std/sse::defaultDecodeLimit" => V::adt(
            NATIVE_SSE_DECODE_LIMIT,
            V::Int(NATIVE_SSE_DEFAULT_DECODE_LIMIT),
        ),
        "std/sse::withLastEventId" => {
            let id = native_text(&a[0]);
            if native_sse_line_break(id) || id.contains('\0') {
                return native_left(native_sse_error("std/sse::InvalidSseEventId", a[0].clone()));
            }
            let result = native_http_operation(
                "std/http::withRequestHeader",
                vec![V::text("last-event-id"), a[0].clone(), a[1].clone()],
            );
            if result.tagged("std/prelude::Left") {
                return native_left(native_sse_error("std/sse::InvalidSseEventId", a[0].clone()));
            }
            result
        }
        "std/sse::events" => native_sse_events(a[0].clone(), a[1].clone()),
        "std/sse::response" => native_http_server_operation(
            "std/http/server::streamResponse",
            vec![
                V::Int(200),
                native_sse_response_headers(&a[0]),
                native_stream_operation(
                    "std/stream::map",
                    vec![
                        V::fun(vec![], |_, event| {
                            V::Bytes(Shared::new(native_sse_encode(&event)))
                        }),
                        a[1].clone(),
                    ],
                ),
            ],
        ),
        _ => panic!("Rust ABI: unknown std/sse operation {name}"),
    }
}

#[cfg(test)]
mod sse_tests {
    use super::*;

    // The events a body yields, read in the given pieces, or the failure.
    fn parse(limit: u64, pieces: &[&[u8]]) -> Result<Vec<String>, String> {
        let mut parser = NativeSseParser::default();
        let mut events = Vec::new();
        for piece in pieces {
            parser.push(limit, piece).map_err(|error| error.render())?;
            events.extend(parser.events.drain(..));
        }
        parser.finish(limit).map_err(|error| error.render())?;
        events.extend(parser.events);
        Ok(events
            .iter()
            .map(|event| native_text(&native_sse_event_field(event, "data")).to_owned())
            .collect())
    }

    #[test]
    fn a_body_reads_the_same_in_any_pieces() {
        assert_eq!(parse(1024, &[b"data: x\r", b"\r"]).unwrap(), ["x"]);
        let body = "\u{feff}: c\r\ndata: 雪\r\ndata: b\r\rdata: c\n\nid: 1\r\n\r\ndata: tail";
        let whole = parse(1024, &[body.as_bytes()]).unwrap();
        assert_eq!(whole, ["雪\nb", "c", ""]);
        let bytes: Vec<&[u8]> = body.as_bytes().chunks(1).collect();
        assert_eq!(parse(1024, &bytes).unwrap(), whole);
        let pairs: Vec<&[u8]> = body.as_bytes().chunks(2).collect();
        assert_eq!(parse(1024, &pairs).unwrap(), whole);
    }

    #[test]
    fn the_limit_counts_the_bytes_of_an_event_and_its_pending_line() {
        assert!(parse(10, &[b"data: ab\n\n"]).is_ok());
        assert!(parse(10, &[b"data: abc\n\n"]).is_err());
        assert!(parse(10, &[b"data: 0123"]).is_ok());
        assert!(parse(10, &[b"data: 01234"]).is_err());
        // A held partial character is not counted until it is decoded.
        let mut parser = NativeSseParser::default();
        assert!(parser.push(10, b"data: 0123\xe6").is_ok());
        assert!(parser.push(10, b"\xb5").is_ok());
        assert!(parser.push(10, b"\xb7").is_err());
    }

    #[test]
    fn utf8_fails_at_the_first_impossible_byte_or_at_the_end() {
        assert!(parse(64, &[b"data: \xe6"]).is_err());
        assert!(parse(64, &[b"data: \xe6\x41\n\n"]).is_err());
        assert!(parse(64, &[b"data: \xed\xa0\x80\n\n"]).is_err());
        assert_eq!(
            parse(64, &[b"\xef", b"\xbb\xbfdata: x\n\n"]).unwrap(),
            ["x"]
        );
    }

    #[test]
    fn encoding_splits_data_on_every_line_ending() {
        assert_eq!(native_sse_split_lines("a\r\nb\rc\nd"), ["a", "b", "c", "d"]);
        assert_eq!(native_sse_split_lines("\r\n"), ["", ""]);
        assert_eq!(native_sse_split_lines(""), [""]);
        assert!(native_sse_js_whitespace('\u{feff}'));
        assert!(!native_sse_js_whitespace('\u{85}'));
    }

    #[test]
    fn encode_writes_fields_and_multiline_data_in_spec_order() {
        let empty = native_sse_event(
            V::text(""),
            native_maybe(None),
            native_maybe(None),
            native_maybe(None),
        );
        assert_eq!(native_sse_encode(&empty), b"data: \n\n");

        let single = native_sse_event(
            V::text("hello"),
            native_maybe(None),
            native_maybe(None),
            native_maybe(None),
        );
        assert_eq!(native_sse_encode(&single), b"data: hello\n\n");

        let full = native_sse_event(
            V::text("a\r\nb\rc\nd"),
            native_maybe(Some(V::text("update"))),
            native_maybe(Some(V::text("evt-1"))),
            native_maybe(Some(V::Int(3000))),
        );
        assert_eq!(
            native_sse_encode(&full),
            b"event: update\nid: evt-1\nretry: 3000\ndata: a\ndata: b\ndata: c\ndata: d\n\n"
        );

        let retry_zero = native_sse_event(
            V::text("\r\n"),
            native_maybe(None),
            native_maybe(None),
            native_maybe(Some(V::Int(0))),
        );
        assert_eq!(
            native_sse_encode(&retry_zero),
            b"retry: 0\ndata: \ndata: \n\n"
        );
    }

    #[test]
    fn parser_preserves_empty_data_lines_state_roundtrip_and_colon_free_lines() {
        // Two empty `data:` lines produce "\n"; an event with only `id:` produces "".
        assert_eq!(
            parse(1024, &[b"data:\ndata:\n\nid: 1\n\n"]).unwrap(),
            ["\n", ""]
        );

        // Saving and reloading parser state mid-event preserves all fields.
        let mut parser = NativeSseParser::default();
        parser
            .push(1024, b"event: ping\r\nid: 9\r\nretry: 500\r\ndata: a\r")
            .map_err(|e| e.render())
            .unwrap();
        let saved = parser.store();
        let mut reloaded = NativeSseParser::load(&saved);
        reloaded
            .push(1024, b"\ndata: b\r\n\r\n")
            .map_err(|e| e.render())
            .unwrap();
        assert_eq!(reloaded.events.len(), 1);
        let ev = reloaded.events.pop_front().unwrap();
        assert_eq!(native_text(&native_sse_event_field(&ev, "data")), "a\nb");
        assert_eq!(
            native_text(native_sse_maybe_ref(&native_sse_event_field(&ev, "event")).unwrap()),
            "ping"
        );
        assert_eq!(
            native_text(native_sse_maybe_ref(&native_sse_event_field(&ev, "id")).unwrap()),
            "9"
        );
        assert_eq!(
            native_http_int(
                native_sse_maybe_ref(&native_sse_event_field(&ev, "retryMillis")).unwrap()
            ),
            500
        );

        // Many colon-free unknown field lines remain linear-time.
        let mut colon_free = vec![b'x'; 0];
        for _ in 0..50_000 {
            colon_free.extend_from_slice(b"ignored\n");
        }
        colon_free.extend_from_slice(b"data: ok\n\n");
        assert_eq!(parse(1024 * 1024, &[&colon_free]).unwrap(), ["ok"]);
    }

    #[test]
    fn with_last_event_id_accepts_only_header_values() {
        let req = native_http_operation(
            "std/http::request",
            vec![
                V::adt("std/http::Get", V::Unit),
                V::adt("std/http::HttpUrl", V::text("https://example.com/events")),
            ],
        );
        for bad in ["bad\x01id", "bad\x7fid", "bad\r\nid", "bad\0id", "あ"] {
            let result =
                native_sse_operation("std/sse::withLastEventId", vec![V::text(bad), req.clone()]);
            assert!(result.tagged("std/prelude::Left"), "{bad:?}");
            assert!(result.payload().tagged("std/sse::InvalidSseEventId"));
        }
        for good in ["evt-42", "evt\t42"] {
            let result =
                native_sse_operation("std/sse::withLastEventId", vec![V::text(good), req.clone()]);
            assert!(result.tagged("std/prelude::Right"), "{good:?}");
        }
    }
}
