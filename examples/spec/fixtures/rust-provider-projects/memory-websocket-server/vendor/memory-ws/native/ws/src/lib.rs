//! A WebSocket server provider whose clients are in memory: `listen` starts
//! a thread that accepts a script of connections, chosen by the port, one
//! after another. Each client sends its first message, then the next one
//! each time the application sends it something, and, unless it stays
//! quiet, closes after the last; the provider reports what the application
//! sent and each close on stderr. When a connection's handler ends, the provider closes it with
//! 1000 or 1011, and `closeServer` closes the open connections with 1001 and
//! waits for their handlers. Port 9 is in use.
use seseragi_provider_abi::{
    Callback, Completion, HandleToken, Outcome, Provider, ProviderError, Registration, Reply,
    Sink, Value,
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
    /// The client's events not delivered yet.
    events: VecDeque<Event>,
    /// The client's events it sends later, one per message it receives.
    later: VecDeque<Event>,
    sink: Option<Sink>,
    demand: u64,
    closed: bool,
}

impl State {
    fn flush(&mut self) {
        let Some(sink) = self.sink.clone() else {
            return;
        };
        while self.demand > 0 {
            let Some(event) = self.events.pop_front() else {
                return;
            };
            self.demand -= 1;
            sink.next(event.value());
            if matches!(event, Event::Closed(..)) {
                sink.complete();
                return;
            }
        }
    }

    /// Closes from the server's side: the client answers the close.
    fn close(&mut self, label: &str, code: i64, reason: &str) -> bool {
        if self.closed {
            return false;
        }
        self.closed = true;
        // The application closes the server once the stop connection's
        // handler ran, so which close that connection gets is a race.
        if label != "stop" {
            eprintln!("memory-ws: {label} closed {code} {reason:?}");
        }
        self.events.push_back(Event::Closed(code, reason.into()));
        self.flush();
        true
    }
}

struct Connection {
    label: String,
    state: Mutex<State>,
}

struct Server {
    port: i64,
    open: Mutex<Vec<Arc<Connection>>>,
    script: Mutex<Option<std::thread::JoinHandle<()>>>,
}

fn done(value: Value) -> Completion {
    Completion::Done(Ok(Outcome::Success(value)))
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

/// The connections of a port's script: a label, the subprotocol, the
/// client's messages, and whether the client closes after them.
fn script(port: i64) -> Vec<(&'static str, &'static str, Vec<Event>, bool)> {
    match port {
        1 => vec![
            (
                "chat",
                "chat.v1",
                vec![Event::Text("hello".into()), Event::Bytes(vec![1, 2])],
                true,
            ),
            ("boom", "", vec![Event::Text("boom".into())], true),
            ("stop", "", vec![Event::Text("stop".into())], true),
        ],
        2 => vec![("quiet", "", Vec::new(), false)],
        4 => vec![("late", "", vec![Event::Text("hi".into())], true)],
        _ => Vec::new(),
    }
}

fn run(server: Arc<Server>, callback: Callback) {
    for (label, protocol, events, closes) in script(server.port) {
        let connection = Arc::new(Connection {
            label: label.into(),
            state: Mutex::new(State::default()),
        });
        {
            let mut state = connection.state.lock().unwrap();
            state.later.extend(events);
            if closes {
                state.later.push_back(Event::Closed(1000, "bye".into()));
            }
            if let Some(first) = state.later.pop_front() {
                state.events.push_back(first);
            }
        }
        server.open.lock().unwrap().push(Arc::clone(&connection));
        let invocation = callback.invoke(Value::record([
            ("connection", Value::Handle(HandleToken::new(Arc::clone(&connection)))),
            ("protocol", Value::String(protocol.into())),
        ]));
        let (code, reason) = match invocation.reply() {
            Reply::Value(Value::Unit) => (1000, "handler completed"),
            Reply::Value(_) => (1011, "invalid reply"),
            Reply::Aborted => (1011, "handler failed"),
        };
        drop(invocation);
        connection.state.lock().unwrap().close(label, code, reason);
    }
}

pub fn websocket_server_provider() -> Provider {
    Provider::new()
        .resource("listen", |input, call| {
            let (Some(Value::Int(port)), Some(Value::String(path))) =
                (input.field("port"), input.field("path"))
            else {
                return defect("expected a ListenRequest");
            };
            if *port == 9 {
                return Completion::Done(Ok(Outcome::Failure(Value::variant(
                    "WebSocketConnectionFailed",
                    Value::String("port 9 is in use".into()),
                ))));
            }
            let Some(callback) = call.callback() else {
                return defect("listen came without a connection handler");
            };
            eprintln!("memory-ws: listening on {port}{path}");
            let server = Arc::new(Server {
                port: *port,
                open: Mutex::new(Vec::new()),
                script: Mutex::new(None),
            });
            let running = Arc::clone(&server);
            *server.script.lock().unwrap() = Some(std::thread::spawn(move || run(running, callback)));
            done(Value::Handle(HandleToken::new(server)))
        })
        .one_shot("closeServer", |input, _| {
            let Some(server) = (match &input {
                Value::Handle(token) => token.get::<Arc<Server>>().cloned(),
                _ => None,
            }) else {
                return defect("expected a ServerHandle");
            };
            for connection in server.open.lock().unwrap().iter() {
                connection
                    .state
                    .lock()
                    .unwrap()
                    .close(&connection.label, 1001, "server shutdown");
            }
            if let Some(script) = server.script.lock().unwrap().take() {
                let _ = script.join();
            }
            eprintln!("memory-ws: server {} closed", server.port);
            done(Value::Unit)
        })
        .one_shot("protocol", |_, _| defect("the protocol came with the connection"))
        .one_shot("send", |input, _| {
            let Some(connection) = connection(input.field("connection")) else {
                return defect("expected a ConnectionHandle");
            };
            let sent = match input.field("message") {
                Some(Value::Variant { tag, value }) => match (tag.as_str(), value.as_ref()) {
                    ("TextMessage", Value::String(text)) => format!("text {text:?}"),
                    ("BytesMessage", Value::Bytes(bytes)) => format!("bytes {bytes:?}"),
                    _ => return defect("expected a message"),
                },
                _ => return defect("expected a message"),
            };
            let mut state = connection.state.lock().unwrap();
            if state.closed {
                return Completion::Done(Ok(Outcome::Failure(Value::variant(
                    "WebSocketClosed",
                    Value::String("WebSocket is closed".into()),
                ))));
            }
            eprintln!("memory-ws: {} got {sent}", connection.label);
            // The client answers with its next message.
            if let Some(next) = state.later.pop_front() {
                state.events.push_back(next);
                state.flush();
            }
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
            connection
                .state
                .lock()
                .unwrap()
                .close(&connection.label, *code, reason);
            done(Value::Unit)
        })
        .subscription("receive", |input, sink| {
            let Some(connection) = connection(Some(&input)) else {
                return Err(ProviderError::new("expected a ConnectionHandle"));
            };
            {
                let mut state = connection.state.lock().unwrap();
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
