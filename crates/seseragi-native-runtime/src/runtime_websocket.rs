// The connections of the built-in `std/websocket/server`, and the routing of
// `std/websocket` to provider crates. The client is a provider crate (spec
// 15.55). The receive queue follows the TS host provider:
//
// - the connection queues events while no `messages` Stream is open, up to
//   the receive buffer; one more fails the connection with
//   `WebSocketBufferOverflow` and closes the socket with 1008;
// - an open `messages` Stream holds the events it has not pulled yet, up to
//   the receive buffer; one more fails that Stream, and closing the Stream
//   drops what it held;
// - after `closeConnection`, or once the client closed, messages are dropped
//   and the Stream ends with the close;
// - a connection lost without a close ends with 1006; one whose client broke
//   the protocol or sent too large a message fails.
//
// Each connection has a reader thread, which applies frames to the shared
// state, and a writer thread, which writes every frame in order. Threads hold
// no V values.

const NATIVE_WS_CONNECTION: &str = "std/websocket::WebSocketConnection";
const NATIVE_WS_CLOSE: &str = "std/websocket::WebSocketClose";
// Unacknowledged sends a connection takes, as the TS host provider.
const NATIVE_WS_PENDING_SENDS: usize = 16;

#[derive(Clone, Copy)]
pub enum NativeWebSocketOperation {
    // Captures: the connection id and the subscription id.
    Next,
    // Captures: the opcode, the payload (String or Bytes) and the connection.
    Send,
    // Captures: the code, the reason and the connection.
    Close,
    // Captures: the server and its handler. A dispatcher waits for the next
    // connection; the scheduler starts its handler Fiber.
    ServerAccept,
    // Captures: the server. Waits for its handler Fibers to end.
    ServerDrained,
}

#[derive(Clone)]
struct NativeWsFailure(&'static str, String);

fn native_ws_overflow(capacity: usize) -> NativeWsFailure {
    NativeWsFailure(
        "std/websocket::WebSocketBufferOverflow",
        format!("WebSocket receive buffer exceeded {capacity} messages"),
    )
}

fn native_ws_failure_value(failure: &NativeWsFailure) -> V {
    V::adt(failure.0, V::text(&failure.1))
}

fn native_ws_failure(tag: &'static str, message: &str) -> NativeExit {
    NativeExit::failure(native_ws_failure_value(&NativeWsFailure(
        tag,
        message.into(),
    )))
}

fn native_ws_event_value(event: NativeWsEvent) -> V {
    match event {
        NativeWsEvent::Text(text) => V::adt("std/websocket::TextMessage", V::text(&text)),
        NativeWsEvent::Bytes(bytes) => {
            V::adt("std/websocket::BytesMessage", V::Bytes(Shared::new(bytes)))
        }
        NativeWsEvent::Closed(code, reason, clean) => V::adt(
            "std/websocket::RemoteClosed",
            V::adt(
                NATIVE_WS_CLOSE,
                native_http_record(vec![
                    ("code", V::Int(code)),
                    ("reason", V::text(&reason)),
                    ("wasClean", V::Bool(clean)),
                ]),
            ),
        ),
    }
}

// An open `messages` Stream: the events it holds, how it ended, and whether
// a pull waits for the next event. The event that answers a waiting pull
// stays first in the queue until the pull takes it, and does not count
// against the receive buffer.
struct NativeWsSubscription {
    id: i64,
    queue: std::collections::VecDeque<NativeWsEvent>,
    // Some(None) once complete, Some(Some(failure)) once failed.
    terminal: Option<Option<NativeWsFailure>>,
    demand: bool,
    answered: bool,
}

// The capacity of a receive buffer counts messages, so the close, which is the
// last event, always has a place.
fn native_ws_overflows(event: &NativeWsEvent, held: usize, capacity: usize) -> bool {
    !matches!(event, NativeWsEvent::Closed(..)) && held >= capacity
}

impl NativeWsSubscription {
    fn next(&mut self, event: NativeWsEvent, capacity: usize) {
        if self.terminal.is_some() {
            return;
        }
        if self.demand {
            self.demand = false;
            self.answered = true;
        } else if native_ws_overflows(
            &event,
            self.queue.len() - usize::from(self.answered),
            capacity,
        ) {
            self.terminate(Some(native_ws_overflow(capacity)));
            return;
        }
        self.queue.push_back(event);
    }

    fn take(&mut self) -> Option<NativeWsEvent> {
        self.answered = false;
        self.queue.pop_front()
    }

    fn terminate(&mut self, failure: Option<NativeWsFailure>) {
        if self.terminal.is_some() {
            return;
        }
        self.demand = false;
        if failure.is_some() {
            self.queue.clear();
            self.answered = false;
        }
        self.terminal = Some(failure);
    }
}

struct NativeWsShared {
    capacity: usize,
    // Events that arrived while no Stream was open.
    queue: std::collections::VecDeque<NativeWsEvent>,
    failure: Option<NativeWsFailure>,
    terminal: bool,
    observer: Option<NativeWsSubscription>,
    subscriptions: i64,
    // What the reader saw, applied when the program waits, as a host
    // socket delivers its events between event loop turns.
    inbox: std::collections::VecDeque<NativeWsArrival>,
    // The socket's readyState as the program sees it: 1 open, 2 closing,
    // 3 closed.
    ready: u8,
    // The close frame that went to the writer: its code and reason.
    sent_close: Option<(i64, String)>,
    // `closeConnection` was called.
    closed: bool,
    pending_sends: usize,
    // Data bytes handed to the writer and not written yet.
    buffered: usize,
}

enum NativeWsArrival {
    Message(NativeWsEvent),
    Closed(i64, String, bool),
    // The client broke the protocol or sent too large a message.
    Broken,
}

impl NativeWsShared {
    fn new(capacity: usize) -> Self {
        Self {
            capacity,
            queue: Default::default(),
            failure: None,
            terminal: false,
            observer: None,
            subscriptions: 0,
            inbox: Default::default(),
            ready: 1,
            sent_close: None,
            closed: false,
            pending_sends: 0,
            buffered: 0,
        }
    }

    // Applies what arrived since the program last waited.
    fn deliver(&mut self, writer: &NativeWsWriter) {
        while let Some(arrival) = self.inbox.pop_front() {
            match arrival {
                NativeWsArrival::Message(event) => {
                    if self.message(event) {
                        native_ws_close_socket(self, writer, 1008, "receive buffer overflow", None);
                    }
                }
                NativeWsArrival::Closed(code, reason, clean) => {
                    self.remote_closed(code, reason, clean)
                }
                NativeWsArrival::Broken => {
                    self.ready = 3;
                    self.fail(NativeWsFailure(
                        "std/websocket::WebSocketConnectionFailed",
                        "WebSocket transport failed".into(),
                    ));
                }
            }
        }
    }

    // Whether the event overflowed the connection's queue, which then fails
    // and must close the socket.
    fn emit(&mut self, event: NativeWsEvent) -> bool {
        if let Some(observer) = &mut self.observer {
            let had_failure = matches!(observer.terminal, Some(Some(_)));
            observer.next(event, self.capacity);
            if !had_failure {
                if let Some(Some(failure)) = observer.terminal.clone() {
                    self.fail(failure);
                    return true;
                }
            }
            return false;
        }
        if native_ws_overflows(&event, self.queue.len(), self.capacity) {
            self.fail(native_ws_overflow(self.capacity));
            return true;
        }
        self.queue.push_back(event);
        false
    }

    fn fail(&mut self, failure: NativeWsFailure) {
        if self.terminal {
            return;
        }
        self.terminal = true;
        self.queue.clear();
        if let Some(observer) = &mut self.observer {
            observer.terminate(Some(failure.clone()));
        }
        self.failure = Some(failure);
    }

    fn message(&mut self, event: NativeWsEvent) -> bool {
        // A socket that is closing delivers no more messages.
        if self.terminal || self.ready != 1 {
            return false;
        }
        self.emit(event)
    }

    fn remote_closed(&mut self, code: i64, reason: String, clean: bool) {
        self.ready = 3;
        if self.terminal {
            return;
        }
        self.emit(NativeWsEvent::Closed(code, reason, clean));
        self.terminal = true;
        if let Some(observer) = &mut self.observer {
            observer.terminate(None);
        }
    }

    fn attach_observer(&mut self) -> i64 {
        self.subscriptions += 1;
        let mut observer = NativeWsSubscription {
            id: self.subscriptions,
            queue: Default::default(),
            terminal: None,
            demand: false,
            answered: false,
        };
        if let Some(failure) = &self.failure {
            observer.terminate(Some(failure.clone()));
        } else {
            // Events already accepted by the connection or a prior Stream stay
            // queued without re-checking capacity (a cancelled pull may have
            // returned one `answered` event above `capacity`).
            observer.queue = self.queue.drain(..).collect();
            if self.terminal {
                observer.terminate(None);
            }
        }
        let subscription = observer.id;
        self.observer = Some(observer);
        subscription
    }

    fn detach_observer(&mut self, subscription: i64) {
        if !self
            .observer
            .as_ref()
            .is_some_and(|observer| observer.id == subscription)
        {
            return;
        }
        if let Some(observer) = self.observer.take() {
            if self.failure.is_none() {
                if let Some(Some(failure)) = observer.terminal {
                    self.fail(failure);
                } else {
                    // Preserve events that arrived before this Stream closed
                    // so the next `messages` Stream receives them in order.
                    let mut remaining = observer.queue;
                    remaining.extend(self.queue.drain(..));
                    self.queue = remaining;
                    if matches!(observer.terminal, Some(None)) {
                        self.terminal = true;
                    }
                }
            }
        }
    }
}

type NativeWsState = std::sync::Arc<std::sync::Mutex<NativeWsShared>>;

fn native_ws_lock(state: &NativeWsState) -> std::sync::MutexGuard<'_, NativeWsShared> {
    state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

struct NativeWsFrame {
    opcode: u8,
    payload: Vec<u8>,
    // Whether the payload counts as buffered data.
    data: bool,
    written: Option<std::sync::mpsc::Sender<bool>>,
}

type NativeWsWriter = std::sync::mpsc::Sender<NativeWsFrame>;

// Sends a close frame unless one was sent. `written` hears once it is
// written.
fn native_ws_send_close(
    shared: &mut NativeWsShared,
    writer: &NativeWsWriter,
    code: i64,
    reason: &str,
    written: Option<std::sync::mpsc::Sender<bool>>,
) {
    if shared.sent_close.is_some() {
        if let Some(written) = written {
            let _ = written.send(true);
        }
        return;
    }
    shared.sent_close = Some((code, reason.to_owned()));
    let _ = writer.send(NativeWsFrame {
        opcode: 8,
        payload: native_ws_close_payload(code, reason),
        data: false,
        written,
    });
}

// Starts the closing handshake unless it started already, as the host
// socket's `close` does.
fn native_ws_close_socket(
    shared: &mut NativeWsShared,
    writer: &NativeWsWriter,
    code: i64,
    reason: &str,
    written: Option<std::sync::mpsc::Sender<bool>>,
) {
    if shared.ready != 1 {
        if let Some(written) = written {
            let _ = written.send(true);
        }
        return;
    }
    shared.ready = 2;
    native_ws_send_close(shared, writer, code, reason, written);
}

fn native_ws_write(
    mut writer: Box<dyn std::io::Write + Send>,
    frames: std::sync::mpsc::Receiver<NativeWsFrame>,
    state: NativeWsState,
    runtime: std::thread::Thread,
) {
    let mut broken = false;
    for frame in frames {
        if !broken {
            let bytes = native_ws_encode(frame.opcode, &frame.payload, None);
            broken = writer
                .write_all(&bytes)
                .and_then(|()| writer.flush())
                .is_err();
        }
        if frame.data {
            let mut shared = native_ws_lock(&state);
            shared.buffered = shared.buffered.saturating_sub(frame.payload.len());
        }
        if let Some(written) = frame.written {
            let _ = written.send(!broken);
        }
        runtime.unpark();
    }
}

// Waits a moment for a close frame to reach the socket before closing it.
fn native_ws_await_written(written: std::sync::mpsc::Receiver<bool>) {
    let _ = written.recv_timeout(std::time::Duration::from_secs(1));
}

fn native_ws_read(
    mut reader: std::io::BufReader<Box<dyn std::io::Read + Send>>,
    state: NativeWsState,
    writer: NativeWsWriter,
    shutdown: std::sync::Arc<dyn NativeHttpShutdown>,
    runtime: std::thread::Thread,
) {
    let end = native_ws_read_frames(&mut reader, true, |incoming| match incoming {
        NativeWsIncoming::Message(event) => {
            native_ws_lock(&state)
                .inbox
                .push_back(NativeWsArrival::Message(event));
            runtime.unpark();
        }
        NativeWsIncoming::Ping(payload) => {
            if native_ws_lock(&state).sent_close.is_none() {
                let _ = writer.send(NativeWsFrame {
                    opcode: 10,
                    payload,
                    data: false,
                    written: None,
                });
            }
        }
    });
    let arrival = match end {
        NativeWsEnd::Closed(code, reason) => {
            // Answer a close the peer started with the same close. A server
            // reports the close it started, as the TS target's Bun host.
            let (written, wait) = std::sync::mpsc::channel();
            let reported = {
                let mut shared = native_ws_lock(&state);
                let reported = shared.sent_close.clone().unwrap_or((code, reason.clone()));
                native_ws_send_close(
                    &mut shared,
                    &writer,
                    code,
                    if code == 1005 { "" } else { &reason },
                    Some(written),
                );
                reported
            };
            native_ws_await_written(wait);
            NativeWsArrival::Closed(reported.0, reported.1, true)
        }
        NativeWsEnd::Violation(code, reason) => {
            let (written, wait) = std::sync::mpsc::channel();
            native_ws_send_close(
                &mut native_ws_lock(&state),
                &writer,
                code,
                reason,
                Some(written),
            );
            native_ws_await_written(wait);
            NativeWsArrival::Broken
        }
        NativeWsEnd::Lost => NativeWsArrival::Closed(1006, String::new(), false),
    };
    let broken = matches!(arrival, NativeWsArrival::Broken);
    native_ws_lock(&state).inbox.push_back(arrival);
    runtime.unpark();
    if broken {
        // Closing a socket with unread data resets it, and the client may then
        // lose the close frame. So the rest is read for a moment.
        let limit = shutdown.clone();
        let started = std::thread::Builder::new()
            .name("seseragi-websocket-close".into())
            .spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(1));
                let _ = limit.shutdown_both();
            });
        if started.is_ok() {
            let _ = std::io::copy(&mut reader, &mut std::io::sink());
        }
    }
    let _ = shutdown.shutdown_both();
}

struct NativeWsConnection {
    state: NativeWsState,
    writer: NativeWsWriter,
    // The connection closed and let its writer go.
    retired: bool,
}

thread_local! {
    static NATIVE_WS_CONNECTIONS: RefCell<(i64, BTreeMap<i64, NativeWsConnection>)> =
        const { RefCell::new((0, BTreeMap::new())) };
}

fn native_ws_with<T>(connection: &V, action: impl FnOnce(&NativeWsConnection) -> T) -> T {
    let id = native_http_int(&native_http_inner(connection, NATIVE_WS_CONNECTION).field("id"));
    NATIVE_WS_CONNECTIONS.with(|connections| {
        let connections = connections.borrow();
        action(
            connections
                .1
                .get(&id)
                .expect("Rust ABI: unknown WebSocket connection"),
        )
    })
}

fn native_ws_by_id<T>(id: i64, action: impl FnOnce(&NativeWsConnection) -> T) -> T {
    NATIVE_WS_CONNECTIONS.with(|connections| {
        let connections = connections.borrow();
        action(
            connections
                .1
                .get(&id)
                .expect("Rust ABI: unknown WebSocket connection"),
        )
    })
}

// A connection the handshake established. A link the program never takes,
// as when its connect was cancelled, closes its socket.
struct NativeWsLink {
    state: NativeWsState,
    writer: NativeWsWriter,
    protocol: String,
    shutdown: Option<std::sync::Arc<dyn NativeHttpShutdown>>,
}

impl Drop for NativeWsLink {
    fn drop(&mut self) {
        if let Some(shutdown) = self.shutdown.take() {
            let _ = shutdown.shutdown_both();
        }
    }
}

// Starts the reader and writer of an established connection.
fn native_ws_start(
    reader: std::io::BufReader<Box<dyn std::io::Read + Send>>,
    writer: Box<dyn std::io::Write + Send>,
    shutdown: std::sync::Arc<dyn NativeHttpShutdown>,
    capacity: usize,
    protocol: String,
    runtime: &std::thread::Thread,
) -> Result<NativeWsLink, String> {
    let state = std::sync::Arc::new(std::sync::Mutex::new(NativeWsShared::new(capacity)));
    let (frames, queued) = std::sync::mpsc::channel();
    let (writer_state, writer_runtime) = (state.clone(), runtime.clone());
    std::thread::Builder::new()
        .name("seseragi-websocket-writer".into())
        .spawn(move || native_ws_write(writer, queued, writer_state, writer_runtime))
        .map_err(|error| format!("cannot start WebSocket writer: {error}"))?;
    let (reader_state, reader_frames, reader_runtime, reader_shutdown) = (
        state.clone(),
        frames.clone(),
        runtime.clone(),
        shutdown.clone(),
    );
    std::thread::Builder::new()
        .name("seseragi-websocket-reader".into())
        .spawn(move || {
            native_ws_read(
                reader,
                reader_state,
                reader_frames,
                reader_shutdown,
                reader_runtime,
            )
        })
        .map_err(|error| format!("cannot start WebSocket reader: {error}"))?;
    Ok(NativeWsLink {
        state,
        writer: frames,
        protocol,
        shutdown: Some(shutdown),
    })
}

pub struct NativeWebSocketWait(NativeWsWaiting);

enum NativeWsWaiting {
    Next(i64, i64),
    // A send waits while more than this much data is buffered, as the TS
    // host provider waits on `bufferedAmount`.
    Send(i64),
    Close(std::sync::mpsc::Receiver<bool>),
    ServerAccept(i64, V),
    ServerDrained(i64),
}

const NATIVE_WS_BUFFERED_BYTES: usize = 64 * 1024;

// Applies what every connection received since the program last waited.
// A closed connection writes nothing more, so its writer thread may end once
// it wrote what it has.
fn native_ws_deliver_all() {
    NATIVE_WS_CONNECTIONS.with(|connections| {
        for connection in connections.borrow_mut().1.values_mut() {
            if connection.retired {
                continue;
            }
            let mut shared = native_ws_lock(&connection.state);
            shared.deliver(&connection.writer);
            if shared.ready == 3 {
                drop(shared);
                connection.writer = std::sync::mpsc::channel().0;
                connection.retired = true;
            }
        }
    });
}

fn native_ws_connection_value(mut link: NativeWsLink) -> V {
    link.shutdown = None;
    let id = NATIVE_WS_CONNECTIONS.with(|connections| {
        let mut connections = connections.borrow_mut();
        connections.0 += 1;
        let id = connections.0;
        connections.1.insert(
            id,
            NativeWsConnection {
                state: link.state.clone(),
                writer: link.writer.clone(),
                retired: false,
            },
        );
        id
    });
    V::adt(
        NATIVE_WS_CONNECTION,
        native_http_record(vec![
            ("id", V::Int(id)),
            ("protocol", V::text(&link.protocol)),
        ]),
    )
}

// The next event of a subscription, or None while it waits.
fn native_ws_next(id: i64, subscription: i64, wait: bool) -> Option<NativeOutcome> {
    native_ws_by_id(id, |connection| {
        let mut shared = native_ws_lock(&connection.state);
        let Some(observer) = shared
            .observer
            .as_mut()
            .filter(|observer| observer.id == subscription)
        else {
            return Some(Ok(stream_done()));
        };
        if let Some(event) = observer.take() {
            return Some(Ok(stream_item(native_ws_event_value(event))));
        }
        match &observer.terminal {
            Some(None) => Some(Ok(stream_done())),
            Some(Some(failure)) => Some(Err(NativeExit::failure(native_ws_failure_value(failure)))),
            None => {
                if wait {
                    observer.demand = true;
                }
                None
            }
        }
    })
}

fn native_ws_send(captures: &[V]) -> Result<NativeWebSocketWait, NativeOutcome> {
    let opcode = native_http_int(&captures[0]) as u8;
    let payload = match &captures[1] {
        V::Bytes(bytes) => bytes.get().clone(),
        text => native_text(text).as_bytes().to_vec(),
    };
    let id = native_http_int(&native_http_inner(&captures[2], NATIVE_WS_CONNECTION).field("id"));
    native_ws_by_id(id, |connection| {
        let mut shared = native_ws_lock(&connection.state);
        if shared.closed || shared.ready != 1 {
            return Err(Err(native_ws_failure(
                "std/websocket::WebSocketClosed",
                "WebSocket is closed",
            )));
        }
        if shared.pending_sends >= NATIVE_WS_PENDING_SENDS {
            return Err(Err(native_ws_failure(
                "std/websocket::WebSocketSendFailed",
                "WebSocket send backpressure queue exceeded 16 messages",
            )));
        }
        shared.buffered += payload.len();
        let _ = connection.writer.send(NativeWsFrame {
            opcode,
            payload,
            data: true,
            written: None,
        });
        if shared.buffered <= NATIVE_WS_BUFFERED_BYTES {
            return Err(Ok(V::Unit));
        }
        shared.pending_sends += 1;
        Ok(NativeWebSocketWait(NativeWsWaiting::Send(id)))
    })
}

fn native_ws_close(captures: &[V]) -> Result<NativeWebSocketWait, NativeOutcome> {
    let code = native_http_int(&captures[0]);
    let reason = native_text(&captures[1]).to_owned();
    native_ws_with(&captures[2], |connection| {
        let mut shared = native_ws_lock(&connection.state);
        if shared.closed {
            return Err(Ok(V::Unit));
        }
        if !(code == 1000 || (3000..=4999).contains(&code)) || reason.len() > 123 {
            return Err(Err(NativeExit::defects(vec![
                "WebSocket close code or reason is invalid".into(),
            ])));
        }
        shared.closed = true;
        let (written, wait) = std::sync::mpsc::channel();
        native_ws_close_socket(
            &mut shared,
            &connection.writer,
            code,
            &reason,
            Some(written),
        );
        Ok(NativeWebSocketWait(NativeWsWaiting::Close(wait)))
    })
}

impl NativeWebSocketWait {
    // Starts an operation: its outcome when it needs no wait.
    fn start(operation: NativeWebSocketOperation, captures: Vec<V>) -> Result<Self, NativeOutcome> {
        match operation {
            NativeWebSocketOperation::Next => {
                let (id, subscription) =
                    (native_http_int(&captures[0]), native_http_int(&captures[1]));
                match native_ws_next(id, subscription, true) {
                    Some(outcome) => Err(outcome),
                    None => Ok(Self(NativeWsWaiting::Next(id, subscription))),
                }
            }
            NativeWebSocketOperation::Send => native_ws_send(&captures),
            NativeWebSocketOperation::Close => native_ws_close(&captures),
            NativeWebSocketOperation::ServerAccept => Ok(Self(NativeWsWaiting::ServerAccept(
                native_http_int(&captures[0]),
                captures[1].clone(),
            ))),
            NativeWebSocketOperation::ServerDrained => {
                let server = native_http_int(&captures[0]);
                if native_ws_server_drained(server) {
                    Err(Ok(V::Unit))
                } else {
                    Ok(Self(NativeWsWaiting::ServerDrained(server)))
                }
            }
        }
    }

    // The server and handler of a dispatcher waiting for a connection.
    fn accept_target(&self) -> Option<(i64, V)> {
        match &self.0 {
            NativeWsWaiting::ServerAccept(server, handler) => Some((*server, handler.clone())),
            _ => None,
        }
    }

    fn poll(&mut self) -> Option<NativeOutcome> {
        match &self.0 {
            NativeWsWaiting::Next(id, subscription) => native_ws_next(*id, *subscription, false),
            NativeWsWaiting::Send(id) => native_ws_by_id(*id, |connection| {
                let mut shared = native_ws_lock(&connection.state);
                let outcome = if shared.ready > 1 {
                    Err(native_ws_failure(
                        "std/websocket::WebSocketClosed",
                        "WebSocket closed while sending",
                    ))
                } else if shared.buffered <= NATIVE_WS_BUFFERED_BYTES {
                    Ok(V::Unit)
                } else {
                    return None;
                };
                shared.pending_sends = shared.pending_sends.saturating_sub(1);
                Some(outcome)
            }),
            NativeWsWaiting::Close(written) => match written.try_recv() {
                Err(std::sync::mpsc::TryRecvError::Empty) => None,
                _ => Some(Ok(V::Unit)),
            },
            // The scheduler answers an accepting dispatcher.
            NativeWsWaiting::ServerAccept(..) => None,
            NativeWsWaiting::ServerDrained(server) => {
                native_ws_server_drained(*server).then_some(Ok(V::Unit))
            }
        }
    }

    fn cancel(self) {
        match self.0 {
            NativeWsWaiting::Next(id, subscription) => native_ws_by_id(id, |connection| {
                if let Some(observer) = native_ws_lock(&connection.state)
                    .observer
                    .as_mut()
                    .filter(|observer| observer.id == subscription)
                {
                    observer.demand = false;
                }
            }),
            // A cancelled send closes the socket, as the TS host provider.
            NativeWsWaiting::Send(id) => native_ws_by_id(id, |connection| {
                let mut shared = native_ws_lock(&connection.state);
                shared.pending_sends = shared.pending_sends.saturating_sub(1);
                native_ws_close_socket(&mut shared, &connection.writer, 1000, "cancelled", None);
            }),
            NativeWsWaiting::Close(_)
            | NativeWsWaiting::ServerAccept(..)
            | NativeWsWaiting::ServerDrained(_) => {}
        }
    }
}

fn native_ws_subscribe(connection: &V) -> NativeOutcome {
    let id = native_http_int(&native_http_inner(connection, NATIVE_WS_CONNECTION).field("id"));
    let subscription = native_ws_by_id(id, |connection| {
        let mut guard = native_ws_lock(&connection.state);
        let shared = &mut *guard;
        if shared.observer.is_some() {
            return Err(NativeExit::defects(vec![
                "WebSocket connection already has an active receiver".into(),
            ]));
        }
        Ok(shared.attach_observer())
    })?;
    let captures = vec![V::Int(id), V::Int(subscription)];
    Ok(stream_cursor(
        V::fun(captures.clone(), |c, _| {
            V::effect(
                Instruction::WebSocket(NativeWebSocketOperation::Next),
                c.to_vec(),
            )
        }),
        V::fun(captures, |c, _| {
            V::leaf(c.to_vec(), |c, _| {
                let (id, subscription) = (native_http_int(&c[0]), native_http_int(&c[1]));
                native_ws_by_id(id, |connection| {
                    let mut shared = native_ws_lock(&connection.state);
                    shared.detach_observer(subscription);
                });
                Ok(V::Unit)
            })
        }),
    ))
}

// The std/websocket::WebSocketClient provider (spec 15.58), the toolchain's or
// a package's. Its connections carry their own tag, so the functions that take
// a connection route by the connection, and a server's connections stay on
// the built-in host.
const NATIVE_WS_EXTERNAL_CONNECTION: &str = "std/websocket::ExternalWebSocketConnection";
// A connection an external std/websocket/server::WebSocketServer provider
// accepted; its functions go to that provider (spec 15.59).
const NATIVE_WS_EXTERNAL_SERVER_CONNECTION: &str =
    "std/websocket::ExternalServerWebSocketConnection";

thread_local! {
    static NATIVE_EXTERNAL_WEBSOCKET: std::cell::Cell<Option<NativeExternalStart>> = const { std::cell::Cell::new(None) };
}
thread_local! {
    static NATIVE_EXTERNAL_WEBSOCKET_SERVER: std::cell::Cell<Option<NativeExternalStart>> = const { std::cell::Cell::new(None) };
}

/// Runs an external WebSocket server provider's `listen` and `closeServer`
/// and its accepted connections' functions. It gets `listen` with the
/// options, answered with the server's number from
/// [`native_websocket_server_external_open`]; `closeServer` with that
/// number; and, for a connection, the same names and arguments as
/// [`native_use_external_websocket`].
pub fn native_use_external_websocket_server(start: NativeExternalStart) {
    NATIVE_EXTERNAL_WEBSOCKET_SERVER.set(Some(start));
}

/// A connection an external server provider accepted: the provider glue's
/// number for its handle and its subprotocol.
pub fn native_websocket_server_external_connection(id: i64, protocol: &str) -> V {
    V::adt(
        NATIVE_WS_EXTERNAL_SERVER_CONNECTION,
        native_http_record(vec![("id", V::Int(id)), ("protocol", V::text(protocol))]),
    )
}

// The record of an external connection, a client's or a server's.
fn native_ws_external_record(connection: &V) -> &V {
    if connection.tagged(NATIVE_WS_EXTERNAL_SERVER_CONNECTION) {
        native_http_inner(connection, NATIVE_WS_EXTERNAL_SERVER_CONNECTION)
    } else {
        native_http_inner(connection, NATIVE_WS_EXTERNAL_CONNECTION)
    }
}

/// Runs `connect` through an external provider's start function. It gets
/// a name and its arguments: `connect` and the options; for a connection
/// the start opened, the name, the connection, and `send`'s opcode (1 for
/// text, 2 for bytes) and payload, `closeConnection`'s code and reason,
/// `subscribe`'s nothing, or `receive`'s and `unsubscribe`'s subscription
/// number.
pub fn native_use_external_websocket(start: NativeExternalStart) {
    NATIVE_EXTERNAL_WEBSOCKET.set(Some(start));
}

fn native_ws_external(connection: &V) -> Option<NativeExternalStart> {
    if connection.tagged(NATIVE_WS_EXTERNAL_CONNECTION) {
        NATIVE_EXTERNAL_WEBSOCKET.get()
    } else if connection.tagged(NATIVE_WS_EXTERNAL_SERVER_CONNECTION) {
        NATIVE_EXTERNAL_WEBSOCKET_SERVER.get()
    } else {
        None
    }
}

/// A connection an external provider opened: the provider glue's number for
/// its handle and the subprotocol the provider selected.
pub fn native_websocket_external_connection(id: i64, protocol: &str) -> V {
    V::adt(
        NATIVE_WS_EXTERNAL_CONNECTION,
        native_http_record(vec![("id", V::Int(id)), ("protocol", V::text(protocol))]),
    )
}

/// The provider glue's number of an external connection.
pub fn native_websocket_external_id(connection: &V) -> i64 {
    native_http_int(&native_ws_external_record(connection).field("id"))
}

/// The connect options as the provider receives them: the URL, the
/// subprotocols, and the receive buffer. Options the built-in host rejects
/// before connecting are a defect here too.
pub fn native_websocket_connect_options(
    options: &V,
) -> Result<(String, Vec<String>, i64), NativeExit> {
    let url = native_text(&options.field("url")).to_owned();
    let protocols: Vec<String> = native_sse_list(&options.field("protocols"))
        .iter()
        .map(|protocol| native_text(protocol).to_owned())
        .collect();
    let capacity = native_http_int(native_http_inner(
        &options.field("receiveBuffer"),
        "std/stream::BufferCapacity",
    ));
    let unique: std::collections::BTreeSet<_> = protocols.iter().collect();
    if protocols.iter().any(|protocol| !native_ws_token(protocol))
        || unique.len() != protocols.len()
        || capacity <= 0
    {
        return Err(NativeExit::defects(vec![
            "WebSocket connect options are invalid".into(),
        ]));
    }
    Ok((url, protocols, capacity))
}

/// Whether `closeConnection` accepts the code and reason; the built-in host
/// makes others a defect.
pub fn native_websocket_close_is_valid(code: i64, reason: &str) -> bool {
    (code == 1000 || (3000..=4999).contains(&code)) && reason.len() <= 123
}

/// An event of an external subscription.
pub enum NativeWebSocketEvent {
    Text(String),
    Bytes(Vec<u8>),
    /// The remote close: its code, reason, and whether it was clean.
    Closed(i64, String, bool),
}

/// The Stream step of an event, or the end of the Stream.
pub fn native_websocket_step(event: Option<NativeWebSocketEvent>) -> V {
    match event {
        None => stream_done(),
        Some(NativeWebSocketEvent::Text(text)) => {
            stream_item(native_ws_event_value(NativeWsEvent::Text(text)))
        }
        Some(NativeWebSocketEvent::Bytes(bytes)) => {
            stream_item(native_ws_event_value(NativeWsEvent::Bytes(bytes)))
        }
        Some(NativeWebSocketEvent::Closed(code, reason, clean)) => stream_item(
            native_ws_event_value(NativeWsEvent::Closed(code, reason, clean)),
        ),
    }
}

/// The `WebSocketError` with a constructor's name, if the public type has
/// it.
pub fn native_websocket_error(tag: &str, message: &str) -> Option<V> {
    let tag = match tag {
        "InvalidWebSocketUrl" => "std/websocket::InvalidWebSocketUrl",
        "WebSocketConnectionFailed" => "std/websocket::WebSocketConnectionFailed",
        "WebSocketProtocolMismatch" => "std/websocket::WebSocketProtocolMismatch",
        "WebSocketSendFailed" => "std/websocket::WebSocketSendFailed",
        "WebSocketBufferOverflow" => "std/websocket::WebSocketBufferOverflow",
        "WebSocketClosed" => "std/websocket::WebSocketClosed",
        _ => return None,
    };
    Some(native_ws_failure_value(&NativeWsFailure(
        tag,
        message.into(),
    )))
}

/// The failure of a receive buffer that one more event overflowed.
pub fn native_websocket_overflow(capacity: usize) -> V {
    native_ws_failure_value(&native_ws_overflow(capacity))
}

/// The Stream cursor of the subscription the provider glue keeps under
/// `subscription`.
pub fn native_websocket_external_cursor(connection: V, subscription: i64) -> V {
    let captures = vec![connection, V::Int(subscription)];
    stream_cursor(
        V::fun(captures.clone(), |c, _| {
            native_ws_external_call("receive", c)
        }),
        V::fun(captures, |c, _| native_ws_external_call("unsubscribe", c)),
    )
}

fn native_ws_external_call(name: &str, captures: &[V]) -> V {
    let start = native_ws_external(&captures[0])
        .expect("Rust ABI: an external WebSocket connection without its provider");
    let mut arguments = vec![V::text(name)];
    arguments.extend(captures.iter().cloned());
    native_external_effect(start, arguments)
}

pub fn native_websocket_operation(name: &str, arguments: Vec<V>) -> V {
    let a = &arguments;
    // The connection closes with 1000 when its scope ends.
    if name == "std/websocket::connect" {
        // A defect lets the program close its scopes; a panic would not.
        let Some(start) = NATIVE_EXTERNAL_WEBSOCKET.get() else {
            return V::leaf(vec![], |_, _| {
                Err(NativeExit::defects(vec![
                    "Rust ABI: no provider serves std/websocket::WebSocketClient".into(),
                ]))
            });
        };
        return V::effect(
            Instruction::AcquireRelease,
            vec![
                native_external_effect(start, vec![V::text("connect"), a[0].clone()]),
                V::fun(vec![], |_, connection| {
                    native_ws_external_call(
                        "closeConnection",
                        &[connection, V::Int(1000), V::text("")],
                    )
                }),
            ],
        );
    }
    // The functions that take an external provider's connection.
    match name {
        // The subscription is a resource of the Stream's scope, so a pull
        // that is cancelled or fails still unsubscribes.
        "std/websocket::messages" if native_ws_external(&a[0]).is_some() => {
            return V::fun(vec![a[0].clone()], |c, _| {
                V::effect(
                    Instruction::AcquireRelease,
                    vec![
                        native_ws_external_call("subscribe", &c[..1]),
                        V::fun(vec![], |_, cursor| stream_close(&cursor)),
                    ],
                )
            });
        }
        "std/websocket::sendText" | "std/websocket::sendBytes"
            if native_ws_external(&a[1]).is_some() =>
        {
            let opcode = if name == "std/websocket::sendText" {
                1
            } else {
                2
            };
            return native_ws_external_call("send", &[a[1].clone(), V::Int(opcode), a[0].clone()]);
        }
        "std/websocket::closeConnection" if native_ws_external(&a[2]).is_some() => {
            return native_ws_external_call(
                "closeConnection",
                &[a[2].clone(), a[0].clone(), a[1].clone()],
            );
        }
        "std/websocket::selectedProtocol" if native_ws_external(&a[0]).is_some() => {
            return native_ws_external_record(&a[0]).field("protocol");
        }
        _ => {}
    }
    match name {
        // The receiver is a resource of the Stream's scope, so a pull that is
        // cancelled or fails still detaches it and a later Stream can open.
        "std/websocket::messages" => V::fun(vec![a[0].clone()], |c, _| {
            V::effect(
                Instruction::AcquireRelease,
                vec![
                    V::leaf(c.to_vec(), |c, _| native_ws_subscribe(&c[0])),
                    V::fun(vec![], |_, cursor| stream_close(&cursor)),
                ],
            )
        }),
        "std/websocket::sendText" => V::effect(
            Instruction::WebSocket(NativeWebSocketOperation::Send),
            vec![V::Int(1), a[0].clone(), a[1].clone()],
        ),
        "std/websocket::sendBytes" => V::effect(
            Instruction::WebSocket(NativeWebSocketOperation::Send),
            vec![V::Int(2), a[0].clone(), a[1].clone()],
        ),
        "std/websocket::closeConnection" => V::effect(
            Instruction::WebSocket(NativeWebSocketOperation::Close),
            vec![a[0].clone(), a[1].clone(), a[2].clone()],
        ),
        "std/websocket::selectedProtocol" => {
            native_http_inner(&a[0], NATIVE_WS_CONNECTION).field("protocol")
        }
        "std/websocket::foldEvent" => {
            let event = &a[3];
            let handler = if event.tagged("std/websocket::TextMessage") {
                &a[0]
            } else if event.tagged("std/websocket::BytesMessage") {
                &a[1]
            } else {
                &a[2]
            };
            handler.apply(event.payload())
        }
        "std/websocket::closeCode" => native_http_inner(&a[0], NATIVE_WS_CLOSE).field("code"),
        "std/websocket::closeReason" => native_http_inner(&a[0], NATIVE_WS_CLOSE).field("reason"),
        "std/websocket::closeWasClean" => {
            native_http_inner(&a[0], NATIVE_WS_CLOSE).field("wasClean")
        }
        "std/websocket::errorMessage" => a[0].payload(),
        _ => panic!("Rust ABI: unknown std/websocket operation {name}"),
    }
}

#[cfg(test)]
mod websocket_tests {
    use super::*;

    #[test]
    fn queues_fail_one_event_past_their_capacity() {
        let mut shared = NativeWsShared::new(2);
        assert!(!shared.message(NativeWsEvent::Text("a".into())));
        assert!(!shared.message(NativeWsEvent::Text("b".into())));
        assert!(shared.message(NativeWsEvent::Text("c".into())));
        assert!(shared.terminal && shared.queue.is_empty());
        // A Stream holds as many events, and a waiting pull takes one more.
        let mut observer = NativeWsSubscription {
            id: 1,
            queue: Default::default(),
            terminal: None,
            demand: true,
            answered: false,
        };
        for text in ["a", "b", "c"] {
            observer.next(NativeWsEvent::Text(text.into()), 2);
        }
        assert!(observer.terminal.is_none() && observer.queue.len() == 3);
        observer.next(NativeWsEvent::Text("d".into()), 2);
        assert!(matches!(observer.terminal, Some(Some(_))) && observer.queue.is_empty());
    }

    #[test]
    fn a_close_takes_no_place_in_a_full_queue() {
        let mut waiting = NativeWsShared::new(1);
        assert!(!waiting.message(NativeWsEvent::Text("a".into())));
        waiting.remote_closed(1000, "bye".into(), true);
        waiting.attach_observer();
        let mut reading = NativeWsShared::new(1);
        reading.attach_observer();
        assert!(!reading.message(NativeWsEvent::Text("a".into())));
        reading.remote_closed(1000, "bye".into(), true);
        for shared in [waiting, reading] {
            let mut observer = shared.observer.expect("an open Stream");
            assert!(matches!(observer.terminal, Some(None)));
            assert!(matches!(observer.take(), Some(NativeWsEvent::Text(_))));
            assert!(matches!(
                observer.take(),
                Some(NativeWsEvent::Closed(1000, reason, true)) if reason == "bye"
            ));
            assert!(observer.take().is_none());
        }
    }

    #[test]
    fn closing_a_subscription_preserves_unconsumed_events_in_order() {
        let mut shared = NativeWsShared::new(4);
        shared.subscriptions = 1;
        shared.observer = Some(NativeWsSubscription {
            id: 1,
            queue: Default::default(),
            terminal: None,
            demand: true,
            answered: false,
        });
        assert!(!shared.message(NativeWsEvent::Text("one".into())));
        assert!(!shared.message(NativeWsEvent::Text("two".into())));
        shared.remote_closed(1000, "bye".into(), true);
        let first = shared.observer.as_mut().unwrap().take();
        assert!(matches!(first, Some(NativeWsEvent::Text(ref text)) if text == "one"));
        shared.detach_observer(1);
        assert!(shared.observer.is_none());
        assert!(shared.terminal);
        assert!(matches!(
            shared.queue.pop_front(),
            Some(NativeWsEvent::Text(ref text)) if text == "two"
        ));
        assert!(matches!(
            shared.queue.pop_front(),
            Some(NativeWsEvent::Closed(1000, ref reason, true)) if reason == "bye"
        ));
        assert!(shared.queue.is_empty());

        // An overflow inside the observer signals close(1008) immediately and
        // propagates as the connection failure.
        let mut overflow = NativeWsShared::new(1);
        overflow.subscriptions = 1;
        overflow.observer = Some(NativeWsSubscription {
            id: 1,
            queue: Default::default(),
            terminal: None,
            demand: false,
            answered: false,
        });
        assert!(!overflow.message(NativeWsEvent::Text("a".into())));
        assert!(overflow.message(NativeWsEvent::Text("b".into())));
        assert!(overflow.failure.is_some());
        assert!(overflow.terminal && overflow.queue.is_empty());
        overflow.detach_observer(1);
        assert!(overflow.failure.is_some());
        assert!(overflow.terminal && overflow.queue.is_empty());
    }

    #[test]
    fn cancelling_a_waiting_pull_does_not_overflow_the_next_subscription() {
        let mut shared = NativeWsShared::new(2);
        let first = shared.attach_observer();
        shared.observer.as_mut().unwrap().demand = true;
        for text in ["a", "b", "c"] {
            assert!(!shared.message(NativeWsEvent::Text(text.into())));
        }
        assert!(shared.observer.as_ref().unwrap().terminal.is_none());
        assert_eq!(shared.observer.as_ref().unwrap().queue.len(), 3);
        shared.detach_observer(first);
        let _second = shared.attach_observer();
        let next = shared.observer.as_mut().unwrap();
        assert!(next.terminal.is_none());
        assert_eq!(next.queue.len(), 3);
        for expected in ["a", "b", "c"] {
            assert!(matches!(
                next.take(),
                Some(NativeWsEvent::Text(ref text)) if text == expected
            ));
        }
        assert!(next.take().is_none());
    }

    #[test]
    fn a_connect_without_a_provider_is_a_defect() {
        let connect = native_websocket_operation("std/websocket::connect", vec![V::Unit]);
        assert!(matches!(
            NativeContext::default().root(connect),
            Err(NativeExit::Defect(ref errors))
                if errors == &["Rust ABI: no provider serves std/websocket::WebSocketClient"]
        ));
    }
}
