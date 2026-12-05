//! An HTTP server provider whose clients are in memory: `listen` starts a
//! thread that sends a script of requests, chosen by the port, through the
//! application's handler, and reports each response on stderr. Port 9 is in
//! use. `close` waits
//! for the script and reports the close, so a test can see that every
//! server is closed once.
use seseragi_provider_abi::{
    Callback, Completion, HandleToken, Outcome, Provider, ProviderError, Pull, Reply, Value,
};
use std::sync::Mutex;

struct Server {
    port: i64,
    script: Mutex<Option<std::thread::JoinHandle<()>>>,
}

fn done(value: Value) -> Completion {
    Completion::Done(Ok(Outcome::Success(value)))
}

fn error(message: &str) -> Completion {
    Completion::Done(Err(ProviderError::new(message)))
}

/// The requests of a port's script: the method, the path, and the body.
fn script(port: i64) -> Vec<(&'static str, &'static str, &'static str)> {
    match port {
        1 => vec![
            ("GET", "/hello", ""),
            ("POST", "/echo", "ping"),
            ("GET", "/stream", ""),
            ("GET", "/boom", ""),
            ("GET", "/stop", ""),
        ],
        2 => vec![("GET", "/once", ""), ("GET", "/again", "")],
        3 => vec![("GET", "/slow", "")],
        4 => vec![("GET", "/late", "")],
        5 => vec![("GET", "/gone", "")],
        _ => Vec::new(),
    }
}

fn request(method: &str, path: &str, body: &str) -> Value {
    Value::record([
        ("method", Value::String(method.into())),
        ("url", Value::String(format!("http://memory.test{path}"))),
        (
            "headers",
            Value::Array(vec![Value::record([
                ("name", Value::String("host".into())),
                ("value", Value::String("memory.test".into())),
            ])]),
        ),
        ("body", Value::Bytes(body.as_bytes().to_vec())),
    ])
}

fn text(bytes: &[u8]) -> String {
    format!("{:?}", String::from_utf8_lossy(bytes))
}

/// The response as the log shows it, or why it is invalid.
fn describe(invocation: &seseragi_provider_abi::Invocation, value: Value) -> Result<String, String> {
    let Value::Record(mut fields) = value else {
        return Err("a response is not a record".into());
    };
    let (Some(Value::Int(status)), Some(Value::Array(headers)), Some(Value::Variant { tag, value })) =
        (fields.remove("status"), fields.remove("headers"), fields.remove("body"))
    else {
        return Err("a response lacks a field".into());
    };
    let headers = headers
        .into_iter()
        .map(|header| match header {
            Value::Record(header) => match (header.get("name"), header.get("value")) {
                (Some(Value::String(name)), Some(Value::String(value))) => format!("{name}={value}"),
                _ => "?".into(),
            },
            _ => "?".into(),
        })
        .collect::<Vec<_>>()
        .join(",");
    let body = match (tag.as_str(), *value) {
        ("Bytes", Value::Bytes(bytes)) => {
            if !matches!(invocation.pull(), Pull::End) {
                return Err("a whole body is followed by chunks".into());
            }
            text(&bytes)
        }
        ("Stream", Value::Unit) => {
            let mut chunks = Vec::new();
            loop {
                match invocation.pull() {
                    Pull::Next(Value::Bytes(bytes)) => chunks.push(text(&bytes)),
                    Pull::Next(_) => return Err("a chunk is not Bytes".into()),
                    Pull::End => break,
                    Pull::Aborted => return Ok(format!("stream [{}] aborted", chunks.join(", "))),
                }
            }
            format!("stream [{}]", chunks.join(", "))
        }
        _ => return Err("a body is neither Bytes nor Stream".into()),
    };
    Ok(format!("{status} {headers} {body}"))
}

fn run(callback: Callback, port: i64) {
    for (method, path, body) in script(port) {
        let invocation = callback.invoke(request(method, path, body));
        // The client of /gone goes away before the answer.
        if path == "/gone" {
            std::thread::sleep(std::time::Duration::from_millis(50));
            invocation.cancel();
        }
        let line = match invocation.reply() {
            Reply::Value(value) => match describe(&invocation, value) {
                Ok(line) => line,
                Err(message) => format!("invalid response: {message}"),
            },
            Reply::Aborted => "aborted".into(),
        };
        // The application closes the server once it handled /stop, so
        // whether that response was written is a race.
        if path != "/stop" {
            eprintln!("memory-http: {method} {path} -> {line}");
        }
    }
}

pub fn http_server_provider() -> Provider {
    Provider::new()
        .resource("listen", |input, call| {
            let Value::Record(fields) = input else {
                return error("expected a ListenRequest record");
            };
            let (2, Some(Value::Int(port)), Some(Value::Variant { tag, value })) =
                (fields.len(), fields.get("port"), fields.get("hostname"))
            else {
                return error("expected a hostname and a port");
            };
            let hostname = match (tag.as_str(), value.as_ref()) {
                ("Just", Value::String(name)) => name.clone(),
                ("Nothing", Value::Unit) => "*".into(),
                _ => return error("expected Just or Nothing"),
            };
            if *port == 9 {
                return Completion::Done(Ok(Outcome::Failure(Value::variant(
                    "HttpServerUnavailable",
                    Value::String("port 9 is in use".into()),
                ))));
            }
            let Some(callback) = call.callback() else {
                return error("listen came without a request handler");
            };
            eprintln!("memory-http: listening on {hostname}:{port}");
            let port = *port;
            let script = std::thread::spawn(move || run(callback, port));
            done(Value::Handle(HandleToken::new(Server {
                port,
                script: Mutex::new(Some(script)),
            })))
        })
        .one_shot("close", |input, _| {
            let Value::Handle(handle) = input else {
                return error("expected a ServerHandle");
            };
            let Some(server) = handle.get::<Server>() else {
                return error("not a server of this provider");
            };
            if let Some(script) = server.script.lock().unwrap().take() {
                let _ = script.join();
            }
            eprintln!("memory-http: closed {}", server.port);
            done(Value::Unit)
        })
}
