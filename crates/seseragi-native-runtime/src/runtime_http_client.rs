// HTTP/1.1 parts the HTTP server, the WebSocket client and the external HTTP
// client share. The HTTP client itself is a provider crate (spec 15.55).

const NATIVE_HTTP_CHUNK_BYTES: usize = 64 * 1024;
const NATIVE_HTTP_HEAD_BYTES: usize = 16 * 1024;

fn native_http_failure(tag: &'static str, message: &str) -> NativeExit {
    NativeExit::failure(V::adt(tag, V::text(message)))
}

// The Content-Length a request declares, checked before anything is sent.
fn native_http_declared(headers: &[(String, String)]) -> Result<Option<i64>, NativeExit> {
    let values: Vec<_> = headers
        .iter()
        .filter(|(name, _)| name == "content-length")
        .collect();
    let Some((_, value)) = values.first() else {
        return Ok(None);
    };
    let digits = values.len() == 1
        && !value.is_empty()
        && value.bytes().all(|b| b.is_ascii_digit())
        && (value == "0" || !value.starts_with('0'));
    if !digits {
        return Err(native_http_failure(
            "std/http::HttpProtocolFailure",
            "invalid Content-Length header",
        ));
    }
    match value.parse::<i64>() {
        Ok(declared) if declared <= 9_007_199_254_740_991 => Ok(Some(declared)),
        _ => Err(native_http_failure(
            "std/http::HttpProtocolFailure",
            "Content-Length exceeds the safe integer range",
        )),
    }
}

fn native_http_length_mismatch(declared: i64, actual: i64) -> V {
    V::adt(
        "std/http::HttpRequestLengthMismatch",
        native_http_record(vec![
            ("declared", V::Int(declared)),
            ("actual", V::Int(actual)),
        ]),
    )
}

// The Content-Length a request declares must match its body, as on TS.
fn native_http_declared_length(
    headers: &[(String, String)],
    actual: usize,
) -> Result<(), NativeExit> {
    match native_http_declared(headers)? {
        Some(declared) if declared != actual as i64 => Err(NativeExit::failure(
            native_http_length_mismatch(declared, actual as i64),
        )),
        _ => Ok(()),
    }
}

struct NativeHttpTarget {
    https: bool,
    host: String,
    port: u16,
    authority: String,
    path: String,
}

#[derive(Debug, PartialEq, Eq)]
enum NativeHttpConnectError {
    Dns(String),
    Tls(String),
    Connection(String),
    Cancelled,
}

trait NativeHttpShutdown: Send + Sync {
    fn shutdown_both(&self) -> std::io::Result<()>;
}

impl NativeHttpShutdown for std::net::TcpStream {
    fn shutdown_both(&self) -> std::io::Result<()> {
        self.shutdown(std::net::Shutdown::Both)
    }
}

struct NativeHttpTransport {
    reader: Box<dyn std::io::Read + Send>,
    writer: Box<dyn std::io::Write + Send>,
    shutdown: std::sync::Arc<dyn NativeHttpShutdown>,
}

fn native_http_target(url: &str) -> Option<NativeHttpTarget> {
    let (https, default_port, rest) = if let Some(rest) = url.strip_prefix("https://") {
        (true, 443, rest)
    } else if let Some(rest) = url.strip_prefix("http://") {
        (false, 80, rest)
    } else {
        return None;
    };
    // `parseUrl` rejects every fragment; a fragment is never sent.
    let rest = rest.split('#').next().unwrap_or("");
    let end = rest.find(['/', '?']).unwrap_or(rest.len());
    let (authority, path) = rest.split_at(end);
    let (host, port) = if let Some(close) = authority.find(']') {
        let port = authority[close + 1..].strip_prefix(':');
        (&authority[1..close], port)
    } else {
        match authority.rfind(':') {
            Some(colon) => (&authority[..colon], Some(&authority[colon + 1..])),
            None => (authority, None),
        }
    };
    Some(NativeHttpTarget {
        https,
        host: host.into(),
        port: port
            .and_then(|port| port.parse().ok())
            .unwrap_or(default_port),
        authority: authority.into(),
        path: if path.is_empty() {
            "/".into()
        } else if path.starts_with('?') {
            format!("/{path}")
        } else {
            path.into()
        },
    })
}

fn native_http_connect_tcp(
    target: &NativeHttpTarget,
    cancelled: &std::sync::Arc<std::sync::atomic::AtomicBool>,
) -> Result<std::net::TcpStream, NativeHttpConnectError> {
    let is_cancelled = || cancelled.load(std::sync::atomic::Ordering::Acquire);
    let (connected, connecting) = std::sync::mpsc::channel();
    let (host, port) = (target.host.clone(), target.port);
    let connector_cancelled = cancelled.clone();
    std::thread::spawn(move || {
        // After cancellation no further lookup or attempt starts. An attempt
        // already blocked in the OS ends at the OS connect timeout, and its
        // connection, if any, is dropped unused.
        let stopped = || connector_cancelled.load(std::sync::atomic::Ordering::Acquire);
        if stopped() {
            return;
        }
        // Name resolution also blocks in the OS, so it runs here too.
        let addresses = match std::net::ToSocketAddrs::to_socket_addrs(&(host.as_str(), port)) {
            Ok(addresses) => addresses.collect::<Vec<_>>(),
            Err(error) => {
                let _ = connected.send(Err(NativeHttpConnectError::Dns(error.to_string())));
                return;
            }
        };
        if addresses.is_empty() {
            let _ = connected.send(Err(NativeHttpConnectError::Dns(format!(
                "no address for {host}"
            ))));
            return;
        }
        let mut last = String::new();
        for address in addresses {
            if stopped() {
                return;
            }
            match std::net::TcpStream::connect(address) {
                Ok(stream) => {
                    if stopped() {
                        let _ = stream.shutdown(std::net::Shutdown::Both);
                        return;
                    }
                    let _ = connected.send(Ok(stream));
                    return;
                }
                Err(error) => last = error.to_string(),
            }
        }
        let _ = connected.send(Err(NativeHttpConnectError::Connection(last)));
    });
    loop {
        if is_cancelled() {
            return Err(NativeHttpConnectError::Cancelled);
        }
        match connecting.recv_timeout(std::time::Duration::from_millis(20)) {
            Ok(Ok(stream)) => return Ok(stream),
            Ok(Err(error)) => return Err(error),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                return Err(NativeHttpConnectError::Connection(
                    "connection attempt ended without a result".into(),
                ))
            }
        }
    }
}

// The plain TCP transport of the WebSocket client, which has no TLS.
fn native_http_connect_plain(
    target: &NativeHttpTarget,
    cancelled: &std::sync::Arc<std::sync::atomic::AtomicBool>,
) -> Result<NativeHttpTransport, NativeHttpConnectError> {
    if target.https {
        return Err(NativeHttpConnectError::Tls(
            "https needs TLS, which the native target does not support yet".into(),
        ));
    }
    let stream = native_http_connect_tcp(target, cancelled)?;
    let share = || {
        stream
            .try_clone()
            .map_err(|_| NativeHttpConnectError::Connection("cannot share the connection".into()))
    };
    let writer = share()?;
    let shutdown = share()?;
    Ok(NativeHttpTransport {
        reader: Box::new(stream),
        writer: Box::new(writer),
        shutdown: std::sync::Arc::new(shutdown),
    })
}

enum NativeHttpRead {
    Io(std::io::Error),
    Protocol(String),
}
impl From<std::io::Error> for NativeHttpRead {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

fn native_http_protocol<T>(message: &str) -> Result<T, NativeHttpRead> {
    Err(NativeHttpRead::Protocol(message.into()))
}

fn native_http_read_line(
    reader: &mut impl std::io::BufRead,
    budget: &mut usize,
) -> Result<Vec<u8>, NativeHttpRead> {
    use std::io::BufRead;
    let mut line = Vec::new();
    let read =
        std::io::Read::take(&mut *reader, *budget as u64 + 1).read_until(b'\n', &mut line)?;
    if read == 0 {
        return native_http_protocol("connection closed before the response head ended");
    }
    if read > *budget {
        return native_http_protocol("HTTP response head is too large");
    }
    *budget -= read;
    if line.last() != Some(&b'\n') {
        return native_http_protocol("connection closed before the response head ended");
    }
    line.pop();
    if line.last() == Some(&b'\r') {
        line.pop();
    }
    Ok(line)
}

// The minor HTTP/1 version, the status and the headers of one response head.
type NativeHttpHead = (u8, u16, Vec<(String, String)>);

fn native_http_field_text(bytes: &[u8]) -> bool {
    bytes
        .iter()
        .all(|b| *b == b'\t' || (0x20..=0x7e).contains(b) || *b >= 0x80)
}

// A header or trailer line, checked as the TS HTTP/1 reader does.
fn native_http_header_line(line: &[u8]) -> Result<(String, String), NativeHttpRead> {
    let colon = match line.iter().position(|b| *b == b':') {
        Some(colon) if colon > 0 => colon,
        _ => return native_http_protocol("invalid HTTP header"),
    };
    let name = String::from_utf8_lossy(&line[..colon]).to_ascii_lowercase();
    if !native_http_token(&name) || !native_http_field_text(&line[colon + 1..]) {
        return native_http_protocol("invalid HTTP header");
    }
    // Header bytes are Latin-1, as the TS hosts read them.
    let value: String = line[colon + 1..].iter().map(|b| *b as char).collect();
    Ok((name, value.trim_matches([' ', '\t']).to_owned()))
}

fn native_http_read_head(
    reader: &mut impl std::io::BufRead,
) -> Result<NativeHttpHead, NativeHttpRead> {
    let mut budget = NATIVE_HTTP_HEAD_BYTES;
    let line = native_http_read_line(reader, &mut budget)?;
    // `HTTP/1.x NNN` with an optional reason, as the TS HTTP/1 reader takes.
    let valid_text = native_http_field_text;
    let (minor, status) = match line.as_slice() {
        [b'H', b'T', b'T', b'P', b'/', b'1', b'.', minor @ (b'0' | b'1'), b' ', a, b, c, rest @ ..]
            if [a, b, c].iter().all(|d| d.is_ascii_digit())
                && (rest.is_empty() || (rest[0] == b' ' && valid_text(&rest[1..]))) =>
        {
            (
                *minor - b'0',
                (*a - b'0') as u16 * 100 + (*b - b'0') as u16 * 10 + (*c - b'0') as u16,
            )
        }
        _ => return native_http_protocol("invalid HTTP status line"),
    };
    if status < 100 {
        return native_http_protocol("invalid HTTP response status");
    }
    let mut headers = Vec::new();
    loop {
        let line = native_http_read_line(reader, &mut budget)?;
        if line.is_empty() {
            break;
        }
        headers.push(native_http_header_line(&line)?);
    }
    Ok((minor, status, headers))
}

// Transfer codings in order, skipping quoted commas and parameters, as the
// TS HTTP/1 reader's `transferCodings` does.
fn native_http_transfer_codings(value: &str) -> Result<Vec<String>, NativeHttpRead> {
    let mut codings = Vec::new();
    let (mut start, mut quoted, mut escaped) = (0, false, false);
    let mut append = |end: usize, start: &mut usize| {
        let coding = value[*start..end].split(';').next().unwrap_or("");
        codings.push(coding.trim().to_ascii_lowercase());
        *start = end + 1;
    };
    for (index, character) in value.char_indices() {
        if escaped {
            escaped = false;
        } else if quoted && character == '\\' {
            escaped = true;
        } else if character == '"' {
            quoted = !quoted;
        } else if character == ',' && !quoted {
            append(index, &mut start);
        }
    }
    if quoted {
        return native_http_protocol("invalid HTTP Transfer-Encoding parameter");
    }
    append(value.len(), &mut start);
    Ok(codings)
}

// Framing headers are checked on every head, as on the TS HTTP/1 reader.
fn native_http_framing(headers: &[(String, String)]) -> Result<(), NativeHttpRead> {
    let transfer: Vec<_> = headers
        .iter()
        .filter(|(name, _)| name == "transfer-encoding")
        .collect();
    let lengths: Vec<_> = headers
        .iter()
        .filter(|(name, _)| name == "content-length")
        .collect();
    if !transfer.is_empty() && !lengths.is_empty() {
        return native_http_protocol(
            "HTTP response contains both Transfer-Encoding and Content-Length",
        );
    }
    if let Some((_, value)) = lengths.first() {
        let digits = !value.is_empty()
            && value.bytes().all(|b| b.is_ascii_digit())
            && (value == "0" || !value.starts_with('0'));
        if lengths.len() != 1
            || !digits
            || value
                .parse::<u64>()
                .map_or(true, |length| length > 9_007_199_254_740_991)
        {
            return native_http_protocol("invalid response Content-Length");
        }
    }
    let mut chunked = 0;
    for (_, value) in &transfer {
        chunked += native_http_transfer_codings(value)?
            .iter()
            .filter(|coding| *coding == "chunked")
            .count();
    }
    if chunked > 1 {
        return native_http_protocol(
            "HTTP response applies chunked transfer coding more than once",
        );
    }
    Ok(())
}

const NATIVE_HTTP_ENCODED: &str = "compressed response bodies are not decoded on the native target";

// Whether a collected body needs content decoding. The TS hosts decode these
// codings; the native runtime cannot yet, so it refuses rather than return
// different bytes. Unknown codings pass as is.
fn native_http_encoded(headers: &[(String, String)], body: &[u8]) -> bool {
    let encoded = headers
        .iter()
        .filter(|(name, _)| name == "content-encoding")
        .flat_map(|(_, value)| value.split(','))
        .map(|coding| coding.trim().to_ascii_lowercase())
        .filter(|coding| !coding.is_empty())
        .collect::<Vec<_>>();
    !body.is_empty()
        && !encoded.is_empty()
        && encoded.iter().all(|coding| {
            matches!(
                coding.as_str(),
                "gzip" | "x-gzip" | "deflate" | "x-deflate" | "br"
            )
        })
}

#[cfg(test)]
mod http_client_tests {
    use super::*;

    #[test]
    fn declared_lengths_match_the_ts_checks() {
        let header = |value: &str| vec![("content-length".to_string(), value.to_string())];
        assert!(native_http_declared_length(&[], 3).is_ok());
        assert!(native_http_declared_length(&header("3"), 3).is_ok());
        for (value, tag) in [
            ("2", "HttpRequestLengthMismatch"),
            ("03", "HttpProtocolFailure"),
            ("", "HttpProtocolFailure"),
            ("9007199254740992", "HttpProtocolFailure"),
        ] {
            let Err(NativeExit::Failure(error)) = native_http_declared_length(&header(value), 3)
            else {
                panic!("{value}")
            };
            assert_eq!(native_error_tag(&error.value), tag, "{value}");
        }
        assert_eq!(LIVE.with(Cell::get), 0);
    }

    #[test]
    fn targets_keep_the_authority_and_select_the_default_port() {
        let target = native_http_target("http://[::1]:8080?q").unwrap();
        assert_eq!(
            (
                target.https,
                target.host.as_str(),
                target.port,
                target.path.as_str()
            ),
            (false, "::1", 8080, "/?q")
        );
        assert_eq!(target.authority, "[::1]:8080");
        let target = native_http_target("http://a/p?#").unwrap();
        assert_eq!(target.path, "/p?");
        let https_target = native_http_target("https://example.com/v1?x=1").unwrap();
        assert_eq!(
            (
                https_target.https,
                https_target.host.as_str(),
                https_target.port,
                https_target.path.as_str()
            ),
            (true, "example.com", 443, "/v1?x=1")
        );
    }

    #[test]
    fn plain_transport_refuses_tls_and_respects_cancellation_before_connecting() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        let cancelled = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let secure = native_http_target(&format!("https://{address}/")).unwrap();
        assert!(matches!(
            native_http_connect_plain(&secure, &cancelled),
            Err(NativeHttpConnectError::Tls(_))
        ));

        cancelled.store(true, std::sync::atomic::Ordering::Release);
        let plain = native_http_target(&format!("http://{address}/")).unwrap();
        assert!(matches!(
            native_http_connect_plain(&plain, &cancelled),
            Err(NativeHttpConnectError::Cancelled)
        ));
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
    }
}
