//! `std/websocket::WebSocketClient`. The rules follow the TS host providers:
//!
//! - messages wait in the connection while the `receive` subscription has no
//!   demand, up to the receive buffer; one more fails the connection with
//!   `WebSocketBufferOverflow` and closes it with 1008;
//! - ending the subscription drops the messages that wait;
//! - after `closeConnection`, or once the server closed, messages are dropped
//!   and the subscription ends with the server's close;
//! - a protocol violation fails the connection with "WebSocket transport
//!   failed"; a connection lost without a close ends with 1006, as on Bun.
//!
//! Each connection has a reader thread and a writer thread, which writes
//! every frame in order. Both end once the connection closed.
use crate::frame::{
    native_ws_accept, native_ws_base64, native_ws_close_payload, native_ws_encode,
    native_ws_header, native_ws_read_frames, NativeWsEnd, NativeWsEvent, NativeWsIncoming,
};
use crate::http1::read_head;
use crate::transport::{self, Line, OpenError, Target, Transport};
use crate::url::{native_url_parse, NativeHttpUrl};
use rustls::ClientConfig;
use seseragi_provider_abi::{
    Call, Completion, HandleToken, Outcome, Provider, ProviderError, Registration, Sink, Value,
};
use std::collections::VecDeque;
use std::io::{BufReader, Read, Write};
use std::sync::{mpsc, Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

/// Sends that may wait at once for the peer to take their data.
const PENDING_SENDS: usize = 16;
/// A send waits while more data than this is not written yet.
const BUFFERED_BYTES: usize = 64 * 1024;
/// How long a close waits for the peer to take what is ahead of its frame.
const CLOSE_LIMIT: Duration = Duration::from_secs(5);
/// How long a connection waits for the peer to answer its close frame.
const ANSWER_LIMIT: Duration = Duration::from_secs(if cfg!(test) { 3 } else { 30 });

pub fn websocket_client_provider() -> Provider {
    provider(transport::bundled_roots)
}

pub(crate) fn provider(config: fn() -> Arc<ClientConfig>) -> Provider {
    Provider::new()
        .resource("connect", move |input, call| {
            completion(connect(&input, &call, config))
        })
        .one_shot("protocol", |input, _| {
            completion(
                connection(Some(&input))
                    .map(|connection| Value::String(connection.protocol.clone())),
            )
        })
        .one_shot("send", |input, call| completion(send(&input, &call)))
        .one_shot("closeConnection", |input, _| completion(close(&input)))
        .subscription("receive", receive)
}

enum Refusal {
    /// A tag of `WebSocketError` and its message.
    Failure(&'static str, String),
    /// The input does not have the shape of the Contract.
    Defect(&'static str),
}

impl Refusal {
    fn connection(message: impl Into<String>) -> Self {
        Self::Failure("WebSocketConnectionFailed", message.into())
    }

    fn closed(message: &str) -> Self {
        Self::Failure("WebSocketClosed", message.into())
    }
}

fn completion(result: Result<Value, Refusal>) -> Completion {
    Completion::Done(match result {
        Ok(value) => Ok(Outcome::Success(value)),
        Err(Refusal::Failure(tag, message)) => Ok(Outcome::Failure(Value::variant(
            tag,
            Value::String(message),
        ))),
        Err(Refusal::Defect(message)) => Err(ProviderError::new(message)),
    })
}

#[derive(Clone, Copy, PartialEq)]
enum Ready {
    Open,
    Closing,
    Closed,
}

struct Frame {
    opcode: u8,
    payload: Vec<u8>,
    /// Hear once the frame is written, or cannot be.
    written: Vec<mpsc::Sender<()>>,
}

/// The open `receive` subscription.
struct Receiver {
    sink: Sink,
    demand: u64,
    ended: bool,
}

struct State {
    capacity: usize,
    ready: Ready,
    /// Events the subscription has no demand for yet. It is empty while there
    /// is demand.
    queue: VecDeque<NativeWsEvent>,
    receiver: Option<Receiver>,
    /// No event follows those in `queue`.
    ended: bool,
    failure: Option<(&'static str, String)>,
    sent_close: bool,
    pending_sends: usize,
    /// Message bytes the writer has not written yet.
    buffered: usize,
    /// The writer thread's input, until the connection closed.
    writer: Option<mpsc::Sender<Frame>>,
    line: Arc<Line>,
    /// Dropped once the connection closed, which ends the watch over the
    /// peer's answer.
    unanswered: Option<mpsc::Sender<()>>,
}

impl State {
    /// Passes the subscription what it has demand for, then the end.
    fn flush(&mut self) {
        let Some(receiver) = self.receiver.as_mut().filter(|receiver| !receiver.ended) else {
            return;
        };
        if let Some((tag, message)) = &self.failure {
            receiver.ended = true;
            receiver
                .sink
                .failure(Value::variant(*tag, Value::String(message.clone())));
            return;
        }
        while receiver.demand > 0 {
            let Some(event) = self.queue.pop_front() else {
                break;
            };
            receiver.demand -= 1;
            receiver.sink.next(event_value(event));
        }
        if self.ended && self.queue.is_empty() {
            receiver.ended = true;
            receiver.sink.complete();
        }
    }

    fn fail(&mut self, tag: &'static str, message: String) {
        if self.ended {
            return;
        }
        self.ended = true;
        self.queue.clear();
        self.failure = Some((tag, message));
        self.flush();
    }

    fn emit(&mut self, event: NativeWsEvent) {
        if self.ended {
            return;
        }
        let demanded = self
            .receiver
            .as_ref()
            .is_some_and(|receiver| receiver.demand > 0);
        // The capacity counts messages, so the close always has a place.
        let message = !matches!(event, NativeWsEvent::Closed(..));
        if message && !demanded && self.queue.len() >= self.capacity {
            let message = format!(
                "WebSocket receive buffer exceeded {} messages",
                self.capacity
            );
            self.fail("WebSocketBufferOverflow", message);
            self.close(1008, "receive buffer overflow", None);
            return;
        }
        self.queue.push_back(event);
        self.flush();
    }

    fn write(&self, frame: Frame) {
        // Without a writer the frame is dropped, which its `written` hears.
        if let Some(writer) = &self.writer {
            let _ = writer.send(frame);
        }
    }

    /// Sends a close frame unless one was sent. A peer that reads nothing
    /// would keep the frame waiting, and the threads with it, so the
    /// connection is cut when the frame is not written in time. It is cut as
    /// well when the peer takes the frame but does not answer it.
    fn send_close(&mut self, code: i64, reason: &str, written: Option<mpsc::Sender<()>>) {
        if !std::mem::replace(&mut self.sent_close, true) {
            let (sent, wait) = mpsc::channel();
            let (unanswered, answered) = mpsc::channel::<()>();
            self.unanswered = Some(unanswered);
            let line = self.line.clone();
            let watch = std::thread::Builder::new()
                .name("seseragi-websocket-close".into())
                .spawn(move || {
                    let late = Err(mpsc::RecvTimeoutError::Timeout);
                    if wait.recv_timeout(CLOSE_LIMIT) == late
                        || answered.recv_timeout(ANSWER_LIMIT) == late
                    {
                        line.disconnect();
                    }
                });
            if watch.is_err() {
                self.line.disconnect();
            }
            self.write(Frame {
                opcode: 8,
                payload: native_ws_close_payload(code, reason),
                written: written.into_iter().chain([sent]).collect(),
            });
        }
    }

    /// Starts the closing handshake unless it started already.
    fn close(&mut self, code: i64, reason: &str, written: Option<mpsc::Sender<()>>) {
        if self.ready == Ready::Open {
            self.ready = Ready::Closing;
            self.send_close(code, reason, written);
        }
    }
}

struct Connection {
    protocol: String,
    state: Mutex<State>,
    /// `ready` or `buffered` changed.
    changed: Condvar,
}

impl Connection {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }
}

fn connection(value: Option<&Value>) -> Result<&Arc<Connection>, Refusal> {
    match value {
        Some(Value::Handle(token)) => token.get::<Arc<Connection>>(),
        _ => None,
    }
    .ok_or(Refusal::Defect("expected a ConnectionHandle"))
}

fn event_value(event: NativeWsEvent) -> Value {
    match event {
        NativeWsEvent::Text(text) => Value::variant("TextMessage", Value::String(text)),
        NativeWsEvent::Bytes(bytes) => Value::variant("BytesMessage", Value::Bytes(bytes)),
        NativeWsEvent::Closed(code, reason, clean) => Value::variant(
            "RemoteClosed",
            Value::record([
                ("code", Value::Int(code)),
                ("reason", Value::String(reason)),
                ("wasClean", Value::Bool(clean)),
            ]),
        ),
    }
}

struct Options {
    target: Target,
    protocols: Vec<String>,
    capacity: usize,
}

fn read_options(input: &Value) -> Result<Options, Refusal> {
    let invalid = || Refusal::Defect("expected a ConnectRequest");
    let Some(Value::String(url)) = input.field("url") else {
        return Err(invalid());
    };
    let Some(Value::Array(protocols)) = input.field("protocols") else {
        return Err(invalid());
    };
    let protocols = protocols
        .iter()
        .map(|protocol| match protocol {
            Value::String(protocol) => Ok(protocol.clone()),
            _ => Err(invalid()),
        })
        .collect::<Result<_, _>>()?;
    let capacity = input
        .field("receiveBuffer")
        .and_then(Value::as_int)
        .and_then(|capacity| usize::try_from(capacity).ok())
        .ok_or_else(invalid)?;
    let refused = |message: &str| Refusal::Failure("InvalidWebSocketUrl", message.into());
    let href = match native_url_parse(url) {
        None => return Err(refused("WebSocket URL is invalid")),
        // The URL stays out of the failure: its query can hold a token.
        Some(NativeHttpUrl::WebSocket { fragment: true, .. }) => {
            return Err(Refusal::connection("URL has fragment component"))
        }
        Some(NativeHttpUrl::WebSocket { href, .. }) => href,
        Some(_) => return Err(refused("WebSocket URL must use ws or wss")),
    };
    Ok(Options {
        target: transport::target(&href).ok_or_else(|| refused("WebSocket URL is invalid"))?,
        protocols,
        capacity,
    })
}

fn connect(
    input: &Value,
    call: &Call,
    config: fn() -> Arc<ClientConfig>,
) -> Result<Value, Refusal> {
    let options = read_options(input)?;
    let line = Arc::new(Line::default());
    call.on_cancel({
        let line = line.clone();
        move || line.stop()
    });
    let connected = handshake(&options, &line, config)
        .and_then(|opened| start(opened, options.capacity, &line));
    if connected.is_err() {
        line.disconnect();
    }
    connected.map(|connection| Value::Handle(HandleToken::new(connection)))
}

/// An established connection before its threads start.
struct Opened {
    protocol: String,
    reader: BufReader<Box<dyn Read + Send>>,
    writer: Box<dyn Write + Send>,
}

/// Connects, sends the opening handshake and checks the server's answer.
fn handshake(
    options: &Options,
    line: &Arc<Line>,
    config: fn() -> Arc<ClientConfig>,
) -> Result<Opened, Refusal> {
    let failed = || Refusal::connection("WebSocket handshake failed");
    let target = &options.target;
    let Transport { reader, mut writer } =
        line.open(target, config).map_err(|error| match error {
            // A program may log its failures, so they leave out the names.
            OpenError::CertificateName(_) => Refusal::connection(
                "WebSocket TLS handshake failed: the certificate is not valid for this host",
            ),
            OpenError::Tls(message) => {
                Refusal::connection(format!("WebSocket TLS handshake failed: {message}"))
            }
            _ => failed(),
        })?;
    let mut nonce = [0; 16];
    getrandom::fill(&mut nonce)
        .map_err(|_| Refusal::Defect("cannot create a WebSocket key: entropy is unavailable"))?;
    let key = native_ws_base64(&nonce);
    let mut request = format!(
        "GET {} HTTP/1.1\r\nHost: {}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n",
        target.path, target.authority
    );
    if !options.protocols.is_empty() {
        request.push_str(&format!(
            "Sec-WebSocket-Protocol: {}\r\n",
            options.protocols.join(", ")
        ));
    }
    request.push_str("\r\n");
    writer
        .write_all(request.as_bytes())
        .and_then(|()| writer.flush())
        .map_err(|_| failed())?;
    // The server's first messages may already follow its answer in here.
    let mut reader = BufReader::new(reader);
    let (_, status, headers) = read_head(&mut reader).map_err(|_| failed())?;
    let protocol = accepted(status, &headers, &key, &options.protocols).ok_or_else(failed)?;
    Ok(Opened {
        protocol,
        reader,
        writer,
    })
}

/// The subprotocol of an answer that accepts the handshake, or an empty
/// String.
fn accepted(
    status: u16,
    headers: &[(String, String)],
    key: &str,
    protocols: &[String],
) -> Option<String> {
    let upgrade = native_ws_header(headers, "upgrade");
    let upgraded = status == 101
        && upgrade.len() == 1
        && upgrade[0].eq_ignore_ascii_case("websocket")
        && native_ws_header(headers, "connection").iter().any(|value| {
            value
                .split(',')
                .any(|token| token.trim().eq_ignore_ascii_case("upgrade"))
        })
        && native_ws_header(headers, "sec-websocket-accept") == [native_ws_accept(key)]
        // The client offers no extension.
        && native_ws_header(headers, "sec-websocket-extensions")
            .iter()
            .all(|value| value.is_empty());
    let protocol = match native_ws_header(headers, "sec-websocket-protocol")[..] {
        [] => "",
        [protocol] => protocol,
        _ => return None,
    };
    // WHATWG WebSockets fails a connection whose offer the server ignored.
    let offered = if protocols.is_empty() {
        protocol.is_empty()
    } else {
        protocols.iter().any(|offered| offered == protocol)
    };
    (upgraded && offered).then(|| protocol.to_owned())
}

/// Starts the threads of an established connection.
fn start(opened: Opened, capacity: usize, line: &Arc<Line>) -> Result<Arc<Connection>, Refusal> {
    let (frames, queued) = mpsc::channel();
    let connection = Arc::new(Connection {
        protocol: opened.protocol,
        state: Mutex::new(State {
            capacity,
            ready: Ready::Open,
            queue: VecDeque::new(),
            receiver: None,
            ended: false,
            failure: None,
            sent_close: false,
            pending_sends: 0,
            buffered: 0,
            writer: Some(frames),
            line: line.clone(),
            unanswered: None,
        }),
        changed: Condvar::new(),
    });
    let thread = |name: &str| std::thread::Builder::new().name(name.into());
    let (writer, writing) = (opened.writer, connection.clone());
    let (reader, reading, line) = (opened.reader, connection.clone(), line.clone());
    thread("seseragi-websocket-writer")
        .spawn(move || write(writer, queued, &writing))
        .and_then(|_| {
            thread("seseragi-websocket-reader").spawn(move || read(reader, &reading, &line))
        })
        .map_err(|error| {
            // Lets a writer that started end.
            connection.state().writer = None;
            Refusal::connection(format!("cannot start a WebSocket thread: {error}"))
        })?;
    Ok(connection)
}

fn write(
    mut writer: Box<dyn Write + Send>,
    frames: mpsc::Receiver<Frame>,
    connection: &Connection,
) {
    let mut broken = false;
    for frame in frames {
        if !broken {
            // The key only keeps proxies from reading frames as HTTP; a fixed
            // key still makes a valid frame.
            let mut mask = [0; 4];
            if getrandom::fill(&mut mask).is_err() {
                mask = [0x5A, 0xC3, 0x96, 0x3C];
            }
            broken = writer
                .write_all(&native_ws_encode(frame.opcode, &frame.payload, Some(mask)))
                .and_then(|()| writer.flush())
                .is_err();
        }
        if matches!(frame.opcode, 1 | 2) {
            connection.state().buffered -= frame.payload.len();
            connection.changed.notify_all();
        }
        for written in frame.written {
            let _ = written.send(());
        }
    }
}

/// Reads until the connection ends, then closes it.
fn read(mut reader: BufReader<Box<dyn Read + Send>>, connection: &Connection, line: &Line) {
    let end = native_ws_read_frames(&mut reader, false, |incoming| {
        let mut state = connection.state();
        match incoming {
            // A closing connection delivers no more messages.
            NativeWsIncoming::Message(event) if state.ready == Ready::Open => {
                state.emit(event);
                connection.changed.notify_all();
            }
            NativeWsIncoming::Ping(payload) if !state.sent_close => state.write(Frame {
                opcode: 10,
                payload,
                written: Vec::new(),
            }),
            _ => {}
        }
    });
    // Answers a close with the same close, and a violation with its code.
    let answer = match &end {
        NativeWsEnd::Closed(code, reason) => Some((*code, reason.as_str())),
        NativeWsEnd::Violation(code, reason) => Some((*code, *reason)),
        NativeWsEnd::Lost => None,
    };
    if let Some((code, reason)) = answer {
        let (written, wait) = mpsc::channel();
        connection.state().send_close(code, reason, Some(written));
        let _ = wait.recv_timeout(Duration::from_secs(1));
    }
    line.disconnect();
    let mut state = connection.state();
    state.ready = Ready::Closed;
    state.writer = None;
    state.unanswered = None;
    match end {
        NativeWsEnd::Closed(code, reason) => state.emit(NativeWsEvent::Closed(code, reason, true)),
        NativeWsEnd::Violation(..) => state.fail(
            "WebSocketConnectionFailed",
            "WebSocket transport failed".into(),
        ),
        NativeWsEnd::Lost => state.emit(NativeWsEvent::Closed(1006, String::new(), false)),
    }
    state.ended = true;
    state.flush();
    drop(state);
    connection.changed.notify_all();
}

/// Sends one message; it completes once little enough data waits to be
/// written.
fn send(input: &Value, call: &Call) -> Result<Value, Refusal> {
    let connection = connection(input.field("connection"))?;
    let (opcode, payload) = match input.field("message") {
        Some(Value::Variant { tag, value }) => match (tag.as_str(), value.as_ref()) {
            ("TextMessage", Value::String(text)) => (1, text.clone().into_bytes()),
            ("BytesMessage", Value::Bytes(bytes)) => (2, bytes.clone()),
            _ => return Err(Refusal::Defect("expected a WebSocketMessage")),
        },
        _ => return Err(Refusal::Defect("expected a WebSocketMessage")),
    };
    let mut state = connection.state();
    if state.ready != Ready::Open {
        return Err(Refusal::closed("WebSocket is not open"));
    }
    if state.pending_sends >= PENDING_SENDS {
        return Err(Refusal::Failure(
            "WebSocketSendFailed",
            format!("WebSocket send backpressure queue exceeded {PENDING_SENDS} messages"),
        ));
    }
    state.buffered += payload.len();
    state.write(Frame {
        opcode,
        payload,
        written: Vec::new(),
    });
    if state.buffered <= BUFFERED_BYTES {
        return Ok(Value::Unit);
    }
    state.pending_sends += 1;
    drop(state);
    // A cancelled send closes the connection, as the TS host providers do.
    call.on_cancel({
        let connection = connection.clone();
        move || {
            connection.state().close(1000, "cancelled", None);
            connection.changed.notify_all();
        }
    });
    let mut state = connection
        .changed
        .wait_while(connection.state(), |state| {
            state.ready == Ready::Open && state.buffered > BUFFERED_BYTES
        })
        .unwrap();
    state.pending_sends -= 1;
    if state.ready == Ready::Open {
        Ok(Value::Unit)
    } else {
        Err(Refusal::closed("WebSocket closed while sending"))
    }
}

/// Starts the closing handshake and waits until its frame is written, or
/// until the connection is cut because the peer takes nothing.
fn close(input: &Value) -> Result<Value, Refusal> {
    let connection = connection(input.field("connection"))?;
    let (Some(Value::Int(code)), Some(Value::String(reason))) =
        (input.field("code"), input.field("reason"))
    else {
        return Err(Refusal::Defect("expected a close code and reason"));
    };
    let (written, wait) = mpsc::channel();
    connection.state().close(*code, reason, Some(written));
    connection.changed.notify_all();
    // It ends without a message when the frame is not sent. `CLOSE_LIMIT`
    // bounds the wait.
    let _ = wait.recv();
    Ok(Value::Unit)
}

fn receive(input: Value, sink: Sink) -> Result<Registration, ProviderError> {
    let Ok(connection) = connection(Some(&input)).cloned() else {
        return Err(ProviderError::new("expected a ConnectionHandle"));
    };
    {
        let mut state = connection.state();
        if state.receiver.is_some() {
            return Err(ProviderError::new(
                "WebSocket connection already has an active receiver",
            ));
        }
        state.receiver = Some(Receiver {
            sink,
            demand: 0,
            ended: false,
        });
        state.flush();
    }
    let demanded = connection.clone();
    Ok(Registration::new(
        move |count| {
            let mut state = demanded.state();
            if let Some(receiver) = &mut state.receiver {
                receiver.demand = receiver.demand.saturating_add(count);
            }
            state.flush();
        },
        move || {
            let mut state = connection.state();
            state.receiver = None;
            state.queue.clear();
        },
    ))
}
