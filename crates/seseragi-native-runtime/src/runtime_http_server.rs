// `std/http/server` on the native target: an HTTP/1.1 server. A worker thread
// accepts connections, and a thread per connection reads one request whole
// and writes its response, then closes the connection. The runtime takes each
// request from the server's queue and runs the handler in a Fiber of the
// server, as the TS target runs it in an Effect execution of the server's
// scope. A request body over 8 MiB is refused with 413, as on the TS
// target's Node host. Request headers are listed as Fetch lists them, as on
// its Bun host: names in order, repeated values joined.

const NATIVE_HTTP_SERVER_BODY_LIMIT: usize = 8 * 1024 * 1024;
/// How long a connection waits for its next request.
const NATIVE_HTTP_SERVER_IDLE: std::time::Duration = std::time::Duration::from_secs(5);
/// Each connection holds a thread, so no more than these wait for a request.
const NATIVE_HTTP_SERVER_KEPT_CONNECTIONS: usize = 256;
const NATIVE_HTTP_SERVER_CHUNK_BYTES: usize = 64 * 1024;
const NATIVE_HTTP_SERVER_RESPONSE: &str = "std/http/server::HttpServerResponse";
const NATIVE_HTTP_SERVER_REQUEST: &str = "std/http/server::HttpServerRequest";
const NATIVE_HTTP_SERVER_HANDLE: &str = "std/http/server::HttpServerHandle";

// What the runtime sends a connection once its request is handed over.
enum NativeHttpServerReply {
    // The response head and its whole body, or None when chunks follow.
    Response {
        status: u16,
        headers: Vec<(String, String)>,
        body: Option<Vec<u8>>,
    },
    Chunk(Vec<u8>),
    End,
    Destroy,
}

// How many chunks and ends a connection has written, and whether writing
// failed. The runtime waits on it to hand over one chunk at a time.
#[derive(Default)]
struct NativeHttpServerProgress {
    written: std::sync::atomic::AtomicU64,
    broken: std::sync::atomic::AtomicBool,
    // An external provider gave the request up; its Fiber is cancelled.
    abandoned: std::sync::atomic::AtomicBool,
}

struct NativeHttpServerIncoming {
    method: String,
    url: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    replies: std::sync::mpsc::Sender<NativeHttpServerReply>,
    progress: std::sync::Arc<NativeHttpServerProgress>,
}

#[derive(Default)]
struct NativeHttpServerQueue {
    closed: bool,
    incoming: std::collections::VecDeque<NativeHttpServerIncoming>,
    // Open connections, and whether each one has handed its request over.
    connections: BTreeMap<u64, (std::net::TcpStream, bool)>,
    next_connection: u64,
}

struct NativeHttpServerShared {
    queue: std::sync::Mutex<NativeHttpServerQueue>,
    runtime: std::thread::Thread,
    // serveOnce answers one request, so its connections take no other.
    once: bool,
}

impl NativeHttpServerShared {
    // Whether a connection may take another request after its response.
    fn keeps_connections(&self) -> bool {
        let queue = self.queue.lock().unwrap();
        !self.once
            && !queue.closed
            && queue.connections.len() <= NATIVE_HTTP_SERVER_KEPT_CONNECTIONS
    }

    // The connection waits for its next request, unless the server closed.
    fn rest_connection(&self, connection: u64) -> bool {
        let mut queue = self.queue.lock().unwrap();
        if queue.closed {
            return false;
        }
        match queue.connections.get_mut(&connection) {
            Some((_, handed)) => {
                *handed = false;
                true
            }
            None => false,
        }
    }

    fn forget_connection(&self, connection: u64) {
        self.queue.lock().unwrap().connections.remove(&connection);
    }
}

struct NativeHttpServerEntry {
    shared: std::sync::Arc<NativeHttpServerShared>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    acceptor: Option<std::thread::JoinHandle<()>>,
    // serveOnce hands over only the first request.
    once: bool,
    claimed: bool,
    // Requests whose Fiber has not ended.
    running: usize,
}

struct NativeHttpServerRequest {
    server: i64,
    // Whether the method is HEAD, whose responses have no body.
    head: bool,
    replies: std::sync::mpsc::Sender<NativeHttpServerReply>,
    progress: std::sync::Arc<NativeHttpServerProgress>,
    sent: u64,
    started: bool,
    finished: bool,
}

#[derive(Default)]
struct NativeHttpServerHost {
    next: i64,
    servers: BTreeMap<i64, NativeHttpServerEntry>,
    requests: BTreeMap<i64, NativeHttpServerRequest>,
    // The request each running request Fiber answers.
    tasks: BTreeMap<usize, i64>,
}

thread_local! {
    static NATIVE_HTTP_SERVER_HOST: RefCell<NativeHttpServerHost> =
        RefCell::new(NativeHttpServerHost::default());
}

fn native_http_server_host<T>(action: impl FnOnce(&mut NativeHttpServerHost) -> T) -> T {
    NATIVE_HTTP_SERVER_HOST.with(|host| action(&mut host.borrow_mut()))
}

fn native_http_server_reason(status: u16) -> &'static str {
    match status {
        100 => "Continue",
        200 => "OK",
        201 => "Created",
        202 => "Accepted",
        204 => "No Content",
        206 => "Partial Content",
        301 => "Moved Permanently",
        302 => "Found",
        303 => "See Other",
        304 => "Not Modified",
        307 => "Temporary Redirect",
        308 => "Permanent Redirect",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        413 => "Payload Too Large",
        415 => "Unsupported Media Type",
        422 => "Unprocessable Entity",
        429 => "Too Many Requests",
        431 => "Request Header Fields Too Large",
        500 => "Internal Server Error",
        501 => "Not Implemented",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        _ => "",
    }
}

// The head of a response. The connection closes after each response, so the
// framing headers are the server's own. A header value has no character above
// U+00FF, and each one is written as one byte, as request values are read.
fn native_http_server_head(
    status: u16,
    headers: &[(String, String)],
    framing: Option<String>,
    keep: bool,
) -> Vec<u8> {
    let mut head = format!(
        "HTTP/1.1 {status} {}\r\n",
        native_http_server_reason(status)
    );
    for (name, value) in headers {
        if matches!(
            name.as_str(),
            "content-length" | "transfer-encoding" | "connection" | "keep-alive"
        ) {
            continue;
        }
        let value = value.trim_matches([' ', '\t']);
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    if let Some(framing) = framing {
        head.push_str(&framing);
    }
    if keep {
        head.push_str(&format!(
            "connection: keep-alive\r\nkeep-alive: timeout={}\r\n\r\n",
            NATIVE_HTTP_SERVER_IDLE.as_secs()
        ));
    } else {
        head.push_str("connection: close\r\n\r\n");
    }
    head.chars().map(|c| c as u32 as u8).collect()
}

// A status without a body.
fn native_http_server_bodiless(status: u16) -> bool {
    status == 204 || status == 304
}

// A response the server writes itself, before any request is handed over.
fn native_http_server_refuse(stream: &mut std::net::TcpStream, status: u16, body: &str) {
    use std::io::Write;
    let mut response = native_http_server_head(
        status,
        &[("content-type".into(), "text/plain; charset=utf-8".into())],
        Some(format!("content-length: {}\r\n", body.len())),
        false,
    );
    response.extend_from_slice(body.as_bytes());
    let _ = stream.write_all(&response);
    let _ = stream.flush();
}

enum NativeHttpServerRead {
    Request {
        method: String,
        target: String,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
        // Whether the client takes another response on the connection.
        keep: bool,
    },
    Invalid,
    HeadTooLarge,
    TooLarge,
    Closed,
}

fn native_http_server_read_body(
    reader: &mut impl std::io::BufRead,
    length: usize,
) -> std::io::Result<Vec<u8>> {
    let mut body = vec![0; length];
    std::io::Read::read_exact(reader, &mut body)?;
    Ok(body)
}

// A chunked request body, without its trailers.
fn native_http_server_read_chunked(
    reader: &mut impl std::io::BufRead,
) -> Result<Vec<u8>, NativeHttpServerRead> {
    let mut body = Vec::new();
    loop {
        let mut budget = NATIVE_HTTP_HEAD_BYTES;
        let line = native_http_read_line(reader, &mut budget)
            .map_err(|_| NativeHttpServerRead::Invalid)?;
        let size = line.split(|b| *b == b';').next().unwrap_or(&[]);
        let size = std::str::from_utf8(size)
            .ok()
            .map(|size| size.trim_matches([' ', '\t']))
            .filter(|size| !size.is_empty() && size.bytes().all(|b| b.is_ascii_hexdigit()))
            .and_then(|size| usize::from_str_radix(size, 16).ok())
            .ok_or(NativeHttpServerRead::Invalid)?;
        if size == 0 {
            loop {
                let line = native_http_read_line(reader, &mut budget)
                    .map_err(|_| NativeHttpServerRead::Invalid)?;
                if line.is_empty() {
                    return Ok(body);
                }
            }
        }
        if size > NATIVE_HTTP_SERVER_BODY_LIMIT - body.len() {
            return Err(NativeHttpServerRead::TooLarge);
        }
        let chunk =
            native_http_server_read_body(reader, size).map_err(|_| NativeHttpServerRead::Closed)?;
        body.extend_from_slice(&chunk);
        let end = native_http_read_line(reader, &mut budget)
            .map_err(|_| NativeHttpServerRead::Invalid)?;
        if !end.is_empty() {
            return Err(NativeHttpServerRead::Invalid);
        }
    }
}

fn native_http_server_read(
    reader: &mut impl std::io::BufRead,
    writer: &mut std::net::TcpStream,
) -> NativeHttpServerRead {
    let mut budget = NATIVE_HTTP_HEAD_BYTES;
    let line = match native_http_read_line(reader, &mut budget) {
        Ok(line) => line,
        Err(NativeHttpRead::Protocol(_)) if budget == NATIVE_HTTP_HEAD_BYTES => {
            return NativeHttpServerRead::Closed
        }
        Err(NativeHttpRead::TooLarge) => return NativeHttpServerRead::HeadTooLarge,
        Err(_) => return NativeHttpServerRead::Invalid,
    };
    let Ok(line) = String::from_utf8(line) else {
        return NativeHttpServerRead::Invalid;
    };
    let parts: Vec<_> = line.split(' ').collect();
    let [method, target, version] = parts.as_slice() else {
        return NativeHttpServerRead::Invalid;
    };
    if !native_http_token(method)
        || target.is_empty()
        || !target.bytes().all(|b| b.is_ascii_graphic())
        || !matches!(*version, "HTTP/1.0" | "HTTP/1.1")
    {
        return NativeHttpServerRead::Invalid;
    }
    let mut headers = Vec::new();
    loop {
        let line = match native_http_read_line(reader, &mut budget) {
            Ok(line) => line,
            Err(NativeHttpRead::TooLarge) => return NativeHttpServerRead::HeadTooLarge,
            Err(_) => return NativeHttpServerRead::Invalid,
        };
        if line.is_empty() {
            break;
        }
        match native_http_header_line(&line) {
            Ok(header) => headers.push(header),
            Err(_) => return NativeHttpServerRead::Invalid,
        }
    }
    if native_http_framing(&headers).is_err()
        || (*version == "HTTP/1.1" && !headers.iter().any(|(name, _)| name == "host"))
    {
        return NativeHttpServerRead::Invalid;
    }
    let chunked = match headers.iter().find(|(name, _)| name == "transfer-encoding") {
        None => false,
        Some((_, value)) => match native_http_transfer_codings(value) {
            Ok(codings) if codings.last().is_some_and(|coding| coding == "chunked") => true,
            _ => return NativeHttpServerRead::Invalid,
        },
    };
    let length = headers
        .iter()
        .find(|(name, _)| name == "content-length")
        .map(|(_, value)| value.parse::<u64>().unwrap_or(u64::MAX));
    if length.is_some_and(|length| length > NATIVE_HTTP_SERVER_BODY_LIMIT as u64) {
        return NativeHttpServerRead::TooLarge;
    }
    if headers
        .iter()
        .any(|(name, value)| name == "expect" && value.eq_ignore_ascii_case("100-continue"))
        && *version == "HTTP/1.1"
    {
        use std::io::Write;
        if writer.write_all(b"HTTP/1.1 100 Continue\r\n\r\n").is_err() {
            return NativeHttpServerRead::Closed;
        }
    }
    let body = if chunked {
        match native_http_server_read_chunked(reader) {
            Ok(body) => body,
            Err(error) => return error,
        }
    } else {
        match native_http_server_read_body(reader, length.unwrap_or(0) as usize) {
            Ok(body) => body,
            Err(_) => return NativeHttpServerRead::Closed,
        }
    };
    let keep = *version == "HTTP/1.1" && !native_http_server_closes(&headers);
    NativeHttpServerRead::Request {
        keep,
        method: method.to_string(),
        target: target.to_string(),
        headers,
        body,
    }
}

// The absolute URL of a request, as the TS hosts form it from the Host header.
fn native_http_server_url(target: &str, headers: &[(String, String)]) -> Option<String> {
    let lower = target.to_ascii_lowercase();
    let text = if lower.starts_with("http://") || lower.starts_with("https://") {
        target.to_owned()
    } else {
        let host = headers
            .iter()
            .find(|(name, _)| name == "host")
            .map_or("localhost", |(_, value)| value.as_str());
        if host.is_empty() || host.contains(['/', '\\', '?', '#', '@']) {
            return None;
        }
        if target.starts_with('/') {
            format!("http://{host}{target}")
        } else {
            format!("http://{host}/{target}")
        }
    };
    match native_url_parse(&text)? {
        NativeHttpUrl::Http { href, .. } => Some(href),
        NativeHttpUrl::Other(_) | NativeHttpUrl::WebSocket { .. } => None,
    }
}

// Request headers as Fetch lists them: lowercase names in order, each name
// once with its values joined, except `set-cookie`. Cookies are joined with
// `; `, which separates the pairs of one `cookie` value.
fn native_http_server_fetch_headers(headers: Vec<(String, String)>) -> Vec<(String, String)> {
    let mut listed: Vec<(String, String)> = Vec::new();
    for (name, value) in headers {
        if name != "set-cookie" {
            if let Some((_, joined)) = listed.iter_mut().find(|(other, _)| *other == name) {
                joined.push_str(if name == "cookie" { "; " } else { ", " });
                joined.push_str(&value);
                continue;
            }
        }
        listed.push((name, value));
    }
    listed.sort_by(|left, right| left.0.cmp(&right.0));
    listed
}

// Methods Fetch normalizes to upper case.
fn native_http_server_method(method: String) -> String {
    let upper = method.to_ascii_uppercase();
    if matches!(
        upper.as_str(),
        "DELETE" | "GET" | "HEAD" | "OPTIONS" | "POST" | "PUT"
    ) {
        upper
    } else {
        method
    }
}

fn native_http_server_chunk(writer: &mut impl std::io::Write, bytes: &[u8]) -> std::io::Result<()> {
    let mut frame = format!("{:x}\r\n", bytes.len()).into_bytes();
    frame.extend_from_slice(bytes);
    frame.extend_from_slice(b"\r\n");
    writer.write_all(&frame)
}

// Whether the headers ask to close the connection.
fn native_http_server_closes(headers: &[(String, String)]) -> bool {
    headers.iter().any(|(name, value)| {
        name.eq_ignore_ascii_case("connection")
            && value
                .split(',')
                .any(|option| option.trim().eq_ignore_ascii_case("close"))
    })
}

fn native_http_server_connection(
    shared: std::sync::Arc<NativeHttpServerShared>,
    connection: u64,
    mut stream: std::net::TcpStream,
) {
    // A small chunk goes out without waiting for the client to acknowledge
    // the one before it.
    let _ = stream.set_nodelay(true);
    if let Ok(reader) = stream.try_clone() {
        let mut reader = std::io::BufReader::new(reader);
        while native_http_server_exchange(&shared, connection, &mut reader, &mut stream)
            && native_http_server_next(&mut reader, &stream)
        {}
    }
    let _ = stream.shutdown(std::net::Shutdown::Both);
    shared.forget_connection(connection);
    // A server that closes waits for its connections.
    shared.runtime.unpark();
}

// Waits for the first byte of the next request.
fn native_http_server_next(
    reader: &mut std::io::BufReader<std::net::TcpStream>,
    stream: &std::net::TcpStream,
) -> bool {
    use std::io::BufRead;
    let waits = stream
        .set_read_timeout(Some(NATIVE_HTTP_SERVER_IDLE))
        .is_ok();
    waits
        && reader.fill_buf().is_ok_and(|bytes| !bytes.is_empty())
        && stream.set_read_timeout(None).is_ok()
}

// Answers one request. Returns whether the connection may take another.
fn native_http_server_exchange(
    shared: &NativeHttpServerShared,
    connection: u64,
    reader: &mut std::io::BufReader<std::net::TcpStream>,
    stream: &mut std::net::TcpStream,
) -> bool {
    use std::io::Write;
    let request = native_http_server_read(reader, stream);
    let (method, target, headers, body, mut keep) = match request {
        NativeHttpServerRead::Request {
            method,
            target,
            headers,
            body,
            keep,
        } => (method, target, headers, body, keep),
        NativeHttpServerRead::Invalid => {
            native_http_server_refuse(stream, 400, "");
            return false;
        }
        NativeHttpServerRead::HeadTooLarge => {
            native_http_server_refuse(stream, 431, "");
            return false;
        }
        NativeHttpServerRead::TooLarge => {
            native_http_server_refuse(stream, 413, "Request body too large");
            return false;
        }
        NativeHttpServerRead::Closed => {
            return false;
        }
    };
    let Some(url) = native_http_server_url(&target, &headers) else {
        native_http_server_refuse(stream, 400, "");
        return false;
    };
    let head = method.eq_ignore_ascii_case("HEAD");
    let (replies, received) = std::sync::mpsc::channel();
    let progress = std::sync::Arc::new(NativeHttpServerProgress::default());
    {
        let mut queue = shared.queue.lock().unwrap();
        if queue.closed {
            return false;
        }
        if let Some((_, handed)) = queue.connections.get_mut(&connection) {
            *handed = true;
        }
        queue.incoming.push_back(NativeHttpServerIncoming {
            method: native_http_server_method(method),
            url,
            headers: native_http_server_fetch_headers(headers),
            body,
            replies,
            progress: progress.clone(),
        });
    }
    shared.runtime.unpark();
    let advance = |progress: &NativeHttpServerProgress| {
        progress
            .written
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        shared.runtime.unpark();
    };
    let fail = |progress: &NativeHttpServerProgress| {
        progress
            .broken
            .store(true, std::sync::atomic::Ordering::Release);
        shared.runtime.unpark();
    };
    // A response without a body has no last chunk.
    let mut silent = head;
    let mut kept = false;
    while let Ok(reply) = received.recv() {
        match reply {
            NativeHttpServerReply::Response {
                status,
                headers,
                body: Some(body),
            } => {
                let bodiless = native_http_server_bodiless(status);
                let framing = (!bodiless).then(|| format!("content-length: {}\r\n", body.len()));
                keep = keep && !native_http_server_closes(&headers) && shared.keeps_connections();
                let mut response = native_http_server_head(status, &headers, framing, keep);
                if !bodiless && !head {
                    response.extend_from_slice(&body);
                }
                let written = stream.write_all(&response).and_then(|()| stream.flush());
                kept = keep && written.is_ok();
                break;
            }
            NativeHttpServerReply::Response {
                status,
                headers,
                body: None,
            } => {
                let framing = (!native_http_server_bodiless(status))
                    .then(|| "transfer-encoding: chunked\r\n".to_owned());
                keep = keep && !native_http_server_closes(&headers) && shared.keeps_connections();
                let response = native_http_server_head(status, &headers, framing, keep);
                silent |= native_http_server_bodiless(status);
                if stream.write_all(&response).is_err() {
                    fail(&progress);
                    break;
                }
            }
            NativeHttpServerReply::Chunk(bytes) => {
                if native_http_server_chunk(stream, &bytes).is_err() {
                    fail(&progress);
                    break;
                }
                advance(&progress);
            }
            NativeHttpServerReply::End => {
                if !silent
                    && stream
                        .write_all(b"0\r\n\r\n")
                        .and_then(|()| stream.flush())
                        .is_err()
                {
                    fail(&progress);
                    break;
                }
                kept = keep;
                advance(&progress);
                break;
            }
            NativeHttpServerReply::Destroy => break,
        }
    }
    let kept = kept && shared.rest_connection(connection);
    if !kept {
        let _ = stream.shutdown(std::net::Shutdown::Both);
        shared.forget_connection(connection);
    }
    // A runtime waiting on this response sees nothing more is written.
    fail(&progress);
    kept
}

/// How long a server waits for a connection before it looks whether it closed.
const NATIVE_SERVER_ACCEPT_WAIT: std::time::Duration = std::time::Duration::from_millis(5);

// Waits after a non-blocking `listener` gave `error` instead of a connection.
// A connection that arrives ends the wait. Any other error, such as too many
// open files, may stay while a connection is there, so it waits in full.
fn native_server_accept_wait(listener: &std::net::TcpListener, error: &std::io::Error) {
    if error.kind() != std::io::ErrorKind::WouldBlock || !native_server_acceptable(listener) {
        std::thread::sleep(NATIVE_SERVER_ACCEPT_WAIT);
    }
}

// Waits until `listener` has a connection or the time is up. False if the
// host cannot wait for that.
#[cfg(unix)]
fn native_server_acceptable(listener: &std::net::TcpListener) -> bool {
    use std::os::fd::AsRawFd;
    #[repr(C)]
    struct PollFd {
        fd: i32,
        events: i16,
        revents: i16,
    }
    #[cfg(any(target_os = "linux", target_os = "illumos", target_os = "solaris"))]
    type PollCount = usize;
    #[cfg(not(any(target_os = "linux", target_os = "illumos", target_os = "solaris")))]
    type PollCount = u32;
    unsafe extern "C" {
        fn poll(fds: *mut PollFd, count: PollCount, timeout: i32) -> i32;
    }
    let mut fd = PollFd {
        fd: listener.as_raw_fd(),
        // POLLIN
        events: 1,
        revents: 0,
    };
    let wait = NATIVE_SERVER_ACCEPT_WAIT.as_millis() as i32;
    unsafe { poll(&mut fd, 1, wait) >= 0 }
}

#[cfg(windows)]
fn native_server_acceptable(listener: &std::net::TcpListener) -> bool {
    use std::os::windows::io::AsRawSocket;
    #[repr(C)]
    struct PollFd {
        socket: usize,
        events: i16,
        revents: i16,
    }
    #[link(name = "ws2_32")]
    unsafe extern "system" {
        fn WSAPoll(fds: *mut PollFd, count: u32, timeout: i32) -> i32;
    }
    let mut fd = PollFd {
        socket: listener.as_raw_socket() as usize,
        // POLLRDNORM
        events: 0x0100,
        revents: 0,
    };
    let wait = NATIVE_SERVER_ACCEPT_WAIT.as_millis() as i32;
    unsafe { WSAPoll(&mut fd, 1, wait) >= 0 }
}

#[cfg(not(any(unix, windows)))]
fn native_server_acceptable(_: &std::net::TcpListener) -> bool {
    false
}

fn native_http_server_accept_loop(
    shared: std::sync::Arc<NativeHttpServerShared>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    listener: std::net::TcpListener,
) {
    while !stop.load(std::sync::atomic::Ordering::Acquire) {
        match listener.accept() {
            Ok((stream, _)) => {
                if stream.set_nonblocking(false).is_err() {
                    continue;
                }
                let Ok(registered) = stream.try_clone() else {
                    continue;
                };
                let connection = {
                    let mut queue = shared.queue.lock().unwrap();
                    if queue.closed {
                        continue;
                    }
                    let connection = queue.next_connection;
                    queue.next_connection += 1;
                    queue.connections.insert(connection, (registered, false));
                    connection
                };
                let worker = shared.clone();
                let spawned = std::thread::Builder::new()
                    .name("seseragi-http-connection".into())
                    .spawn(move || native_http_server_connection(worker, connection, stream));
                if spawned.is_err() {
                    if let Some((stream, _)) =
                        shared.queue.lock().unwrap().connections.remove(&connection)
                    {
                        let _ = stream.shutdown(std::net::Shutdown::Both);
                    }
                }
            }
            Err(error) => native_server_accept_wait(&listener, &error),
        }
    }
}

fn native_http_server_unavailable(message: String) -> NativeExit {
    NativeExit::failure(V::adt(
        "std/http/server::HttpServerUnavailable",
        V::text(&message),
    ))
}

/// Checks whether an explicit `hostname` for `std/http/server` or
/// `std/websocket/server` matches the JavaScript `trim()` and control-char
/// rules (spec 10): non-empty, no leading/trailing JS whitespace, and no byte
/// `<= 0x20` or `0x7f`.
pub fn native_http_server_hostname_valid(hostname: &str) -> bool {
    !hostname.is_empty()
        && hostname.trim_matches(native_sse_js_whitespace) == hostname
        && !hostname.bytes().any(|b| b <= 0x20 || b == 0x7f)
}

fn native_http_server_invalid() -> NativeExit {
    NativeExit::defects(vec!["HTTP server options are invalid".into()])
}

fn native_http_server_validate_hostname(hostname: &str) -> Result<(), NativeExit> {
    if !native_http_server_hostname_valid(hostname) {
        return Err(native_http_server_invalid());
    }
    Ok(())
}

// Binds the listener and starts accepting. Captures: the optional hostname,
// the port and whether only the first request is served.
fn native_http_server_listen(c: &[V], _: &mut NativeContext) -> NativeOutcome {
    let port = match c[1] {
        V::Int(port) if (0..=65535).contains(&port) => port as u16,
        V::Int(_) => return Err(native_http_server_invalid()),
        _ => panic!("Rust ABI: expected an Int port"),
    };
    let hostname = if c[0].tagged("std/prelude::Just") {
        let hostname = native_text(&c[0].payload()).to_owned();
        native_http_server_validate_hostname(&hostname)?;
        hostname
    } else {
        "0.0.0.0".to_owned()
    };
    let listener = std::net::TcpListener::bind((hostname.as_str(), port))
        .map_err(|error| native_http_server_unavailable(error.to_string()))?;
    listener
        .set_nonblocking(true)
        .map_err(|error| native_http_server_unavailable(error.to_string()))?;
    let shared = std::sync::Arc::new(NativeHttpServerShared {
        queue: std::sync::Mutex::new(NativeHttpServerQueue::default()),
        runtime: std::thread::current(),
        once: c[2].boolean(),
    });
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let acceptor = {
        let (shared, stop) = (shared.clone(), stop.clone());
        std::thread::Builder::new()
            .name("seseragi-http-server".into())
            .spawn(move || native_http_server_accept_loop(shared, stop, listener))
            .map_err(|error| native_http_server_unavailable(error.to_string()))?
    };
    let id = native_http_server_host(|host| {
        let id = host.next;
        host.next += 1;
        host.servers.insert(
            id,
            NativeHttpServerEntry {
                shared,
                stop,
                acceptor: Some(acceptor),
                once: c[2].boolean(),
                claimed: false,
                running: 0,
            },
        );
        id
    });
    Ok(V::Int(id))
}

// Stops accepting and releases the port before returning. A graceful close
// still hands over the requests already read and lets running requests
// finish; a forced close also closes every connection.
fn native_http_server_close(id: i64, force: bool) {
    let entry = native_http_server_host(|host| {
        host.servers.get_mut(&id).map(|entry| {
            (
                entry.shared.clone(),
                entry.stop.clone(),
                entry.acceptor.take(),
            )
        })
    });
    let Some((shared, stop, acceptor)) = entry else {
        return;
    };
    stop.store(true, std::sync::atomic::Ordering::Release);
    if let Some(acceptor) = acceptor {
        let _ = acceptor.join();
    }
    let pending = {
        let mut queue = shared.queue.lock().unwrap();
        queue.closed = true;
        for (stream, handed) in queue.connections.values() {
            if force || !handed {
                let _ = stream.shutdown(std::net::Shutdown::Both);
            }
        }
        if force {
            std::mem::take(&mut queue.incoming)
        } else {
            Default::default()
        }
    };
    for incoming in pending {
        let _ = incoming.replies.send(NativeHttpServerReply::Destroy);
    }
    shared.runtime.unpark();
}

fn native_http_server_forget(id: i64) {
    native_http_server_host(|host| host.servers.remove(&id));
}

fn native_http_server_header_value(name: &str, value: &str) -> V {
    native_http_record(vec![("name", V::text(name)), ("value", V::text(value))])
}

fn native_http_server_request_value(incoming: &NativeHttpServerIncoming) -> V {
    V::adt(
        NATIVE_HTTP_SERVER_REQUEST,
        native_http_record(vec![
            ("method", V::text(&incoming.method)),
            ("url", V::text(&incoming.url)),
            (
                "headers",
                V::Array(Shared::new(
                    incoming
                        .headers
                        .iter()
                        .map(|(name, value)| native_http_server_header_value(name, value))
                        .collect(),
                )),
            ),
            ("body", V::Bytes(Shared::new(incoming.body.clone()))),
        ]),
    )
}

// What a waiting dispatcher takes next.
enum NativeHttpServerTaken {
    Request(i64, V),
    Closed,
}

// The next request of a server, or None while it waits for one. Requests
// after the first of serveOnce are closed unanswered, as TS cancels them.
fn native_http_server_take(id: i64) -> Option<NativeHttpServerTaken> {
    native_http_server_host(|host| {
        let Some(entry) = host.servers.get_mut(&id) else {
            return Some(NativeHttpServerTaken::Closed);
        };
        loop {
            let mut queue = entry.shared.queue.lock().unwrap();
            let Some(incoming) = queue.incoming.pop_front() else {
                return queue.closed.then_some(NativeHttpServerTaken::Closed);
            };
            drop(queue);
            // A request its provider gave up before it was taken never runs.
            if incoming
                .progress
                .abandoned
                .load(std::sync::atomic::Ordering::Acquire)
            {
                continue;
            }
            if entry.once && entry.claimed {
                let _ = incoming.replies.send(NativeHttpServerReply::Destroy);
                continue;
            }
            entry.claimed = true;
            entry.running += 1;
            let request = native_http_server_request_value(&incoming);
            let head = incoming.method == "HEAD";
            let rid = host.next;
            host.next += 1;
            host.requests.insert(
                rid,
                NativeHttpServerRequest {
                    server: id,
                    head,
                    replies: incoming.replies,
                    progress: incoming.progress,
                    sent: 0,
                    started: false,
                    finished: false,
                },
            );
            return Some(NativeHttpServerTaken::Request(rid, request));
        }
    })
}

fn native_http_server_attach(rid: i64, task: usize) {
    native_http_server_host(|host| host.tasks.insert(task, rid));
}

// A request Fiber ended: answer what its handler did not. A Defect is
// reported, and answered with 500 when no response has started, as on the TS
// target's Bun host; a cancelled request closes its connection unanswered.
// Returns whether the Fiber handled a request: its Defect ends here, and does
// not reach the dispatcher that waits for it (spec 15.53).
fn native_http_server_task_ended(task: usize, outcome: &NativeOutcome) -> bool {
    native_http_server_host(|host| {
        let Some(rid) = host.tasks.remove(&task) else {
            return false;
        };
        let Some(request) = host.requests.remove(&rid) else {
            return true;
        };
        let defect = match outcome {
            Err(NativeExit::Defect(errors)) => Some(
                errors
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("; "),
            ),
            Err(NativeExit::Failure(_)) => {
                Some("HTTP server Handler<R, Never> produced an impossible typed failure".into())
            }
            _ => None,
        };
        // The request's resources can also fail after its whole response.
        if let Some(message) = &defect {
            eprintln!("native HTTP server: request handler failed: {message}");
        }
        if !request.finished {
            let reply = if defect.is_some() && !request.started {
                NativeHttpServerReply::Response {
                    status: 500,
                    headers: Vec::new(),
                    body: Some(Vec::new()),
                }
            } else {
                NativeHttpServerReply::Destroy
            };
            let _ = request.replies.send(reply);
        }
        if let Some(entry) = host.servers.get_mut(&request.server) {
            entry.running -= 1;
        }
        true
    })
}

fn native_http_server_status(status: &V) -> u16 {
    let V::Int(status) = status else {
        panic!("Rust ABI: expected an Int status")
    };
    if !(200..=599).contains(status) {
        panic!("HTTP server response status must be 200 through 599");
    }
    *status as u16
}

fn native_http_server_snapshot_header(header: &V) -> (String, String) {
    let (name, value) = (header.field("name"), header.field("value"));
    let (name, value) = (native_text(&name), native_text(&value));
    if !native_http_token(name)
        || value
            .chars()
            .any(|c| ((c as u32) < 0x20 && c != '\t') || c == '\x7f' || (c as u32) > 255)
    {
        panic!("HTTP header is invalid");
    }
    (name.to_lowercase(), value.to_owned())
}

fn native_http_server_header_list(headers: &V) -> Vec<(String, String)> {
    let V::Array(headers) = headers else {
        panic!("Rust ABI: expected an Array of headers")
    };
    headers
        .get()
        .iter()
        .map(native_http_server_snapshot_header)
        .collect()
}

fn native_http_server_headers_value(headers: &[(String, String)]) -> V {
    V::Array(Shared::new(
        headers
            .iter()
            .map(|(name, value)| native_http_server_header_value(name, value))
            .collect(),
    ))
}

// A response with whole bytes, or with the cursor of a streamed body.
fn native_http_server_response(status: &V, headers: &V, body: V, stream: V) -> V {
    let status = native_http_server_status(status);
    let headers = native_http_server_header_list(headers);
    V::adt(
        NATIVE_HTTP_SERVER_RESPONSE,
        native_http_record(vec![
            ("status", V::Int(status as i64)),
            ("headers", native_http_server_headers_value(&headers)),
            ("body", body),
            ("stream", stream),
        ]),
    )
}

fn native_http_server_with_content_type(headers: &V, value: &str) -> V {
    let V::Array(entries) = headers else {
        panic!("Rust ABI: expected an Array of headers")
    };
    if entries
        .get()
        .iter()
        .any(|entry| native_text(&entry.field("name")).eq_ignore_ascii_case("content-type"))
    {
        return headers.clone();
    }
    let mut extended = entries.get().clone();
    extended.push(native_http_server_header_value("content-type", value));
    V::Array(Shared::new(extended))
}

fn native_http_server_parts(response: &V) -> (u16, Vec<(String, String)>, V, V) {
    let response = native_http_inner(response, NATIVE_HTTP_SERVER_RESPONSE);
    let V::Int(status) = response.field("status") else {
        panic!("Rust ABI: expected an Int status")
    };
    let headers = native_http_server_header_list(&response.field("headers"));
    (
        status as u16,
        headers,
        response.field("body"),
        response.field("stream"),
    )
}

fn native_http_server_send(rid: i64, reply: NativeHttpServerReply) {
    native_http_server_host(|host| {
        let Some(request) = host.requests.get_mut(&rid) else {
            return;
        };
        match &reply {
            NativeHttpServerReply::Response { body, .. } => {
                request.started = true;
                request.finished = body.is_some();
            }
            NativeHttpServerReply::Chunk(_) => request.sent += 1,
            NativeHttpServerReply::End => {
                request.sent += 1;
                request.finished = true;
            }
            NativeHttpServerReply::Destroy => request.finished = true,
        }
        let _ = request.replies.send(reply);
    });
}

// Whether the connection has written all it was sent: Ok once it has, a
// cancellation once it cannot, or None while it is still writing.
fn native_http_server_acknowledged(rid: i64) -> Option<NativeOutcome> {
    native_http_server_host(|host| {
        let Some(request) = host.requests.get(&rid) else {
            return Some(Err(NativeExit::Cancelled));
        };
        let written = request
            .progress
            .written
            .load(std::sync::atomic::Ordering::Acquire);
        if written >= request.sent {
            Some(Ok(V::Unit))
        } else if request
            .progress
            .broken
            .load(std::sync::atomic::Ordering::Acquire)
        {
            Some(Err(NativeExit::Cancelled))
        } else {
            None
        }
    })
}

// The request Fibers whose external provider gave their request up.
fn native_http_server_tasks_to_cancel() -> Vec<usize> {
    native_http_server_host(|host| {
        host.tasks
            .iter()
            .filter(|(_, rid)| {
                host.requests.get(rid).is_some_and(|request| {
                    request
                        .progress
                        .abandoned
                        .swap(false, std::sync::atomic::Ordering::AcqRel)
                })
            })
            .map(|(task, _)| *task)
            .collect()
    })
}

fn native_http_server_drained(id: i64) -> bool {
    native_http_server_host(|host| {
        host.servers.get(&id).is_none_or(|entry| {
            // A whole response can still be on its way to the socket after
            // the handler exits. The connection worker wakes the runtime
            // after writing the response and removing its connection.
            entry.running == 0
                && entry
                    .shared
                    .queue
                    .lock()
                    .unwrap()
                    .connections
                    .values()
                    .all(|(_, handed)| !handed)
        })
    })
}

fn native_http_server_claimed(id: i64) -> bool {
    native_http_server_host(|host| host.servers.get(&id).map_or(true, |entry| entry.claimed))
}

// What a Fiber of the server waits for.
enum NativeHttpServerWait {
    // The next request, with the handler its Fiber runs.
    Accept(i64, V),
    // The connection to write what the request was sent.
    Acknowledge(i64),
    // Every request Fiber and its socket response to finish.
    Drained(i64),
    // serveOnce's first request.
    Claimed(i64),
}

const NATIVE_HTTP_SERVER_ACCEPT: i64 = 0;
const NATIVE_HTTP_SERVER_ACKNOWLEDGE: i64 = 1;
const NATIVE_HTTP_SERVER_DRAINED: i64 = 2;
const NATIVE_HTTP_SERVER_CLAIMED: i64 = 3;

impl NativeHttpServerWait {
    // Captures: the kind, the server or request, and the handler of Accept.
    fn new(captures: &[V]) -> Self {
        let (V::Int(kind), V::Int(id)) = (&captures[0], &captures[1]) else {
            panic!("Rust ABI: expected an HTTP server wait")
        };
        match *kind {
            NATIVE_HTTP_SERVER_ACCEPT => Self::Accept(*id, captures[2].clone()),
            NATIVE_HTTP_SERVER_ACKNOWLEDGE => Self::Acknowledge(*id),
            NATIVE_HTTP_SERVER_DRAINED => Self::Drained(*id),
            _ => Self::Claimed(*id),
        }
    }
}

fn native_http_server_wait(kind: i64, id: V, handler: V) -> V {
    V::effect(Instruction::HttpServerWait, vec![V::Int(kind), id, handler])
}

fn native_http_server_rid(value: &V) -> i64 {
    let V::Int(rid) = value else {
        panic!("Rust ABI: expected a request handle")
    };
    *rid
}

// Captures: the request and the cursor of its body.
// Ends a streamed response and waits for the connection to write the end.
fn native_http_server_end(rid: V) -> V {
    V::bind(
        V::leaf(vec![rid.clone()], |c, _| {
            native_http_server_send(native_http_server_rid(&c[0]), NativeHttpServerReply::End);
            Ok(V::Unit)
        }),
        V::fun(vec![rid], |c, _| {
            native_http_server_wait(NATIVE_HTTP_SERVER_ACKNOWLEDGE, c[0].clone(), V::Unit)
        }),
    )
}

fn native_http_server_pump(c: &[V]) -> V {
    V::bind(
        stream_pull(&c[1]),
        V::fun(c.to_vec(), |c, next| {
            if next.tagged("std/prelude::Nothing") {
                return native_http_server_end(c[0].clone());
            }
            V::bind(
                V::leaf(vec![c[0].clone(), next.payload()], |c, _| {
                    let bytes = native_bytes(&c[1]);
                    if bytes.is_empty() || bytes.len() > NATIVE_HTTP_SERVER_CHUNK_BYTES {
                        panic!(
                            "HTTP server response body chunks must contain 1 through 65536 bytes"
                        );
                    }
                    native_http_server_send(
                        native_http_server_rid(&c[0]),
                        NativeHttpServerReply::Chunk(bytes.to_vec()),
                    );
                    Ok(V::Unit)
                }),
                V::fun(c.to_vec(), |c, _| {
                    V::bind(
                        native_http_server_wait(
                            NATIVE_HTTP_SERVER_ACKNOWLEDGE,
                            c[0].clone(),
                            V::Unit,
                        ),
                        V::fun(c.to_vec(), |c, _| native_http_server_pump(c)),
                    )
                }),
            )
        }),
    )
}

// One request. The handler runs in its own scope; a whole response is sent
// after that scope closes, as TS releases the request before the provider
// writes it. A streamed body is written inside the scope, which then closes
// the body cursor and the request's other resources.
fn native_http_server_request_plan(rid: i64, request: V, handler: V) -> V {
    let handled = V::bind(
        native_stream_defer(vec![handler, request], |c, _| c[0].apply(c[1].clone())),
        V::fun(vec![V::Int(rid)], |c, response| {
            let (status, headers, _, stream) = native_http_server_parts(&response);
            if matches!(stream, V::Unit) {
                return stream_pure(response);
            }
            let rid = native_http_server_rid(&c[0]);
            native_http_server_send(
                rid,
                NativeHttpServerReply::Response {
                    status,
                    headers,
                    body: None,
                },
            );
            // Nothing reads a body that is not sent, and the stream may never
            // end, so it is not pulled. The request scope releases it.
            let bodiless = native_http_server_bodiless(status)
                || native_http_server_host(|host| {
                    host.requests.get(&rid).is_some_and(|request| request.head)
                });
            let body = if bodiless {
                native_http_server_end(c[0].clone())
            } else {
                native_http_server_pump(&[c[0].clone(), stream])
            };
            V::bind(body, V::fun(vec![], |_, _| stream_pure(V::Unit)))
        }),
    );
    V::bind(
        V::effect(Instruction::Scoped, vec![handled]),
        V::fun(vec![V::Int(rid)], |c, response| {
            if matches!(response, V::Unit) {
                return stream_pure(V::Unit);
            }
            V::leaf(vec![c[0].clone(), response], |c, _| {
                let (status, headers, body, _) = native_http_server_parts(&c[1]);
                native_http_server_send(
                    native_http_server_rid(&c[0]),
                    NativeHttpServerReply::Response {
                        status,
                        headers,
                        body: Some(native_bytes(&body).to_vec()),
                    },
                );
                Ok(V::Unit)
            })
        }),
    )
}

// The dispatcher Fiber: each request starts a Fiber it owns, so cancelling
// the dispatcher cancels them. Once the server closes, it waits for the
// running requests and their socket responses to finish.
fn native_http_server_dispatch(id: V, handler: V) -> V {
    V::bind(
        native_http_server_wait(NATIVE_HTTP_SERVER_ACCEPT, id.clone(), handler.clone()),
        V::fun(vec![id, handler], |c, more| {
            if more.boolean() {
                native_http_server_dispatch(c[0].clone(), c[1].clone())
            } else {
                native_http_server_wait(NATIVE_HTTP_SERVER_DRAINED, c[0].clone(), V::Unit)
            }
        }),
    )
}

fn native_http_server_handle_parts(handle: &V) -> (V, V) {
    let handle = native_http_inner(handle, NATIVE_HTTP_SERVER_HANDLE);
    (handle.field("server"), handle.field("dispatcher"))
}

// Closes a server, cancelling its running requests, and waits for them.
fn native_http_server_close_effect(handle: V) -> V {
    let (id, dispatcher) = native_http_server_handle_parts(&handle);
    V::bind(
        V::leaf(vec![id.clone()], |c, _| {
            native_http_server_close(native_http_server_rid(&c[0]), true);
            Ok(V::Unit)
        }),
        V::fun(vec![id, dispatcher], |c, _| {
            V::bind(
                native_operation("std/effect::interrupt", vec![c[1].clone()]),
                V::fun(vec![c[0].clone()], |c, _| {
                    let forget = |c: &[V], _: V| {
                        V::leaf(vec![c[0].clone()], |c, _| {
                            native_http_server_forget(native_http_server_rid(&c[0]));
                            Ok(V::Unit)
                        })
                    };
                    // An external provider closes its listener last, after
                    // the requests ended (spec 15.53).
                    match NATIVE_EXTERNAL_HTTP_SERVER.get() {
                        Some(start) => V::bind(
                            native_external_effect(start, vec![V::text("close"), c[0].clone()]),
                            V::fun(vec![c[0].clone()], forget),
                        ),
                        None => forget(c, V::Unit),
                    }
                }),
            )
        }),
    )
}

// Listens and starts the dispatcher in the current scope, which closes the
// server when it ends.
fn native_http_server_open(options: V, once: bool) -> V {
    let captures = vec![
        options.optional_field("hostname"),
        options.field("port"),
        V::Bool(once),
    ];
    let listen = match NATIVE_EXTERNAL_HTTP_SERVER.get() {
        Some(start) => {
            let mut arguments = vec![V::text("listen")];
            arguments.extend(captures);
            native_external_effect(start, arguments)
        }
        None => V::leaf(captures, native_http_server_listen),
    };
    let acquire = V::bind(
        listen,
        V::fun(vec![options.field("handler")], |c, id| {
            V::bind(
                native_operation(
                    "std/effect::fork",
                    vec![native_http_server_dispatch(id.clone(), c[0].clone())],
                ),
                V::fun(vec![id], |c, dispatcher| {
                    stream_pure(V::adt(
                        NATIVE_HTTP_SERVER_HANDLE,
                        native_http_record(vec![
                            ("server", c[0].clone()),
                            ("dispatcher", dispatcher),
                        ]),
                    ))
                }),
            )
        }),
    );
    V::effect(
        Instruction::AcquireRelease,
        vec![
            acquire,
            V::fun(vec![], |_, handle| native_http_server_close_effect(handle)),
        ],
    )
}

// serveOnce: the first request is served, then the server closes gracefully
// and waits for it. Its own scope closes the server if it is cancelled.
fn native_http_server_serve_once(options: V) -> V {
    V::effect(
        Instruction::Scoped,
        vec![V::bind(
            native_http_server_open(options, true),
            V::fun(vec![], |_, handle| {
                let (id, _) = native_http_server_handle_parts(&handle);
                V::bind(
                    native_http_server_wait(NATIVE_HTTP_SERVER_CLAIMED, id, V::Unit),
                    V::fun(vec![handle], |c, _| {
                        let (id, dispatcher) = native_http_server_handle_parts(&c[0]);
                        V::bind(
                            V::leaf(vec![id], |c, _| {
                                native_http_server_close(native_http_server_rid(&c[0]), false);
                                Ok(V::Unit)
                            }),
                            V::fun(vec![dispatcher], |c, _| {
                                V::bind(
                                    native_operation("std/effect::join", vec![c[0].clone()]),
                                    V::fun(vec![], |_, _| stream_pure(V::Unit)),
                                )
                            }),
                        )
                    }),
                )
            }),
        )],
    )
}

// An external std/http/server::HttpServer provider (spec 15.59). The
// provider owns the listener and writes the responses; its requests enter
// the same queue as the built-in host's, so the dispatcher, the request
// scopes, and the close order stay the runtime's.
thread_local! {
    static NATIVE_EXTERNAL_HTTP_SERVER: std::cell::Cell<Option<NativeExternalStart>> = const { std::cell::Cell::new(None) };
}

/// Runs `listen` and `close` through an external provider's start function.
/// It gets `listen` with the optional hostname, the port, and whether only
/// the first request is served, and answers with the server's number from
/// [`native_http_server_external_open`]; or `close` with that number, after
/// the server's requests ended.
pub fn native_use_external_http_server(start: NativeExternalStart) {
    NATIVE_EXTERNAL_HTTP_SERVER.set(Some(start));
}

/// Opens a server whose requests an external provider hands over through
/// the returned inlet. It runs on the runtime's thread.
pub fn native_http_server_external_open(once: bool) -> (i64, NativeHttpServerInlet) {
    let shared = std::sync::Arc::new(NativeHttpServerShared {
        queue: std::sync::Mutex::new(NativeHttpServerQueue::default()),
        runtime: std::thread::current(),
        once,
    });
    let id = native_http_server_host(|host| {
        let id = host.next;
        host.next += 1;
        host.servers.insert(
            id,
            NativeHttpServerEntry {
                shared: shared.clone(),
                stop: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
                acceptor: None,
                once,
                claimed: false,
                running: 0,
            },
        );
        id
    });
    (id, NativeHttpServerInlet { shared })
}

/// Forgets a server whose provider did not start it.
pub fn native_http_server_external_forget(id: i64) {
    native_http_server_forget(id);
}

/// Where an external provider's requests enter a server, from any thread.
#[derive(Clone)]
pub struct NativeHttpServerInlet {
    shared: std::sync::Arc<NativeHttpServerShared>,
}

impl NativeHttpServerInlet {
    /// Hands one request to the server's handler, or None once the server
    /// closed.
    pub fn offer(
        &self,
        method: String,
        url: String,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
    ) -> Option<NativeHttpServerExchange> {
        let (replies, received) = std::sync::mpsc::channel();
        let progress = std::sync::Arc::new(NativeHttpServerProgress::default());
        {
            let mut queue = self.shared.queue.lock().unwrap();
            if queue.closed {
                return None;
            }
            queue.incoming.push_back(NativeHttpServerIncoming {
                method,
                url,
                headers,
                body,
                replies,
                progress: progress.clone(),
            });
        }
        self.shared.runtime.unpark();
        Some(NativeHttpServerExchange {
            received: std::sync::Mutex::new(received),
            progress,
            runtime: self.shared.runtime.clone(),
        })
    }

    /// Takes no more requests and aborts the ones not taken yet, for a
    /// server whose `listen` did not succeed.
    pub fn close(&self) {
        let pending = {
            let mut queue = self.shared.queue.lock().unwrap();
            queue.closed = true;
            std::mem::take(&mut queue.incoming)
        };
        for incoming in pending {
            let _ = incoming.replies.send(NativeHttpServerReply::Destroy);
        }
    }
}

/// The handler's answer to a request.
pub enum NativeHttpServerAnswer {
    /// The status, the headers, and the whole body.
    Whole(u16, Vec<(String, String)>, Vec<u8>),
    /// The status and the headers; the body's chunks follow.
    Streamed(u16, Vec<(String, String)>),
    /// The request ended unanswered: it was cancelled, the server closed, or
    /// the handler failed after its response started.
    Aborted,
}

/// What follows a streamed answer.
pub enum NativeHttpServerChunk {
    Bytes(Vec<u8>),
    End,
    Aborted,
}

/// One request an external provider handed over, as a connection of the
/// built-in host sees it.
pub struct NativeHttpServerExchange {
    received: std::sync::Mutex<std::sync::mpsc::Receiver<NativeHttpServerReply>>,
    progress: std::sync::Arc<NativeHttpServerProgress>,
    runtime: std::thread::Thread,
}

impl NativeHttpServerExchange {
    /// Waits for the handler's answer.
    pub fn answer(&self) -> NativeHttpServerAnswer {
        match self.received.lock().unwrap().recv() {
            Ok(NativeHttpServerReply::Response {
                status,
                headers,
                body: Some(body),
            }) => NativeHttpServerAnswer::Whole(status, headers, body),
            Ok(NativeHttpServerReply::Response {
                status,
                headers,
                body: None,
            }) => NativeHttpServerAnswer::Streamed(status, headers),
            _ => NativeHttpServerAnswer::Aborted,
        }
    }

    /// Waits for the next chunk of a streamed answer.
    pub fn next(&self) -> NativeHttpServerChunk {
        match self.received.lock().unwrap().recv() {
            Ok(NativeHttpServerReply::Chunk(bytes)) => NativeHttpServerChunk::Bytes(bytes),
            Ok(NativeHttpServerReply::End) => NativeHttpServerChunk::End,
            _ => NativeHttpServerChunk::Aborted,
        }
    }

    /// The provider wrote the previous chunk or the end.
    pub fn written(&self) {
        self.progress
            .written
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        self.runtime.unpark();
    }

    /// The provider is done with the request; a runtime still waiting on a
    /// write sees it cannot finish, as when a built-in connection ends.
    pub fn done(&self) {
        self.progress
            .broken
            .store(true, std::sync::atomic::Ordering::Release);
        self.runtime.unpark();
    }

    /// The provider gave the request up before its end, such as when the
    /// client went away: its Fiber is cancelled, or never starts.
    pub fn abandon(&self) {
        self.progress
            .abandoned
            .store(true, std::sync::atomic::Ordering::Release);
        self.done();
    }
}

fn native_http_server_request_path(url: &str) -> &str {
    let after = url.find("://").map_or(0, |index| index + 3);
    let rest = &url[after..];
    let query_or_fragment = rest.find(['?', '#']).unwrap_or(rest.len());
    let Some(offset) = rest[..query_or_fragment].find('/') else {
        return "/";
    };
    &rest[offset..query_or_fragment]
}

pub fn native_http_server_operation(name: &str, arguments: Vec<V>) -> V {
    let a = &arguments;
    let request = |index: usize| native_http_inner(&a[index], NATIVE_HTTP_SERVER_REQUEST).clone();
    match name {
        "std/http/server::requestMethod" => request(0).field("method"),
        "std/http/server::requestUrl" => request(0).field("url"),
        "std/http/server::requestPath" => {
            let url = request(0).field("url");
            V::text(native_http_server_request_path(native_text(&url)))
        }
        "std/http/server::requestQuery" => {
            let url = request(0).field("url");
            let url = native_text(&url);
            match url.find('?') {
                None => V::adt("std/prelude::Nothing", V::Unit),
                Some(start) => {
                    let end = url[start + 1..]
                        .find('#')
                        .map_or(url.len(), |index| start + 1 + index);
                    V::adt("std/prelude::Just", V::text(&url[start + 1..end]))
                }
            }
        }
        "std/http/server::requestHeaders" => request(0).field("headers"),
        "std/http/server::requestHeaderValues" => {
            let normalized = native_text(&a[0]).to_lowercase();
            let V::Array(headers) = request(1).field("headers") else {
                panic!("Rust ABI: expected an Array of headers")
            };
            V::Array(Shared::new(
                headers
                    .get()
                    .iter()
                    .filter(|entry| native_text(&entry.field("name")).to_lowercase() == normalized)
                    .map(|entry| entry.field("value"))
                    .collect(),
            ))
        }
        "std/http/server::requestBody" => request(0).field("body"),
        "std/http/server::header" => {
            let header = native_http_record(vec![("name", a[0].clone()), ("value", a[1].clone())]);
            let (name, value) = native_http_server_snapshot_header(&header);
            native_http_server_header_value(&name, &value)
        }
        "std/http/server::emptyResponse" => {
            native_http_server_response(&a[0], &a[1], V::Bytes(Shared::new(Vec::new())), V::Unit)
        }
        "std/http/server::bytesResponse" => {
            native_http_server_response(&a[0], &a[1], a[2].clone(), V::Unit)
        }
        "std/http/server::textResponse" => native_http_server_response(
            &a[0],
            &native_http_server_with_content_type(&a[1], "text/plain; charset=utf-8"),
            V::Bytes(Shared::new(native_text(&a[2]).as_bytes().to_vec())),
            V::Unit,
        ),
        "std/http/server::jsonResponse" => native_http_server_response(
            &a[0],
            &native_http_server_with_content_type(&a[1], "application/json; charset=utf-8"),
            V::Bytes(Shared::new(native_text(&a[2]).as_bytes().to_vec())),
            V::Unit,
        ),
        // The body cursor is opened in the current scope, which closes it.
        "std/http/server::streamResponse" => V::bind(
            V::effect(
                Instruction::AcquireRelease,
                vec![
                    stream_open(&a[2]),
                    V::fun(vec![], |_, cursor| stream_close(&cursor)),
                ],
            ),
            V::fun(vec![a[0].clone(), a[1].clone()], |c, cursor| {
                V::leaf(vec![c[0].clone(), c[1].clone(), cursor], |c, _| {
                    Ok(native_http_server_response(
                        &c[0],
                        &c[1],
                        V::Bytes(Shared::new(Vec::new())),
                        c[2].clone(),
                    ))
                })
            }),
        ),
        "std/http/server::pureHandler" => V::fun(vec![a[0].clone()], |c, request| {
            native_stream_defer(vec![c[0].clone(), request], |c, _| {
                stream_pure(c[0].apply(c[1].clone()))
            })
        }),
        "std/http/server::recoverHandler" => V::fun(arguments.clone(), |c, request| {
            V::effect(
                Instruction::Recover,
                vec![
                    V::fun(vec![c[0].clone()], |c, error| {
                        native_stream_defer(vec![c[0].clone(), error], |c, _| {
                            stream_pure(c[0].apply(c[1].clone()))
                        })
                    }),
                    native_stream_defer(vec![c[1].clone(), request], |c, _| {
                        c[0].apply(c[1].clone())
                    }),
                ],
            )
        }),
        "std/http/server::errorMessage" => a[0].payload(),
        "std/http/server::listen" => native_http_server_open(a[0].clone(), false),
        "std/http/server::serveOnce" => native_http_server_serve_once(a[0].clone()),
        "std/http/server::close" => native_http_server_close_effect(a[0].clone()),
        _ => panic!("Rust ABI: unsupported std/http/server operation {name}"),
    }
}

#[cfg(test)]
mod http_server_tests {
    use super::*;

    fn headers(entries: &[(&str, &str)]) -> Vec<(String, String)> {
        entries
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect()
    }

    #[test]
    fn request_urls_come_from_the_host_header_and_the_target() {
        let host = headers(&[("host", "127.0.0.1:8080")]);
        assert_eq!(
            native_http_server_url("/a/../b?q=1 2", &host).as_deref(),
            Some("http://127.0.0.1:8080/b?q=1%202")
        );
        assert_eq!(
            native_http_server_url("*", &host).as_deref(),
            Some("http://127.0.0.1:8080/*")
        );
        assert_eq!(
            native_http_server_url("http://example.com/x", &host).as_deref(),
            Some("http://example.com/x")
        );
        assert_eq!(
            native_http_server_url("/", &[]).as_deref(),
            Some("http://localhost/")
        );
        assert_eq!(
            native_http_server_url("/", &headers(&[("host", "a/b")])),
            None
        );
        assert_eq!(
            native_http_server_url("/", &headers(&[("host", "user@a")])),
            None
        );
    }

    #[test]
    fn response_header_values_are_trimmed_and_written_as_one_byte_a_character() {
        assert_eq!(
            native_http_server_head(200, &headers(&[("x-a", " \té b\t ")]), None, false),
            b"HTTP/1.1 200 OK\r\nx-a: \xe9 b\r\nconnection: close\r\n\r\n"
        );
    }

    #[test]
    fn request_headers_are_listed_as_fetch_lists_them() {
        assert_eq!(
            native_http_server_fetch_headers(headers(&[
                ("x-b", "1"),
                ("set-cookie", "a=1"),
                ("x-a", "2"),
                ("x-b", "3"),
                ("set-cookie", "b=2"),
                ("cookie", "c=3"),
                ("cookie", "d=4"),
            ])),
            headers(&[
                ("cookie", "c=3; d=4"),
                ("set-cookie", "a=1"),
                ("set-cookie", "b=2"),
                ("x-a", "2"),
                ("x-b", "1, 3"),
            ])
        );
        assert_eq!(native_http_server_method("get".into()), "GET");
        assert_eq!(native_http_server_method("patch".into()), "patch");
    }

    #[test]
    fn a_connection_ends_the_wait_for_one() {
        use std::net::{TcpListener, TcpStream};
        use std::time::{Duration, Instant};

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let empty = listener.accept().unwrap_err();

        // Without a connection the wait lasts its full time.
        let start = Instant::now();
        native_server_accept_wait(&listener, &empty);
        assert!(start.elapsed() >= Duration::from_millis(3));

        // A connection that is there already needs no wait. One slow turn of
        // a busy host does not matter, so the fastest of them counts.
        let _client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let fastest = (0..20)
            .map(|_| {
                let start = Instant::now();
                native_server_accept_wait(&listener, &empty);
                start.elapsed()
            })
            .min()
            .unwrap();
        assert!(fastest < Duration::from_millis(2), "{fastest:?}");

        // Another error may last while a connection is there.
        let start = Instant::now();
        native_server_accept_wait(&listener, &std::io::Error::other("no files left"));
        assert!(start.elapsed() >= Duration::from_millis(3));
    }

    #[test]
    fn serve_once_waits_for_the_connection_after_the_handler_exits() {
        use std::net::{TcpListener, TcpStream};

        let (server, inlet) = native_http_server_external_open(true);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let _client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (socket, _) = listener.accept().unwrap();

        // The handler sent its response and exited, but the connection still
        // has to write the response before the scope forcibly closes it.
        inlet
            .shared
            .queue
            .lock()
            .unwrap()
            .connections
            .insert(0, (socket, true));
        native_http_server_close(server, false);
        assert!(!native_http_server_drained(server));

        inlet.shared.forget_connection(0);
        assert!(native_http_server_drained(server));
        native_http_server_forget(server);
    }

    #[test]
    fn chunked_request_bodies_are_bounded() {
        let mut body = std::io::Cursor::new(b"3\r\nabc\r\n1;x\r\nd\r\n0\r\nx: 1\r\n\r\n".to_vec());
        assert!(matches!(
            native_http_server_read_chunked(&mut body),
            Ok(bytes) if bytes == b"abcd"
        ));
        let mut large = std::io::Cursor::new(b"800001\r\n".to_vec());
        assert!(matches!(
            native_http_server_read_chunked(&mut large),
            Err(NativeHttpServerRead::TooLarge)
        ));
        let mut invalid = std::io::Cursor::new(b"zz\r\n".to_vec());
        assert!(matches!(
            native_http_server_read_chunked(&mut invalid),
            Err(NativeHttpServerRead::Invalid)
        ));
    }

    #[test]
    fn snapshot_header_rejects_non_token_names_and_control_values() {
        let make = |name: &str, value: &str| {
            V::Record(Shared::new(Fields::from([
                ("name".into(), V::text(name)),
                ("value".into(), V::text(value)),
            ])))
        };
        assert_eq!(
            native_http_server_snapshot_header(&make("X-Test", "a\tb")),
            ("x-test".to_owned(), "a\tb".to_owned())
        );
        for (name, value) in [
            ("", "ok"),
            ("bad name", "ok"),
            ("bad:name", "ok"),
            ("X\x01", "ok"),
            ("X-Test", "a\x00b"),
            ("X-Test", "a\x01b"),
            ("X-Test", "a\x7fb"),
            ("X-Test", "a\u{100}b"),
        ] {
            let panicked =
                std::panic::catch_unwind(|| native_http_server_snapshot_header(&make(name, value)))
                    .is_err();
            assert!(panicked, "expected panic for ({name:?}, {value:?})");
        }
    }

    #[test]
    fn validates_explicit_hostname_and_normalizes_empty_request_path() {
        for bad in [
            "",
            " 127.0.0.1",
            "localhost ",
            "localhost\u{feff}",
            "\u{feff}localhost",
            "local host",
            "127.0.0.1\0bad",
            "local\r\nhost",
            "127.0.0.1\thost",
            "host\x7fname",
        ] {
            let Err(NativeExit::Defect(defects)) = native_http_server_validate_hostname(bad) else {
                panic!("expected Defect for invalid hostname {bad:?}");
            };
            assert_eq!(defects[0].value, "HTTP server options are invalid");
        }
        assert!(native_http_server_validate_hostname("127.0.0.1").is_ok());
        // JS `String.prototype.trim()` does not treat U+0085 as whitespace.
        assert!(native_http_server_validate_hostname("127.0.0.1\u{85}").is_ok());

        assert_eq!(native_http_server_request_path("http://example.com"), "/");
        assert_eq!(
            native_http_server_request_path("http://example.com?a=1/b"),
            "/"
        );
        assert_eq!(
            native_http_server_request_path("http://example.com#frag"),
            "/"
        );
        assert_eq!(
            native_http_server_request_path("http://example.com/api/v1?x=2#h"),
            "/api/v1"
        );
    }
}
