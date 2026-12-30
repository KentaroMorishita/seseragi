//! Reading one HTTP/1.1 response, with the limits and checks of the
//! TypeScript HTTP/1 reader.
use std::io::BufRead;

pub(crate) const CHUNK_BYTES: usize = 64 * 1024;
const HEAD_BYTES: usize = 16 * 1024;
const INFORMATIONAL_LIMIT: usize = 16;

fn token(text: &str) -> bool {
    !text.is_empty()
        && text.bytes().all(|b| {
            b.is_ascii_alphanumeric()
                || matches!(
                    b,
                    b'!' | b'#'
                        | b'$'
                        | b'%'
                        | b'&'
                        | b'\''
                        | b'*'
                        | b'+'
                        | b'-'
                        | b'.'
                        | b'^'
                        | b'_'
                        | b'`'
                        | b'|'
                        | b'~'
                )
        })
}

pub(crate) enum ReadError {
    Io(std::io::Error),
    Protocol(String),
    /// The consumer stopped.
    Stopped,
}
impl From<std::io::Error> for ReadError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

fn protocol<T>(message: &str) -> Result<T, ReadError> {
    Err(ReadError::Protocol(message.into()))
}

fn read_line(reader: &mut impl std::io::BufRead, budget: &mut usize) -> Result<Vec<u8>, ReadError> {
    let mut line = Vec::new();
    let read =
        std::io::Read::take(&mut *reader, *budget as u64 + 1).read_until(b'\n', &mut line)?;
    if read == 0 {
        return protocol("connection closed before the response head ended");
    }
    if read > *budget {
        return protocol("HTTP response head is too large");
    }
    *budget -= read;
    if line.last() != Some(&b'\n') {
        return protocol("connection closed before the response head ended");
    }
    line.pop();
    if line.last() == Some(&b'\r') {
        line.pop();
    }
    Ok(line)
}

// The minor HTTP/1 version, the status and the headers of one response head.
pub(crate) type Head = (u8, u16, Vec<(String, String)>);

fn field_text(bytes: &[u8]) -> bool {
    bytes
        .iter()
        .all(|b| *b == b'\t' || (0x20..=0x7e).contains(b) || *b >= 0x80)
}

// A header or trailer line, checked as the TS HTTP/1 reader does.
fn header_line(line: &[u8]) -> Result<(String, String), ReadError> {
    let colon = match line.iter().position(|b| *b == b':') {
        Some(colon) if colon > 0 => colon,
        _ => return protocol("invalid HTTP header"),
    };
    let name = String::from_utf8_lossy(&line[..colon]).to_ascii_lowercase();
    if !token(&name) || !field_text(&line[colon + 1..]) {
        return protocol("invalid HTTP header");
    }
    // Header bytes are Latin-1, as the TS hosts read them.
    let value: String = line[colon + 1..].iter().map(|b| *b as char).collect();
    Ok((name, value.trim_matches([' ', '\t']).to_owned()))
}

pub(crate) fn read_head(reader: &mut impl std::io::BufRead) -> Result<Head, ReadError> {
    let mut budget = HEAD_BYTES;
    let line = read_line(reader, &mut budget)?;
    // `HTTP/1.x NNN` with an optional reason, as the TS HTTP/1 reader takes.
    let valid_text = field_text;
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
        _ => return protocol("invalid HTTP status line"),
    };
    if status < 100 {
        return protocol("invalid HTTP response status");
    }
    let mut headers = Vec::new();
    loop {
        let line = read_line(reader, &mut budget)?;
        if line.is_empty() {
            break;
        }
        headers.push(header_line(&line)?);
    }
    Ok((minor, status, headers))
}

// Transfer codings in order, skipping quoted commas and parameters, as the
// TS HTTP/1 reader's `transferCodings` does.
fn transfer_codings(value: &str) -> Result<Vec<String>, ReadError> {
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
        return protocol("invalid HTTP Transfer-Encoding parameter");
    }
    append(value.len(), &mut start);
    Ok(codings)
}

// Framing headers are checked on every head, as on the TS HTTP/1 reader.
fn framing(headers: &[(String, String)]) -> Result<(), ReadError> {
    let transfer: Vec<_> = headers
        .iter()
        .filter(|(name, _)| name == "transfer-encoding")
        .collect();
    let lengths: Vec<_> = headers
        .iter()
        .filter(|(name, _)| name == "content-length")
        .collect();
    if !transfer.is_empty() && !lengths.is_empty() {
        return protocol("HTTP response contains both Transfer-Encoding and Content-Length");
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
            return protocol("invalid response Content-Length");
        }
    }
    let mut chunked = 0;
    for (_, value) in &transfer {
        chunked += transfer_codings(value)?
            .iter()
            .filter(|coding| *coding == "chunked")
            .count();
    }
    if chunked > 1 {
        return protocol("HTTP response applies chunked transfer coding more than once");
    }
    Ok(())
}

// One step of a response, as `std/http.exchange` reports it.
#[derive(Debug, PartialEq)]
pub(crate) enum Event {
    Head {
        informational: bool,
        minor: u8,
        status: u16,
        headers: Vec<(String, String)>,
    },
    Chunk(Vec<u8>),
    Trailers(Vec<(String, String)>),
}

/// What the end of a response says about its connection.
#[derive(Debug, PartialEq)]
pub(crate) enum After {
    Close,
    /// Another request may follow, within the time that the server offers.
    Keep(Option<std::time::Duration>),
}

fn after(minor: u8, headers: &[(String, String)]) -> After {
    let values = |wanted: &'static str| {
        headers
            .iter()
            .filter(move |(name, _)| name == wanted)
            .flat_map(|(_, value)| value.split(',').map(str::trim))
    };
    if minor == 0 || values("connection").any(|value| value.eq_ignore_ascii_case("close")) {
        return After::Close;
    }
    After::Keep(values("keep-alive").find_map(|value| {
        let (name, seconds) = value.split_once('=')?;
        name.trim()
            .eq_ignore_ascii_case("timeout")
            .then(|| seconds.trim().parse().ok())?
            .map(std::time::Duration::from_secs)
    }))
}

// Reads one response and reports each head, body chunk (at most 64 KiB) and
// non-empty trailer block in order, as the TS HTTP/1 reader does.
pub(crate) fn read_events(
    reader: &mut impl std::io::BufRead,
    head_request: bool,
    on_final_head: &mut dyn FnMut(),
    emit: &mut dyn FnMut(Event) -> Result<(), ReadError>,
) -> Result<After, ReadError> {
    let mut informational = 0;
    let mut switched = false;
    let (headers, after) = loop {
        let (minor, status, headers) = read_head(reader)?;
        framing(&headers)?;
        let final_head = !(100..200).contains(&status);
        if final_head {
            on_final_head();
        } else {
            informational += 1;
            switched |= status == 101;
            if informational > INFORMATIONAL_LIMIT {
                return protocol("HTTP informational response limit exceeded");
            }
        }
        let after = if switched {
            After::Close
        } else {
            after(minor, &headers)
        };
        emit(Event::Head {
            informational: !final_head,
            minor,
            status,
            headers: headers.clone(),
        })?;
        if final_head {
            if head_request || matches!(status, 204 | 304) {
                return Ok(after);
            }
            break (headers, after);
        }
    };
    let values = |name: &str| -> Vec<String> {
        headers
            .iter()
            .filter(|(header, _)| header == name)
            .map(|(_, value)| value.clone())
            .collect()
    };
    let mut codings = Vec::new();
    for value in values("transfer-encoding") {
        codings.extend(
            transfer_codings(&value)?
                .into_iter()
                .filter(|coding| !coding.is_empty()),
        );
    }
    let mut buffer = vec![0u8; CHUNK_BYTES];
    let chunked = codings.last().map(String::as_str) == Some("chunked");
    if chunked {
        loop {
            let mut budget = HEAD_BYTES;
            let line = read_line(reader, &mut budget)?;
            let size = line.split(|b| *b == b';').next().unwrap_or(&[]);
            if size.is_empty() || !size.iter().all(u8::is_ascii_hexdigit) {
                return protocol("invalid chunk size");
            }
            let Ok(mut remaining) = usize::from_str_radix(std::str::from_utf8(size).unwrap(), 16)
            else {
                return protocol("chunk size is too large");
            };
            if remaining == 0 {
                // Trailers are checked like headers and end with an empty line.
                let mut trailers = Vec::new();
                loop {
                    let line = read_line(reader, &mut budget)?;
                    if line.is_empty() {
                        break;
                    }
                    trailers.push(header_line(&line)?);
                }
                if !trailers.is_empty() {
                    emit(Event::Trailers(trailers))?;
                }
                return Ok(after);
            }
            while remaining > 0 {
                let want = remaining.min(buffer.len());
                let read = reader.read(&mut buffer[..want])?;
                if read == 0 {
                    return protocol("connection closed inside a chunk");
                }
                emit(Event::Chunk(buffer[..read].to_vec()))?;
                remaining -= read;
            }
            let mut budget = 2;
            if !read_line(reader, &mut budget)?.is_empty() {
                return protocol("missing chunk terminator");
            }
        }
    } else if let (true, Some(length)) = (codings.is_empty(), values("content-length").first()) {
        let mut remaining: u64 = length.parse().unwrap();
        while remaining > 0 {
            let want = (remaining as usize).min(buffer.len());
            let read = reader.read(&mut buffer[..want])?;
            if read == 0 {
                return protocol("connection closed before the body ended");
            }
            emit(Event::Chunk(buffer[..read].to_vec()))?;
            remaining -= read as u64;
        }
    } else {
        // No length, or a final transfer coding other than chunked: the body
        // runs until the connection closes.
        loop {
            let read = reader.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            emit(Event::Chunk(buffer[..read].to_vec()))?;
        }
        return Ok(After::Close);
    }
    Ok(after)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Response {
        minor: u8,
        status: u16,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
        trailers: Vec<(String, String)>,
    }

    fn events(raw: &[u8], head: bool) -> Result<Response, String> {
        let mut response = Response::default();
        read_events(
            &mut std::io::BufReader::new(raw),
            head,
            &mut || {},
            &mut |event| {
                match event {
                    Event::Head {
                        informational: false,
                        minor,
                        status,
                        headers,
                    } => {
                        (response.minor, response.status, response.headers) =
                            (minor, status, headers)
                    }
                    Event::Head { .. } => {}
                    Event::Chunk(bytes) => response.body.extend(bytes),
                    Event::Trailers(trailers) => response.trailers = trailers,
                }
                Ok(())
            },
        )
        .map(|_| response)
        .map_err(|error| match error {
            ReadError::Io(error) => format!("io {error}"),
            ReadError::Protocol(message) => format!("protocol {message}"),
            ReadError::Stopped => "stopped".into(),
        })
    }

    type Parts = (u16, Vec<(String, String)>, Vec<u8>);

    fn read(raw: &[u8], head: bool) -> Result<Parts, String> {
        events(raw, head).map(|response| (response.status, response.headers, response.body))
    }

    #[test]
    fn responses_read_lengths_chunks_and_informational_heads() {
        let (status, headers, body) = read(
            b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\nX-A: 1\r\nContent-Length: 3\r\n\r\nabcdef",
            false
        )
        .unwrap();
        assert_eq!((status, body.as_slice()), (200, &b"abc"[..]));
        assert_eq!(headers[0], ("x-a".into(), "1".into()));
        let (_, _, body) = read(
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2;x=y\r\nde\r\n0\r\nT: 1\r\n\r\n",
            false
        )
        .unwrap();
        assert_eq!(body, b"abcde");
        let (_, _, body) = read(b"HTTP/1.0 200 OK\r\n\r\nto the end", false).unwrap();
        assert_eq!(body, b"to the end");
        let (_, _, body) = read(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\n", true).unwrap();
        assert!(body.is_empty());
    }

    #[test]
    fn a_response_keeps_its_version_and_trailers() {
        for (raw, minor, trailers) in [
            (&b"HTTP/1.0 200 OK\r\n\r\nx"[..], 0, vec![]),
            (
                b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n1\r\nx\r\n0\r\nX-End: yes\r\n\r\n",
                1,
                vec![("x-end".to_owned(), "yes".to_owned())],
            ),
        ] {
            let response = events(raw, false).unwrap();
            assert_eq!((response.minor, response.trailers), (minor, trailers));
        }
    }

    #[test]
    fn malformed_responses_fail() {
        for raw in [
            &b"HTTP/2 200 OK\r\n\r\n"[..],
            b"HTTP/1.1 20 OK\r\n\r\n",
            b"HTTP/1.1 200 OK\r\nbad header\r\n\r\n",
            b"HTTP/1.1 200 OK\r\n folded\r\n\r\n",
            b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\n",
            b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nab",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\n",
            b"HTTP/1.1 101 Switching\r\n\r\n",
            b"HTTP/1.1 200",
        ] {
            assert!(
                read(raw, false).unwrap_err().starts_with("protocol"),
                "{raw:?}"
            );
        }
        let informational = b"HTTP/1.1 103 Early Hints\r\n\r\n".repeat(17);
        let mut raw = informational.clone();
        raw.extend_from_slice(b"HTTP/1.1 200 OK\r\n\r\n");
        assert!(read(&raw, false).unwrap_err().contains("informational"));
        let mut raw = informational[..informational.len() / 17 * 16].to_vec();
        raw.extend_from_slice(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n");
        assert_eq!(read(&raw, false).unwrap().0, 200);
        for raw in [
            &b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nContent-Length: 1\r\n\r\n"[..],
            b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\nContent-Length: 1\r\n\r\nx",
            b"HTTP/1.1 200 OK\r\nContent-Length: 9007199254740992\r\n\r\n",
            b"HTTP/1.1 204 OK\r\nContent-Length: x\r\n\r\n",
            b"HTTP/1.1 200 OK\r\nX-A: a\x00b\r\n\r\n",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked, chunked\r\n\r\n",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: x;note=\"open, chunked\r\n\r\n",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n0\r\nBad Trailer\r\n\r\n",
        ] {
            assert!(
                read(raw, false).unwrap_err().starts_with("protocol"),
                "{raw:?}"
            );
        }
        let (_, _, body) = read(
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: gzip\r\n\r\nraw",
            false,
        )
        .unwrap();
        assert_eq!(body, b"raw");
        let (_, _, body) = read(
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: x;note=\"a, chunked, b\", chunked\r\n\r\n2\r\nok\r\n0\r\n\r\n",
            false
        )
        .unwrap();
        assert_eq!(body, b"ok");
        let (_, _, body) =
            read(b"HTTP/1.1 200 OK\r\nContent-Encoding: zstd\r\n\r\nx", false).unwrap();
        assert_eq!(body, b"x");
    }
}
