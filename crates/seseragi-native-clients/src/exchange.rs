use crate::http1::{read_events, Event, ReadError, CHUNK_BYTES};
use crate::transport::{self, Transport};
use rustls::ClientConfig;
use seseragi_provider_abi::{
    Attachment, AttachmentItem, Provider, ProviderError, Registration, Sink, Value,
};
use std::io::{BufReader, Write};
use std::net::{Shutdown, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::time::Duration;

pub fn http_client_provider() -> Provider {
    provider(transport::bundled_roots)
}

pub(crate) fn provider(config: fn() -> Arc<ClientConfig>) -> Provider {
    Provider::new().subscription_with_attachment("exchange", move |request, body, sink| {
        start(request, body, sink, config)
    })
}

/// What the consumer and the worker of one exchange share.
#[derive(Default)]
struct Control {
    demand: Mutex<u64>,
    changed: Condvar,
    stopped: AtomicBool,
    connection: Mutex<Option<TcpStream>>,
}

impl Control {
    fn stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }

    /// Waits until the consumer asks for an event; `false` once it stopped.
    fn take(&self) -> bool {
        let mut demand = self.demand.lock().unwrap();
        while *demand == 0 && !self.stopped() {
            demand = self.changed.wait(demand).unwrap();
        }
        *demand = demand.saturating_sub(1);
        !self.stopped()
    }

    fn add(&self, count: u64) {
        let mut demand = self.demand.lock().unwrap();
        *demand = demand.saturating_add(count);
        self.changed.notify_all();
    }

    fn stop(&self) {
        {
            let _demand = self.demand.lock().unwrap();
            self.stopped.store(true, Ordering::Release);
        }
        self.changed.notify_all();
        self.disconnect();
    }

    /// Keeps the connection for `stop`, or refuses it when that came first.
    fn connected(&self, stream: &TcpStream) -> Result<(), Failure> {
        let shared = stream.try_clone().map_err(Failure::connection)?;
        *self.connection.lock().unwrap() = Some(shared);
        if self.stopped() {
            self.disconnect();
            return Err(Failure::Stopped);
        }
        Ok(())
    }

    fn disconnect(&self) {
        if let Some(stream) = self.connection.lock().unwrap().as_ref() {
            transport::shut_down(stream);
        }
    }

    fn stop_writing(&self) {
        if let Some(stream) = self.connection.lock().unwrap().as_ref() {
            let _ = stream.shutdown(Shutdown::Write);
        }
    }
}

enum Failure {
    /// A tag of `HttpError` and its message.
    Http(&'static str, String),
    /// The request does not have the shape of the Contract.
    Defect(String),
    Stopped,
}

impl Failure {
    fn connection(error: impl ToString) -> Self {
        Self::Http("HttpConnectionFailure", error.to_string())
    }
}

struct Request {
    method: String,
    headers: Vec<(String, String)>,
    known_length: Option<i64>,
    target: Target,
}

pub(crate) struct Target {
    pub(crate) https: bool,
    pub(crate) host: String,
    pub(crate) port: u16,
    pub(crate) authority: String,
    pub(crate) path: String,
}

fn start(
    request: Value,
    body: Attachment,
    sink: Sink,
    config: fn() -> Arc<ClientConfig>,
) -> Result<Registration, ProviderError> {
    let control = Arc::new(Control::default());
    let (worker_control, worker_body) = (control.clone(), body.clone());
    let worker = std::thread::Builder::new()
        .name("seseragi-http".into())
        .spawn(move || run(&request, &worker_body, &sink, &worker_control, config))
        .map_err(|error| ProviderError::new(format!("cannot start HTTP worker: {error}")))?;
    let demanded = control.clone();
    Ok(Registration::new(
        move |count| demanded.add(count),
        move || {
            control.stop();
            body.close();
            let _ = worker.join();
        },
    ))
}

/// Runs one exchange. The connection is closed before the last event, so a
/// consumer that sees the end sees a released connection.
fn run(
    request: &Value,
    body: &Attachment,
    sink: &Sink,
    control: &Arc<Control>,
    config: fn() -> Arc<ClientConfig>,
) {
    let mut input = None;
    let result = exchange(request, body, sink, control, config, &mut input);
    control.disconnect();
    body.close();
    // The body's own failure decides the result over a broken connection.
    let failed = input.and_then(|writer| writer.join().ok().flatten());
    match (result, failed) {
        (Ok(()), _) => sink.complete(),
        (Err(Failure::Stopped), None) => false,
        (Err(_), Some(error)) => sink.failure(Value::variant("HttpRequestBodyFailure", error)),
        (Err(Failure::Http(tag, message)), None) => {
            sink.failure(Value::variant(tag, Value::String(message)))
        }
        (Err(Failure::Defect(message)), None) => sink.defect(ProviderError::new(message)),
    };
}

/// The thread that sends the request; it returns the failure of the body.
type Writer = std::thread::JoinHandle<Option<Value>>;

fn exchange(
    request: &Value,
    body: &Attachment,
    sink: &Sink,
    control: &Arc<Control>,
    config: fn() -> Arc<ClientConfig>,
    input: &mut Option<Writer>,
) -> Result<(), Failure> {
    let request = read_request(request)?;
    let stream = connect(&request.target, control)?;
    // Each write is a whole record or frame, so waiting to join them only
    // delays it.
    let _ = stream.set_nodelay(true);
    control.connected(&stream)?;
    let opened = if request.target.https {
        transport::tls(&stream, &request.target.host, config)
            .map_err(|message| Failure::Http("HttpTlsFailure", message))
    } else {
        transport::plain(&stream).map_err(Failure::connection)
    };
    let Transport { reader, mut writer } = match opened {
        Err(_) if control.stopped() => return Err(Failure::Stopped),
        opened => opened?,
    };
    let (head, chunked) = request_head(&request);
    let written = Arc::new(AtomicBool::new(false));
    // The request is sent on its own thread, so a final response that arrives
    // before the body ends (such as 413) is still read.
    *input = Some({
        let (body, control, written) = (body.clone(), control.clone(), written.clone());
        std::thread::Builder::new()
            .name("seseragi-http-body".into())
            .spawn(move || {
                let failed = send(&mut writer, &head, &body, chunked, &written);
                if failed.is_some() {
                    control.disconnect();
                }
                failed
            })
            .map_err(Failure::connection)?
    });
    let mut reader = BufReader::with_capacity(CHUNK_BYTES, reader);
    let read = read_events(
        &mut reader,
        request.method == "HEAD",
        // A finished request is left alone, since some servers close on a
        // half-closed connection.
        &mut || {
            if !written.load(Ordering::Acquire) {
                control.stop_writing();
                body.close();
            }
        },
        &mut |event| {
            if control.take() && sink.next(event_value(event)) {
                Ok(())
            } else {
                Err(ReadError::Stopped)
            }
        },
    );
    match read {
        Ok(()) => Ok(()),
        Err(_) if control.stopped() => Err(Failure::Stopped),
        Err(ReadError::Stopped) => Err(Failure::Stopped),
        Err(ReadError::Io(error)) => Err(Failure::connection(error)),
        Err(ReadError::Protocol(message)) => Err(Failure::Http("HttpProtocolFailure", message)),
    }
}

/// Sends the head and the body. A write that fails ends quietly: the reader
/// reports the state of the connection.
fn send(
    writer: &mut dyn Write,
    head: &[u8],
    body: &Attachment,
    chunked: bool,
    written: &AtomicBool,
) -> Option<Value> {
    writer.write_all(head).ok()?;
    loop {
        match body.next() {
            AttachmentItem::Value(Value::Bytes(bytes)) if chunked => {
                let mut frame = format!("{:x}\r\n", bytes.len()).into_bytes();
                frame.extend_from_slice(&bytes);
                frame.extend_from_slice(b"\r\n");
                writer.write_all(&frame).ok()?;
            }
            AttachmentItem::Value(Value::Bytes(bytes)) => writer.write_all(&bytes).ok()?,
            AttachmentItem::Value(_) => return None,
            AttachmentItem::Failure(error) => return Some(error),
            // Without its end, the server sees that the body was cut.
            AttachmentItem::End if body.is_closed() => return None,
            AttachmentItem::End => {
                if chunked {
                    writer.write_all(b"0\r\n\r\n").ok()?;
                }
                written.store(true, Ordering::Release);
                return None;
            }
        }
    }
}

fn request_head(request: &Request) -> (Vec<u8>, bool) {
    let mut head = format!(
        "{} {} HTTP/1.1\r\nhost: {}\r\n",
        request.method, request.target.path, request.target.authority
    )
    .into_bytes();
    // Header values are Latin-1, as the TS hosts write them.
    for (name, value) in &request.headers {
        head.extend(name.bytes());
        head.extend(b": ");
        head.extend(value.chars().map(|character| character as u32 as u8));
        head.extend(b"\r\n");
    }
    let declared = request
        .headers
        .iter()
        .any(|(name, _)| name == "content-length");
    let mut chunked = false;
    match request.known_length {
        _ if declared => {}
        Some(length) => head.extend(format!("content-length: {length}\r\n").bytes()),
        None => {
            chunked = true;
            head.extend(b"transfer-encoding: chunked\r\n");
        }
    }
    head.extend(b"connection: close\r\n\r\n");
    (head, chunked)
}

fn read_request(value: &Value) -> Result<Request, Failure> {
    let invalid = || Failure::Defect("expected a ClientStreamRequest".into());
    let text = |value: Option<&Value>| match value {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    };
    let Some(Value::Array(entries)) = value.field("headers") else {
        return Err(invalid());
    };
    let headers = entries
        .iter()
        .map(|entry| Ok((text(entry.field("name"))?, text(entry.field("value"))?)))
        .collect::<Result<_, Failure>>()?;
    let known_length = match value.field("hasKnownLength") {
        Some(Value::Bool(false)) => None,
        Some(Value::Bool(true)) => Some(
            value
                .field("knownLength")
                .and_then(Value::as_int)
                .ok_or_else(invalid)?,
        ),
        _ => return Err(invalid()),
    };
    Ok(Request {
        method: text(value.field("method"))?,
        headers,
        known_length,
        target: target(&text(value.field("url"))?)
            .ok_or_else(|| Failure::Http("HttpProtocolFailure", "invalid HTTP URL".into()))?,
    })
}

pub(crate) fn target(url: &str) -> Option<Target> {
    let (https, default_port, rest) = match url.strip_prefix("https://") {
        Some(rest) => (true, 443, rest),
        None => (false, 80, url.strip_prefix("http://")?),
    };
    // `parseUrl` rejects every fragment; a fragment is never sent.
    let rest = rest.split('#').next().unwrap_or("");
    let end = rest.find(['/', '?']).unwrap_or(rest.len());
    let (authority, path) = rest.split_at(end);
    let (host, port) = match authority.strip_prefix('[') {
        Some(rest) => {
            let (host, port) = rest.split_once(']')?;
            (host, port.strip_prefix(':'))
        }
        None => match authority.rsplit_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (authority, None),
        },
    };
    Some(Target {
        https,
        host: host.into(),
        port: port
            .and_then(|port| port.parse().ok())
            .unwrap_or(default_port),
        authority: authority.into(),
        path: if path.starts_with('/') {
            path.into()
        } else {
            format!("/{path}")
        },
    })
}

/// Connects on another thread, since name resolution and connecting block in
/// the OS. After a stop no further attempt starts, and a connection that
/// still opens is dropped unused.
fn connect(target: &Target, control: &Arc<Control>) -> Result<TcpStream, Failure> {
    let (connected, connecting) = mpsc::channel();
    let (host, port, connector) = (target.host.clone(), target.port, control.clone());
    std::thread::spawn(move || {
        let attempt = || {
            let dns = |message| Failure::Http("HttpDnsFailure", message);
            let addresses = (host.as_str(), port)
                .to_socket_addrs()
                .map_err(|error| dns(error.to_string()))?;
            let mut last = None;
            for address in addresses {
                if connector.stopped() {
                    return Err(Failure::Stopped);
                }
                match TcpStream::connect(address) {
                    Ok(stream) => return Ok(stream),
                    Err(error) => last = Some(error),
                }
            }
            Err(match last {
                Some(error) => Failure::connection(error),
                None => dns(format!("no address for {host}")),
            })
        };
        let _ = connected.send(attempt());
    });
    loop {
        if control.stopped() {
            return Err(Failure::Stopped);
        }
        match connecting.recv_timeout(Duration::from_millis(20)) {
            Ok(result) => return result,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err(Failure::connection(
                    "connection attempt ended without a result",
                ))
            }
        }
    }
}

fn header_values(headers: Vec<(String, String)>) -> Value {
    Value::Array(
        headers
            .into_iter()
            .map(|(name, value)| {
                Value::record([
                    ("name", Value::String(name)),
                    ("value", Value::String(value)),
                ])
            })
            .collect(),
    )
}

fn event_value(event: Event) -> Value {
    match event {
        Event::Head {
            informational,
            minor,
            status,
            headers,
        } => Value::variant(
            if informational {
                "InformationalResponse"
            } else {
                "ResponseStarted"
            },
            Value::record([
                (
                    "version",
                    Value::variant(if minor == 0 { "Http1_0" } else { "Http1_1" }, Value::Unit),
                ),
                ("status", Value::Int(status.into())),
                ("headers", header_values(headers)),
            ]),
        ),
        Event::Chunk(bytes) => Value::variant("ResponseBodyChunk", Value::Bytes(bytes)),
        Event::Trailers(headers) => Value::variant("ResponseTrailers", header_values(headers)),
    }
}
