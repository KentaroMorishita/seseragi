// `std/websocket` on the native target: a client connection over the HTTP
// connector, so ws runs over TCP and wss over TLS when a connector provides
// it. It follows the TS target's host provider, a WHATWG WebSocket behind a
// receive queue:
//
// - the connection queues events while no `messages` Stream is open, up to
//   the receive buffer; one more fails the connection with
//   `WebSocketBufferOverflow` and closes the socket with 1008;
// - an open `messages` Stream holds the events it has not pulled yet, up to
//   the receive buffer; one more fails that Stream, and closing the Stream
//   drops what it held;
// - after `closeConnection`, or once the server closed, messages are dropped
//   and the Stream ends with the server's close;
// - a protocol violation fails the connection with "WebSocket transport
//   failed"; a connection lost without a close ends with 1006, as on Bun.
//
// A worker thread connects and performs the handshake. Each connection then
// has a reader thread, which applies frames to the shared state, and a writer
// thread, which writes every frame in order. Threads hold no V values.

const NATIVE_WS_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
const NATIVE_WS_CONNECTION: &str = "std/websocket::WebSocketConnection";
const NATIVE_WS_CLOSE: &str = "std/websocket::WebSocketClose";
// Unacknowledged sends a connection takes, as the TS host provider.
const NATIVE_WS_PENDING_SENDS: usize = 16;

#[derive(Clone, Copy)]
pub enum NativeWebSocketOperation {
    // Captures: the connect options.
    Connect,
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

fn native_sha1(data: &[u8]) -> [u8; 20] {
    let mut state: [u32; 5] = [
        0x6745_2301,
        0xEFCD_AB89,
        0x98BA_DCFE,
        0x1032_5476,
        0xC3D2_E1F0,
    ];
    let mut message = data.to_vec();
    let bits = (data.len() as u64).wrapping_mul(8);
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bits.to_be_bytes());
    for block in message.chunks(64) {
        let mut words = [0u32; 80];
        for (index, word) in block.chunks(4).enumerate() {
            words[index] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for index in 16..80 {
            words[index] =
                (words[index - 3] ^ words[index - 8] ^ words[index - 14] ^ words[index - 16])
                    .rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = state;
        for (index, word) in words.iter().enumerate() {
            let (mixed, constant) = match index {
                0..=19 => ((b & c) | (!b & d), 0x5A82_7999),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let next = a
                .rotate_left(5)
                .wrapping_add(mixed)
                .wrapping_add(e)
                .wrapping_add(constant)
                .wrapping_add(*word);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = next;
        }
        for (value, added) in state.iter_mut().zip([a, b, c, d, e]) {
            *value = value.wrapping_add(added);
        }
    }
    let mut digest = [0u8; 20];
    for (index, value) in state.iter().enumerate() {
        digest[index * 4..index * 4 + 4].copy_from_slice(&value.to_be_bytes());
    }
    digest
}

// Standard base64 with padding. Worker threads use it, so it builds no V.
fn native_ws_base64(bytes: &[u8]) -> String {
    let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut output = String::new();
    for chunk in bytes.chunks(3) {
        let value = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        for index in 0..4 {
            output.push(if index <= chunk.len() {
                alphabet[(value >> (18 - 6 * index) & 63) as usize] as char
            } else {
                '='
            });
        }
    }
    output
}

#[derive(Clone)]
enum NativeWsEvent {
    Text(String),
    Bytes(Vec<u8>),
    Closed(i64, String, bool),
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

impl NativeWsSubscription {
    fn next(&mut self, event: NativeWsEvent, capacity: usize) {
        if self.terminal.is_some() {
            return;
        }
        if self.demand {
            self.demand = false;
            self.answered = true;
        } else if self.queue.len() - usize::from(self.answered) >= capacity {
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
    // The server side of a connection: it reports the close it sent, and a
    // send to a closed connection fails with "WebSocket is closed".
    server: bool,
    // `closeConnection` was called.
    closed: bool,
    pending_sends: usize,
    // Data bytes handed to the writer and not written yet.
    buffered: usize,
}

enum NativeWsArrival {
    Message(NativeWsEvent),
    Closed(i64, String, bool),
    Failed(NativeWsFailure),
}

impl NativeWsShared {
    fn new(capacity: usize, server: bool) -> Self {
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
            server,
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
                NativeWsArrival::Failed(failure) => {
                    self.fail(failure);
                    self.ready = 3;
                }
            }
        }
    }

    // Whether the event overflowed the connection's queue, which then fails
    // and must close the socket.
    fn emit(&mut self, event: NativeWsEvent) -> bool {
        if let Some(observer) = &mut self.observer {
            observer.next(event, self.capacity);
            return false;
        }
        if self.queue.len() >= self.capacity {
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

fn native_ws_close_payload(code: i64, reason: &str) -> Vec<u8> {
    let mut payload = (code as u16).to_be_bytes().to_vec();
    payload.extend_from_slice(reason.as_bytes());
    payload
}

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

// One final frame. A client masks it with a fresh key; a server does not.
fn native_ws_encode(opcode: u8, payload: &[u8], masked: bool) -> Vec<u8> {
    let length = payload.len();
    let flag = if masked { 0x80 } else { 0 };
    let mut frame = vec![0x80 | opcode];
    if length < 126 {
        frame.push(flag | length as u8);
    } else if length < 65536 {
        frame.push(flag | 126);
        frame.extend_from_slice(&(length as u16).to_be_bytes());
    } else {
        frame.push(flag | 127);
        frame.extend_from_slice(&(length as u64).to_be_bytes());
    }
    if !masked {
        frame.extend_from_slice(payload);
        return frame;
    }
    let mut mask = [0u8; 4];
    if native_entropy_fill(&mut mask).is_err() {
        // The key only keeps proxies from reading frames as HTTP; a fixed
        // key still produces a valid frame.
        mask = [0x5A, 0xC3, 0x96, 0x3C];
    }
    frame.extend_from_slice(&mask);
    frame.extend(
        payload
            .iter()
            .enumerate()
            .map(|(index, byte)| byte ^ mask[index % 4]),
    );
    frame
}

fn native_ws_write(
    mut writer: Box<dyn std::io::Write + Send>,
    frames: std::sync::mpsc::Receiver<NativeWsFrame>,
    state: NativeWsState,
    masked: bool,
    runtime: std::thread::Thread,
) {
    let mut broken = false;
    for frame in frames {
        if !broken {
            let bytes = native_ws_encode(frame.opcode, &frame.payload, masked);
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

enum NativeWsEnd {
    // The server's close frame: the code, or 1005, and the reason.
    Closed(i64, String),
    // A protocol violation, with the close code it calls for and its reason.
    Violation(i64, &'static str),
    // The connection ended or broke without a close frame.
    Lost,
}

fn native_ws_valid_close_code(code: i64) -> bool {
    matches!(code, 1000..=1003 | 1007..=1014 | 3000..=4999)
}

// Reads frames until the connection ends, delivering each message.
fn native_ws_read_frames(
    reader: &mut impl std::io::Read,
    state: &NativeWsState,
    writer: &NativeWsWriter,
    runtime: &std::thread::Thread,
    server: bool,
) -> NativeWsEnd {
    let mut fragments: Option<(u8, Vec<u8>)> = None;
    loop {
        let mut head = [0u8; 2];
        if reader.read_exact(&mut head).is_err() {
            return NativeWsEnd::Lost;
        }
        let fin = head[0] & 0x80 != 0;
        let opcode = head[0] & 0x0f;
        // Clients mask and servers do not, as the TS hosts require. No
        // extension gives the RSV bits meaning.
        let masked = head[1] & 0x80 != 0;
        if masked != server {
            return NativeWsEnd::Violation(1002, "Received an incorrectly masked frame");
        }
        if head[0] & 0x70 != 0 || !matches!(opcode, 0..=2 | 8..=10) {
            return NativeWsEnd::Violation(1002, "");
        }
        let mut length = u64::from(head[1] & 0x7f);
        if opcode >= 8 && (!fin || length > 125) {
            return NativeWsEnd::Violation(1002, "");
        }
        if length == 126 {
            let mut extended = [0u8; 2];
            if reader.read_exact(&mut extended).is_err() {
                return NativeWsEnd::Lost;
            }
            length = u64::from(u16::from_be_bytes(extended));
        } else if length == 127 {
            let mut extended = [0u8; 8];
            if reader.read_exact(&mut extended).is_err() {
                return NativeWsEnd::Lost;
            }
            length = u64::from_be_bytes(extended);
            if length >> 63 != 0 {
                return NativeWsEnd::Violation(1002, "");
            }
        }
        let mut mask = [0u8; 4];
        if masked && reader.read_exact(&mut mask).is_err() {
            return NativeWsEnd::Lost;
        }
        let mut payload = Vec::new();
        match std::io::Read::take(&mut *reader, length).read_to_end(&mut payload) {
            Ok(read) if read as u64 == length => {}
            _ => return NativeWsEnd::Lost,
        }
        if masked {
            for (index, byte) in payload.iter_mut().enumerate() {
                *byte ^= mask[index % 4];
            }
        }
        let message = match opcode {
            8 => {
                if payload.is_empty() {
                    return NativeWsEnd::Closed(1005, String::new());
                }
                if payload.len() == 1 {
                    return NativeWsEnd::Violation(1002, "");
                }
                let code = i64::from(u16::from_be_bytes([payload[0], payload[1]]));
                if !native_ws_valid_close_code(code) {
                    return NativeWsEnd::Violation(1002, "");
                }
                return match String::from_utf8(payload[2..].to_vec()) {
                    Ok(reason) => NativeWsEnd::Closed(code, reason),
                    Err(_) => NativeWsEnd::Violation(1007, ""),
                };
            }
            9 => {
                if native_ws_lock(state).sent_close.is_none() {
                    let _ = writer.send(NativeWsFrame {
                        opcode: 10,
                        payload,
                        data: false,
                        written: None,
                    });
                }
                continue;
            }
            10 => continue,
            0 => {
                let Some((first, mut data)) = fragments.take() else {
                    return NativeWsEnd::Violation(1002, "");
                };
                data.extend_from_slice(&payload);
                if !fin {
                    fragments = Some((first, data));
                    continue;
                }
                (first, data)
            }
            _ => {
                if fragments.is_some() {
                    return NativeWsEnd::Violation(1002, "");
                }
                if !fin {
                    fragments = Some((opcode, payload));
                    continue;
                }
                (opcode, payload)
            }
        };
        let event = match message {
            (1, data) => match String::from_utf8(data) {
                Ok(text) => NativeWsEvent::Text(text),
                Err(_) => return NativeWsEnd::Violation(1007, ""),
            },
            (_, data) => NativeWsEvent::Bytes(data),
        };
        native_ws_lock(state)
            .inbox
            .push_back(NativeWsArrival::Message(event));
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
    server: bool,
) {
    let arrival = match native_ws_read_frames(&mut reader, &state, &writer, &runtime, server) {
        NativeWsEnd::Closed(code, reason) => {
            // Answer a close the peer started with the same close. A server
            // reports the close it started, as the TS target's Bun host.
            let (written, wait) = std::sync::mpsc::channel();
            let reported = {
                let mut shared = native_ws_lock(&state);
                let reported = shared
                    .sent_close
                    .clone()
                    .filter(|_| server)
                    .unwrap_or((code, reason.clone()));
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
            // A client fails; a server's connection ends abnormally.
            if server {
                NativeWsArrival::Closed(1006, reason.into(), false)
            } else {
                NativeWsArrival::Failed(NativeWsFailure(
                    "std/websocket::WebSocketConnectionFailed",
                    "WebSocket transport failed".into(),
                ))
            }
        }
        NativeWsEnd::Lost => NativeWsArrival::Closed(1006, String::new(), false),
    };
    let _ = shutdown.shutdown_both();
    native_ws_lock(&state).inbox.push_back(arrival);
    runtime.unpark();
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

type NativeWsConnectResult = Result<NativeWsLink, String>;

fn native_ws_token(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte))
}

fn native_ws_header<'a>(headers: &'a [(String, String)], name: &str) -> Vec<&'a str> {
    headers
        .iter()
        .filter(|(field, _)| field == name)
        .map(|(_, value)| value.as_str())
        .collect()
}

// Connects, sends the opening handshake and checks the server's answer.
#[allow(clippy::too_many_arguments)]
fn native_ws_handshake(
    target: &NativeHttpTarget,
    key: &str,
    accept: &str,
    protocols: &[String],
    capacity: usize,
    cancelled: &std::sync::Arc<std::sync::atomic::AtomicBool>,
    shutdown_slot: &std::sync::Mutex<Option<std::sync::Arc<dyn NativeHttpShutdown>>>,
    runtime: &std::thread::Thread,
) -> NativeWsConnectResult {
    let failed = || "WebSocket handshake failed".to_owned();
    let transport = match native_http_active_connector().connect(target, cancelled) {
        Ok(transport) => transport,
        Err(NativeHttpConnectError::Tls(_)) => {
            return Err("wss needs TLS, which the native target does not support yet".into())
        }
        Err(_) => return Err(failed()),
    };
    *shutdown_slot.lock().unwrap_or_else(|p| p.into_inner()) = Some(transport.shutdown.clone());
    if cancelled.load(std::sync::atomic::Ordering::Acquire) {
        let _ = transport.shutdown.shutdown_both();
        return Err(failed());
    }
    let mut request = format!(
        "GET {} HTTP/1.1\r\nHost: {}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n",
        target.path, target.authority
    );
    if !protocols.is_empty() {
        request.push_str(&format!(
            "Sec-WebSocket-Protocol: {}\r\n",
            protocols.join(", ")
        ));
    }
    request.push_str("\r\n");
    let mut writer = transport.writer;
    if writer
        .write_all(request.as_bytes())
        .and_then(|()| writer.flush())
        .is_err()
    {
        let _ = transport.shutdown.shutdown_both();
        return Err(failed());
    }
    let mut reader = std::io::BufReader::new(transport.reader);
    let answered = native_http_read_head(&mut reader)
        .ok()
        .filter(|(_, status, headers)| {
            let upgrade = native_ws_header(headers, "upgrade");
            let connection = native_ws_header(headers, "connection");
            let accepted = native_ws_header(headers, "sec-websocket-accept");
            let extensions = native_ws_header(headers, "sec-websocket-extensions");
            let selected = native_ws_header(headers, "sec-websocket-protocol");
            *status == 101
                && upgrade.len() == 1
                && upgrade[0].eq_ignore_ascii_case("websocket")
                && connection.iter().any(|value| {
                    value
                        .split(',')
                        .any(|token| token.trim().eq_ignore_ascii_case("upgrade"))
                })
                && accepted == [accept]
                && extensions.iter().all(|value| value.is_empty())
                && selected.len() <= 1
                && selected
                    .first()
                    .is_none_or(|value| value.is_empty() || protocols.iter().any(|p| p == value))
        });
    let Some((_, _, headers)) = answered else {
        let _ = transport.shutdown.shutdown_both();
        return Err(failed());
    };
    if cancelled.load(std::sync::atomic::Ordering::Acquire) {
        let _ = transport.shutdown.shutdown_both();
        return Err(failed());
    }
    let protocol = native_ws_header(&headers, "sec-websocket-protocol")
        .first()
        .map(|value| (*value).to_owned())
        .unwrap_or_default();
    native_ws_start(
        reader,
        writer,
        transport.shutdown,
        capacity,
        false,
        protocol,
        runtime,
    )
}

// Starts the reader and writer of an established connection.
fn native_ws_start(
    reader: std::io::BufReader<Box<dyn std::io::Read + Send>>,
    writer: Box<dyn std::io::Write + Send>,
    shutdown: std::sync::Arc<dyn NativeHttpShutdown>,
    capacity: usize,
    server: bool,
    protocol: String,
    runtime: &std::thread::Thread,
) -> NativeWsConnectResult {
    let state = std::sync::Arc::new(std::sync::Mutex::new(NativeWsShared::new(capacity, server)));
    let (frames, queued) = std::sync::mpsc::channel();
    let (writer_state, writer_runtime) = (state.clone(), runtime.clone());
    std::thread::Builder::new()
        .name("seseragi-websocket-writer".into())
        .spawn(move || native_ws_write(writer, queued, writer_state, !server, writer_runtime))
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
                server,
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
    Connect {
        result: std::sync::mpsc::Receiver<NativeWsConnectResult>,
        cancelled: std::sync::Arc<std::sync::atomic::AtomicBool>,
        shutdown: std::sync::Arc<std::sync::Mutex<Option<std::sync::Arc<dyn NativeHttpShutdown>>>>,
    },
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

fn native_ws_connect(options: &V) -> Result<NativeWebSocketWait, NativeOutcome> {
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
        return Err(Err(NativeExit::defects(vec![
            "WebSocket connect options are invalid".into(),
        ])));
    }
    let invalid = |message: &str| {
        Err(Err(native_ws_failure(
            "std/websocket::InvalidWebSocketUrl",
            message,
        )))
    };
    let (href, fragment) = match native_url_parse(&url) {
        None => return invalid("WebSocket URL is invalid"),
        Some(NativeHttpUrl::WebSocket { href, fragment }) => (href, fragment),
        Some(_) => return invalid("WebSocket URL must use ws or wss"),
    };
    if fragment {
        return Err(Err(native_ws_failure(
            "std/websocket::WebSocketConnectionFailed",
            &format!("URL has fragment component {href}"),
        )));
    }
    let as_http = match href.strip_prefix("wss://") {
        Some(rest) => format!("https://{rest}"),
        None => format!("http://{}", href.strip_prefix("ws://").unwrap_or(&href)),
    };
    let Ok(target) = native_http_target(&as_http) else {
        return invalid("WebSocket URL is invalid");
    };
    let mut nonce = [0u8; 16];
    if native_entropy_fill(&mut nonce).is_err() {
        return Err(Err(NativeExit::defects(vec![
            "cannot create a WebSocket key: entropy is unavailable".into(),
        ])));
    }
    let key = native_ws_base64(&nonce);
    let accept = native_ws_base64(&native_sha1(format!("{key}{NATIVE_WS_GUID}").as_bytes()));
    let cancelled = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let shutdown = std::sync::Arc::new(std::sync::Mutex::new(None));
    let (send, result) = std::sync::mpsc::channel();
    let runtime = std::thread::current();
    let (worker_cancelled, worker_shutdown) = (cancelled.clone(), shutdown.clone());
    std::thread::Builder::new()
        .name("seseragi-websocket".into())
        .spawn(move || {
            let connected = native_ws_handshake(
                &target,
                &key,
                &accept,
                &protocols,
                capacity as usize,
                &worker_cancelled,
                &worker_shutdown,
                &runtime,
            );
            let _ = send.send(connected);
            runtime.unpark();
        })
        .map_err(|error| {
            Err(NativeExit::defects(vec![format!(
                "cannot start WebSocket worker: {error}"
            )]))
        })?;
    Ok(NativeWebSocketWait(NativeWsWaiting::Connect {
        result,
        cancelled,
        shutdown,
    }))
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
        if shared.closed {
            return Err(Err(native_ws_failure(
                "std/websocket::WebSocketClosed",
                "WebSocket is closed",
            )));
        }
        if shared.ready != 1 {
            return Err(Err(native_ws_failure(
                "std/websocket::WebSocketClosed",
                if shared.server {
                    "WebSocket is closed"
                } else {
                    "WebSocket is not open"
                },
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
            NativeWebSocketOperation::Connect => native_ws_connect(&captures[0]),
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
            NativeWsWaiting::Connect { result, .. } => match result.try_recv() {
                Ok(Ok(link)) => Some(Ok(native_ws_connection_value(link))),
                Ok(Err(message)) => Some(Err(native_ws_failure(
                    "std/websocket::WebSocketConnectionFailed",
                    &message,
                ))),
                Err(std::sync::mpsc::TryRecvError::Empty) => None,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    Some(Err(NativeExit::defects(vec![
                        "WebSocket worker returned no result".into(),
                    ])))
                }
            },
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
            NativeWsWaiting::Connect {
                cancelled,
                shutdown,
                ..
            } => {
                cancelled.store(true, std::sync::atomic::Ordering::Release);
                if let Some(shutdown) = shutdown.lock().unwrap_or_else(|p| p.into_inner()).as_ref()
                {
                    let _ = shutdown.shutdown_both();
                }
            }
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
        shared.subscriptions += 1;
        let mut observer = NativeWsSubscription {
            id: shared.subscriptions,
            queue: Default::default(),
            terminal: None,
            demand: false,
            answered: false,
        };
        if let Some(failure) = &shared.failure {
            observer.terminate(Some(failure.clone()));
        } else {
            for event in shared.queue.drain(..) {
                observer.next(event, shared.capacity);
            }
            if shared.terminal {
                observer.terminate(None);
            }
        }
        let subscription = observer.id;
        shared.observer = Some(observer);
        Ok(subscription)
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
                    if shared
                        .observer
                        .as_ref()
                        .is_some_and(|observer| observer.id == subscription)
                    {
                        shared.observer = None;
                    }
                });
                Ok(V::Unit)
            })
        }),
    ))
}

fn native_ws_close_effect(connection: V, code: i64, reason: &str) -> V {
    if native_ws_external(&connection).is_some() {
        return native_ws_external_call(
            "closeConnection",
            &[connection, V::Int(code), V::text(reason)],
        );
    }
    V::effect(
        Instruction::WebSocket(NativeWebSocketOperation::Close),
        vec![V::Int(code), V::text(reason), connection],
    )
}

// An external std/websocket::WebSocketClient provider (spec 15.58). Its
// connections carry their own tag, so the functions that take a connection
// route by the connection, and a server's connections stay on the built-in
// host.
const NATIVE_WS_EXTERNAL_CONNECTION: &str = "std/websocket::ExternalWebSocketConnection";
// A connection an external std/websocket/server::WebSocketServer provider
// accepted; its functions go to that provider (spec 15.59).
const NATIVE_WS_EXTERNAL_SERVER_CONNECTION: &str =
    "std/websocket::ExternalServerWebSocketConnection";

static NATIVE_EXTERNAL_WEBSOCKET: std::sync::OnceLock<NativeExternalStart> =
    std::sync::OnceLock::new();
static NATIVE_EXTERNAL_WEBSOCKET_SERVER: std::sync::OnceLock<NativeExternalStart> =
    std::sync::OnceLock::new();

/// Runs an external WebSocket server provider's `listen` and `closeServer`
/// and its accepted connections' functions. It gets `listen` with the
/// options, answered with the server's number from
/// [`native_websocket_server_external_open`]; `closeServer` with that
/// number; and, for a connection, the same names and arguments as
/// [`native_use_external_websocket`].
pub fn native_use_external_websocket_server(start: NativeExternalStart) {
    let _ = NATIVE_EXTERNAL_WEBSOCKET_SERVER.set(start);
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
    let _ = NATIVE_EXTERNAL_WEBSOCKET.set(start);
}

fn native_ws_external(connection: &V) -> Option<NativeExternalStart> {
    if connection.tagged(NATIVE_WS_EXTERNAL_CONNECTION) {
        NATIVE_EXTERNAL_WEBSOCKET.get().copied()
    } else if connection.tagged(NATIVE_WS_EXTERNAL_SERVER_CONNECTION) {
        NATIVE_EXTERNAL_WEBSOCKET_SERVER.get().copied()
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
    if name == "std/websocket::connect" {
        if let Some(start) = NATIVE_EXTERNAL_WEBSOCKET.get() {
            return V::effect(
                Instruction::AcquireRelease,
                vec![
                    native_external_effect(*start, vec![V::text("connect"), a[0].clone()]),
                    V::fun(vec![], |_, connection| {
                        native_ws_close_effect(connection, 1000, "")
                    }),
                ],
            );
        }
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
        // The connection closes with 1000 when its scope ends.
        "std/websocket::connect" => V::effect(
            Instruction::AcquireRelease,
            vec![
                V::effect(
                    Instruction::WebSocket(NativeWebSocketOperation::Connect),
                    vec![a[0].clone()],
                ),
                V::fun(vec![], |_, connection| {
                    native_ws_close_effect(connection, 1000, "")
                }),
            ],
        ),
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

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    #[test]
    fn sha1_matches_known_digests() {
        assert_eq!(
            hex(&native_sha1(b"")),
            "da39a3ee5e6b4b0d3255bfef95601890afd80709"
        );
        assert_eq!(
            hex(&native_sha1(b"abc")),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
        assert_eq!(
            hex(&native_sha1(&[b'a'; 1000])),
            "291e9a6c66994949b57ba5e650361e98fc36b1ba"
        );
    }

    #[test]
    fn the_accept_key_follows_rfc_6455() {
        let key = "dGhlIHNhbXBsZSBub25jZQ==";
        assert_eq!(
            native_ws_base64(&native_sha1(format!("{key}{NATIVE_WS_GUID}").as_bytes())),
            "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
        );
    }

    #[test]
    fn frames_are_masked_with_their_length() {
        for (length, header) in [(5usize, 2usize), (126, 4), (70_000, 10)] {
            let payload = vec![7u8; length];
            let frame = native_ws_encode(2, &payload, true);
            assert_eq!(frame[0], 0x82);
            assert_eq!(frame.len(), header + 4 + length);
            let mask = &frame[header..header + 4];
            assert!(frame[header + 4..]
                .iter()
                .enumerate()
                .all(|(index, byte)| byte ^ mask[index % 4] == 7));
        }
    }

    #[test]
    fn queues_fail_one_event_past_their_capacity() {
        let mut shared = NativeWsShared::new(2, false);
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
}
