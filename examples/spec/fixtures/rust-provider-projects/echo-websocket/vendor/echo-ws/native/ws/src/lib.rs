//! A WebSocket client provider whose server is an in-memory echo: it answers
//! each message with the same message and a close with the same code and
//! reason. It reports connections and closes on stderr, so a test can see
//! that every connection is closed.
use seseragi_provider_abi::{
    Completion, HandleToken, Outcome, Provider, ProviderError, Registration, Sink, Value,
};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

enum Event {
    Text(String),
    Bytes(Vec<u8>),
    Closed(i64, String),
}

impl Event {
    fn value(&self) -> Value {
        match self {
            Event::Text(text) => Value::variant("TextMessage", Value::String(text.clone())),
            Event::Bytes(bytes) => Value::variant("BytesMessage", Value::Bytes(bytes.clone())),
            Event::Closed(code, reason) => Value::variant(
                "RemoteClosed",
                Value::record([
                    ("code", Value::Int(*code)),
                    ("reason", Value::String(reason.clone())),
                    ("wasClean", Value::Bool(true)),
                ]),
            ),
        }
    }
}

#[derive(Default)]
struct State {
    /// Echoes not delivered yet.
    events: VecDeque<Event>,
    /// The open `receive` subscription and its demand.
    sink: Option<Sink>,
    demand: u64,
    closed: bool,
    /// The close went out, so every later subscription completes at once.
    finished: bool,
}

impl State {
    fn flush(&mut self) {
        let Some(sink) = self.sink.clone() else {
            return;
        };
        if self.finished {
            sink.complete();
            return;
        }
        while self.demand > 0 {
            let Some(event) = self.events.pop_front() else {
                return;
            };
            self.demand -= 1;
            sink.next(event.value());
            if matches!(event, Event::Closed(..)) {
                self.finished = true;
                sink.complete();
                return;
            }
        }
    }
}

struct Connection {
    protocol: String,
    state: Mutex<State>,
}

fn done(value: Value) -> Completion {
    Completion::Done(Ok(Outcome::Success(value)))
}

fn fail(tag: &str, message: &str) -> Completion {
    Completion::Done(Ok(Outcome::Failure(Value::variant(
        tag,
        Value::String(message.into()),
    ))))
}

fn defect(message: &str) -> Completion {
    Completion::Done(Err(ProviderError::new(message)))
}

fn connection(value: Option<&Value>) -> Option<Arc<Connection>> {
    match value {
        Some(Value::Handle(token)) => token.get::<Arc<Connection>>().cloned(),
        _ => None,
    }
}

pub fn websocket_client_provider() -> Provider {
    Provider::new()
        .resource("connect", |input, _| {
            let (Some(Value::String(url)), Some(Value::Array(protocols))) =
                (input.field("url"), input.field("protocols"))
            else {
                return defect("expected a ConnectRequest");
            };
            if !url.starts_with("ws://") && !url.starts_with("wss://") {
                return fail("InvalidWebSocketUrl", "WebSocket URL is invalid");
            }
            if !url.starts_with("ws://echo.test/") {
                return fail("WebSocketConnectionFailed", "connection refused");
            }
            let protocol = match protocols.first() {
                Some(Value::String(protocol)) => protocol.clone(),
                _ => String::new(),
            };
            eprintln!("echo-ws: connected {url}");
            done(Value::Handle(HandleToken::new(Arc::new(Connection {
                protocol,
                state: Mutex::new(State::default()),
            }))))
        })
        .one_shot("protocol", |input, _| match connection(Some(&input)) {
            Some(connection) => done(Value::String(connection.protocol.clone())),
            None => defect("expected a ConnectionHandle"),
        })
        .one_shot("send", |input, _| {
            let Some(connection) = connection(input.field("connection")) else {
                return defect("expected a ConnectionHandle");
            };
            let event = match input.field("message") {
                Some(Value::Variant { tag, value }) => match (tag.as_str(), value.as_ref()) {
                    ("TextMessage", Value::String(text)) => Event::Text(text.clone()),
                    ("BytesMessage", Value::Bytes(bytes)) => Event::Bytes(bytes.clone()),
                    _ => return defect("expected a message"),
                },
                _ => return defect("expected a message"),
            };
            let mut state = connection.state.lock().unwrap();
            if state.closed {
                return fail("WebSocketClosed", "WebSocket is closed");
            }
            state.events.push_back(event);
            state.flush();
            done(Value::Unit)
        })
        .one_shot("closeConnection", |input, _| {
            let (Some(connection), Some(Value::Int(code)), Some(Value::String(reason))) = (
                connection(input.field("connection")),
                input.field("code"),
                input.field("reason"),
            ) else {
                return defect("expected a close");
            };
            let mut state = connection.state.lock().unwrap();
            if !state.closed {
                state.closed = true;
                eprintln!("echo-ws: closed {code} {reason:?}");
                state.events.push_back(Event::Closed(*code, reason.clone()));
                state.flush();
            }
            done(Value::Unit)
        })
        .subscription("receive", |input, sink| {
            let Some(connection) = connection(Some(&input)) else {
                return Err(ProviderError::new("expected a ConnectionHandle"));
            };
            {
                // One receiver at a time, as spec 10 allows.
                let mut state = connection.state.lock().unwrap();
                if state.sink.is_some() {
                    return Err(ProviderError::new(
                        "WebSocket connection already has an active receiver",
                    ));
                }
                state.sink = Some(sink);
                state.demand = 0;
            }
            let (demanded, detached) = (Arc::clone(&connection), connection);
            Ok(Registration::new(
                move |count| {
                    let mut state = demanded.state.lock().unwrap();
                    state.demand += count;
                    state.flush();
                },
                move || {
                    let mut state = detached.state.lock().unwrap();
                    state.sink = None;
                    state.demand = 0;
                },
            ))
        })
}
