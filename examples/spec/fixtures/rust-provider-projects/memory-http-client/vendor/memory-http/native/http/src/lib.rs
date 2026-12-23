//! An HTTP client that answers from memory by the path of the URL. It shows
//! how a provider reads the request, pulls the body and stops.
use seseragi_provider_abi::{
    Attachment, AttachmentItem, Provider, ProviderError, Registration, Sink, Value,
};
use std::sync::{Arc, Condvar, Mutex};

/// The events the consumer has asked for and not received yet.
#[derive(Default)]
struct Demand {
    state: Mutex<(u64, bool)>,
    changed: Condvar,
}

impl Demand {
    /// Waits for demand; `false` once the consumer unsubscribed.
    fn take(&self) -> bool {
        let mut state = self.state.lock().unwrap();
        while state.0 == 0 && !state.1 {
            state = self.changed.wait(state).unwrap();
        }
        state.0 = state.0.saturating_sub(1);
        !state.1
    }

    fn add(&self, count: u64) {
        self.state.lock().unwrap().0 += count;
        self.changed.notify_all();
    }

    fn stop(&self) {
        self.state.lock().unwrap().1 = true;
        self.changed.notify_all();
    }
}

fn text(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Int(number)) => number.to_string(),
        _ => "?".into(),
    }
}

fn headers(entries: &[(&str, &str)]) -> Value {
    Value::Array(
        entries
            .iter()
            .map(|(name, value)| {
                Value::record([
                    ("name", Value::String((*name).into())),
                    ("value", Value::String((*value).into())),
                ])
            })
            .collect(),
    )
}

fn head(status: i64, entries: &[(&str, &str)]) -> Value {
    Value::record([
        ("version", Value::variant("Http1_1", Value::Unit)),
        ("status", Value::Int(status)),
        ("headers", headers(entries)),
    ])
}

fn started(entries: &[(&str, &str)]) -> Value {
    Value::variant("ResponseStarted", head(200, entries))
}

fn chunk(bytes: &[u8]) -> Value {
    Value::variant("ResponseBodyChunk", Value::Bytes(bytes.to_vec()))
}

fn failure(tag: &str, message: &str) -> Value {
    Value::variant(tag, Value::String(message.into()))
}

/// The method, the path, the length known in advance and the headers.
fn describe(request: &Value) -> (String, String) {
    let url = text(request.field("url"));
    let path = url.splitn(4, '/').nth(3).unwrap_or("").to_owned();
    let length = match request.field("hasKnownLength") {
        Some(Value::Bool(true)) => text(request.field("knownLength")),
        _ => "unknown".into(),
    };
    let mut line = format!("{} length={length}", text(request.field("method")));
    if let Some(Value::Array(entries)) = request.field("headers") {
        for entry in entries {
            line += &format!(" {}={}", text(entry.field("name")), text(entry.field("value")));
        }
    }
    (path, line)
}

fn answer(request: &Value, body: &Attachment, sink: &Sink, demand: &Demand) {
    let emit = |event: Value| demand.take() && sink.next(event);
    let (path, line) = describe(request);
    match path.as_str() {
        // Answers before the body ends, which cancels the body.
        "early" => {
            body.next();
            let waiting = {
                let body = body.clone();
                std::thread::spawn(move || body.next())
            };
            std::thread::sleep(std::time::Duration::from_millis(500));
            body.close();
            let _ = waiting.join();
            if emit(started(&[])) && emit(chunk(b"early")) {
                sink.complete();
            }
            return;
        }
        "endless" => {
            if emit(started(&[])) {
                while emit(chunk(b"0123456789")) {}
            }
            return;
        }
        "refused" => {
            sink.failure(failure("HttpConnectionFailure", "refused"));
            return;
        }
        "headless" => {
            sink.complete();
            return;
        }
        "gzip" => {
            if emit(started(&[("content-encoding", "gzip")])) && emit(chunk(b"x")) {
                sink.complete();
            }
            return;
        }
        _ => {}
    }
    let mut received = Vec::new();
    loop {
        match body.next() {
            AttachmentItem::Value(Value::Bytes(bytes)) => received.push(bytes),
            AttachmentItem::Value(_) => {
                sink.defect(ProviderError::new("expected Bytes"));
                return;
            }
            AttachmentItem::Failure(error) => {
                if path == "oversized" {
                    // Breaks the limit of a chunk after the body failed.
                    emit(chunk(&[0; 65_537]));
                    return;
                }
                sink.failure(if path == "reset" {
                    // The host notices only that the connection broke.
                    failure("HttpConnectionFailure", "reset")
                } else {
                    Value::variant("HttpRequestBodyFailure", error)
                });
                return;
            }
            AttachmentItem::End => break,
        }
    }
    let events = [
        Value::variant("InformationalResponse", head(103, &[])),
        started(&[("X-Request", &line), ("x-multi", "a"), ("x-multi", "b")]),
    ];
    let trailers = Value::variant("ResponseTrailers", headers(&[("x-end", "yes")]));
    if events.into_iter().all(emit)
        && received.iter().all(|bytes| emit(chunk(bytes)))
        && emit(trailers)
    {
        sink.complete();
    }
}

fn exchange(request: Value, body: Attachment, sink: Sink) -> Result<Registration, ProviderError> {
    let demand = Arc::new(Demand::default());
    let worker = {
        let demand = Arc::clone(&demand);
        std::thread::spawn(move || answer(&request, &body, &sink, &demand))
    };
    let asked = Arc::clone(&demand);
    Ok(Registration::new(
        move |count| asked.add(count),
        // The bridge closed the body, so the worker ends.
        move || {
            demand.stop();
            let _ = worker.join();
            eprintln!("exchange closed");
        },
    ))
}

pub fn http_client_provider() -> Provider {
    Provider::new().subscription_with_attachment("exchange", exchange)
}
