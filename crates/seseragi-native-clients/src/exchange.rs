use crate::http1::{read_events, After, Event, ReadError, CHUNK_BYTES};
use crate::pool::{Connection, Pool};
use crate::transport::{self, Line, OpenError, Target, Transport};
use rustls::ClientConfig;
use seseragi_provider_abi::{
    Attachment, AttachmentItem, Provider, ProviderError, Registration, Sink, Value,
};
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};

pub fn http_client_provider() -> Provider {
    provider(transport::bundled_roots)
}

pub(crate) fn provider(config: fn() -> Arc<ClientConfig>) -> Provider {
    let pool = Arc::new(Pool::default());
    Provider::new().subscription_with_attachment("exchange", move |request, body, sink| {
        start(request, body, sink, config, pool.clone())
    })
}

/// What the consumer and the worker of one exchange share.
#[derive(Default)]
struct Control {
    demand: Mutex<u64>,
    changed: Condvar,
    line: Arc<Line>,
}

impl Control {
    fn stopped(&self) -> bool {
        self.line.stopped()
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
            self.line.stop();
        }
        self.changed.notify_all();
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

fn start(
    request: Value,
    body: Attachment,
    sink: Sink,
    config: fn() -> Arc<ClientConfig>,
    pool: Arc<Pool>,
) -> Result<Registration, ProviderError> {
    let control = Arc::new(Control::default());
    let (worker_control, worker_body) = (control.clone(), body.clone());
    let worker = std::thread::Builder::new()
        .name("seseragi-http".into())
        .spawn(move || {
            run(
                &request,
                &worker_body,
                &sink,
                &worker_control,
                config,
                &pool,
            )
        })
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

/// Runs one exchange. The connection is closed or in the pool before the last
/// event, so a consumer that sees the end sees a released connection.
fn run(
    request: &Value,
    body: &Attachment,
    sink: &Sink,
    control: &Arc<Control>,
    config: fn() -> Arc<ClientConfig>,
    pool: &Arc<Pool>,
) {
    let mut input = None;
    let result = exchange(request, body, sink, control, config, pool, &mut input);
    control.line.disconnect();
    body.close();
    // The body's own failure decides the result over a broken connection.
    let failed = input.and_then(|writer| writer.join().ok()?.err());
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

type Output = Box<dyn Write + Send>;
/// The thread that sends the request. It returns the failure of the body, or
/// the writer if everything was sent.
type Writer = std::thread::JoinHandle<Result<Option<Output>, Value>>;

fn exchange(
    request: &Value,
    body: &Attachment,
    sink: &Sink,
    control: &Arc<Control>,
    config: fn() -> Arc<ClientConfig>,
    pool: &Arc<Pool>,
    input: &mut Option<Writer>,
) -> Result<(), Failure> {
    let request = read_request(request)?;
    let (head, chunked) = request_head(&request);
    let repeatable = is_repeatable(&request);
    let written = Arc::new(AtomicBool::new(repeatable));
    let mut output = None;
    let mut reader = if repeatable {
        let (reader, writer) = send_repeatable(&request, &head, control, config, pool)?;
        output = writer;
        reader
    } else {
        let Transport { reader, mut writer } = open(&request.target, control, config)?;
        // The request is sent on its own thread, so a final response that
        // arrives before the body ends (such as 413) is still read.
        let (body, control, written) = (body.clone(), control.clone(), written.clone());
        *input = Some(
            std::thread::Builder::new()
                .name("seseragi-http-body".into())
                .spawn(move || {
                    if let Some(failed) = send(&mut writer, &head, &body, chunked, &written) {
                        control.line.disconnect();
                        return Err(failed);
                    }
                    Ok(written.load(Ordering::Acquire).then_some(writer))
                })
                .map_err(Failure::connection)?,
        );
        BufReader::with_capacity(CHUNK_BYTES, reader)
    };
    // The body may end just as its writing is stopped, so `written` alone does
    // not tell whether the connection can still send.
    let mut half_closed = false;
    let read = read_events(
        &mut reader,
        request.method == "HEAD",
        // A finished request is left alone, since some servers close on a
        // half-closed connection.
        &mut || {
            if !written.load(Ordering::Acquire) {
                half_closed = true;
                control.line.stop_writing();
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
        Ok(After::Keep(offered)) if !half_closed && written.load(Ordering::Acquire) => {
            // The thread has nothing left to do, so this does not wait.
            if let Some(writer) = input.take() {
                output = writer.join().ok().and_then(Result::ok).flatten();
            }
            // Bytes after the response would be taken for the next one.
            if let (Some(writer), true) = (output, reader.buffer().is_empty()) {
                if let Some(stream) = control.line.release() {
                    let transport = Transport {
                        reader: reader.into_inner(),
                        writer,
                    };
                    let connection = Connection { stream, transport };
                    pool.put(&request.target, connection, offered);
                }
            }
            Ok(())
        }
        Ok(_) => Ok(()),
        Err(_) if control.stopped() => Err(Failure::Stopped),
        Err(ReadError::Stopped) => Err(Failure::Stopped),
        Err(ReadError::Io(error)) => Err(Failure::connection(error)),
        Err(ReadError::Protocol(message)) => Err(Failure::Http("HttpProtocolFailure", message)),
    }
}

fn open(
    target: &Target,
    control: &Control,
    config: fn() -> Arc<ClientConfig>,
) -> Result<Transport, Failure> {
    control
        .line
        .open(target, config)
        .map_err(|error| match error {
            OpenError::Stopped => Failure::Stopped,
            OpenError::Dns(message) => Failure::Http("HttpDnsFailure", message),
            OpenError::Connection(message) => Failure::connection(message),
            OpenError::Tls(message) | OpenError::CertificateName(message) => {
                Failure::Http("HttpTlsFailure", message)
            }
        })
}

/// Whether the request may be sent a second time when a connection from the
/// pool turns out to be closed: a GET or HEAD without a body.
fn is_repeatable(request: &Request) -> bool {
    matches!(request.method.as_str(), "GET" | "HEAD")
        && request.known_length == Some(0)
        && !request
            .headers
            .iter()
            .any(|(name, _)| matches!(name.as_str(), "content-length" | "transfer-encoding"))
}

/// Sends a request without a body, on a connection from the pool if there is
/// one. If that ends before the first byte of a response, the request goes to
/// a new connection. The writer is there if the whole request was sent.
#[allow(clippy::type_complexity)]
fn send_repeatable(
    request: &Request,
    head: &[u8],
    control: &Control,
    config: fn() -> Arc<ClientConfig>,
    pool: &Pool,
) -> Result<(BufReader<Box<dyn Read + Send>>, Option<Output>), Failure> {
    if let Some(connection) = pool.take(&request.target) {
        let Connection { stream, transport } = connection;
        match control.line.keep(&stream) {
            Ok(()) => {
                let mut writer = transport.writer;
                let sent = writer.write_all(head).is_ok();
                let mut reader = BufReader::with_capacity(CHUNK_BYTES, transport.reader);
                if answers(&mut reader) {
                    return Ok((reader, sent.then_some(writer)));
                }
                control.line.disconnect();
            }
            Err(OpenError::Stopped) => return Err(Failure::Stopped),
            Err(_) => {}
        }
        if control.stopped() {
            return Err(Failure::Stopped);
        }
    }
    let Transport { reader, mut writer } = open(&request.target, control, config)?;
    // A write that fails is left to the reader, which reports the state of
    // the connection.
    let sent = writer.write_all(head).is_ok();
    Ok((
        BufReader::with_capacity(CHUNK_BYTES, reader),
        sent.then_some(writer),
    ))
}

/// Waits for the first byte of a response; `false` if the connection ended.
fn answers(reader: &mut impl BufRead) -> bool {
    loop {
        match reader.fill_buf() {
            Ok(bytes) => return !bytes.is_empty(),
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(_) => return false,
        }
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
    head.extend(b"\r\n");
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
        target: transport::target(&text(value.field("url"))?)
            .ok_or_else(|| Failure::Http("HttpProtocolFailure", "invalid HTTP URL".into()))?,
    })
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
