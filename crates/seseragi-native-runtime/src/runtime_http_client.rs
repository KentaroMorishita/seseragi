// HTTP/1.1 parts the HTTP server, the WebSocket server and the HTTP client's
// provider glue share. The client itself is a provider crate (spec 15.55).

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

trait NativeHttpShutdown: Send + Sync {
    fn shutdown_both(&self) -> std::io::Result<()>;
}

impl NativeHttpShutdown for std::net::TcpStream {
    fn shutdown_both(&self) -> std::io::Result<()> {
        self.shutdown(std::net::Shutdown::Both)
    }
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
}
