use serde_json::Value;
use std::fmt;
use std::io::{self, BufRead, Write};

/// Maximum LSP message payload accepted before allocating a buffer.
const MAX_CONTENT_LENGTH: usize = 64 * 1024 * 1024;

#[derive(Debug)]
pub enum ProtocolError {
    Io(io::Error),
    Json(serde_json::Error),
    MissingContentLength,
    InvalidContentLength,
}

impl fmt::Display for ProtocolError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "I/O error: {error}"),
            Self::Json(error) => write!(formatter, "invalid JSON-RPC payload: {error}"),
            Self::MissingContentLength => formatter.write_str("missing Content-Length header"),
            Self::InvalidContentLength => formatter.write_str("invalid Content-Length header"),
        }
    }
}

impl std::error::Error for ProtocolError {}

impl From<io::Error> for ProtocolError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<serde_json::Error> for ProtocolError {
    fn from(error: serde_json::Error) -> Self {
        Self::Json(error)
    }
}

pub fn read_message(reader: &mut impl BufRead) -> Result<Option<Value>, ProtocolError> {
    let mut content_length = None;
    let mut header = String::new();

    loop {
        header.clear();
        let read = reader.read_line(&mut header)?;
        if read == 0 {
            return if content_length.is_none() {
                Ok(None)
            } else {
                Err(ProtocolError::MissingContentLength)
            };
        }
        if header == "\r\n" || header == "\n" {
            break;
        }
        if let Some((name, value)) = header.split_once(':') {
            if name.eq_ignore_ascii_case("content-length") {
                let value = value.trim();
                let parsed = if !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()) {
                    value.parse::<usize>().ok()
                } else {
                    None
                };
                match parsed {
                    Some(length) if length <= MAX_CONTENT_LENGTH => {
                        content_length = Some(length);
                    }
                    _ => return Err(ProtocolError::InvalidContentLength),
                }
            }
        }
    }

    let content_length = content_length.ok_or(ProtocolError::MissingContentLength)?;
    let mut payload = vec![0; content_length];
    reader.read_exact(&mut payload)?;
    Ok(Some(serde_json::from_slice(&payload)?))
}

pub fn write_message(writer: &mut impl Write, message: &Value) -> Result<(), ProtocolError> {
    let payload = serde_json::to_vec(message)?;
    write!(writer, "Content-Length: {}\r\n\r\n", payload.len())?;
    writer.write_all(&payload)?;
    writer.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn round_trips_a_framed_message() {
        let message = serde_json::json!({"jsonrpc": "2.0", "id": 1, "result": null});
        let mut bytes = Vec::new();
        write_message(&mut bytes, &message).unwrap();

        assert_eq!(
            read_message(&mut Cursor::new(bytes)).unwrap(),
            Some(message)
        );
    }

    #[test]
    fn accepts_mixed_case_content_length_headers() {
        let message = serde_json::json!({"jsonrpc": "2.0", "id": 2, "result": true});
        let payload = serde_json::to_vec(&message).unwrap();
        for header in [
            "Content-Length",
            "content-length",
            "Content-length",
            "CONTENT-LENGTH",
        ] {
            let mut bytes = format!("{header}: {}\r\n\r\n", payload.len()).into_bytes();
            bytes.extend_from_slice(&payload);
            assert_eq!(
                read_message(&mut Cursor::new(bytes)).unwrap(),
                Some(message.clone()),
                "{header}"
            );
        }
    }

    #[test]
    fn rejects_oversized_or_malformed_content_length_before_allocating() {
        for raw in [
            format!("Content-Length: {}\r\n\r\n{{}}", MAX_CONTENT_LENGTH + 1),
            "Content-Length: 999999999999\r\n\r\n{}".to_owned(),
            "Content-Length: +2\r\n\r\n{}".to_owned(),
            "Content-Length: \r\n\r\n{}".to_owned(),
        ] {
            assert!(
                matches!(
                    read_message(&mut Cursor::new(raw.as_bytes())),
                    Err(ProtocolError::InvalidContentLength)
                ),
                "{raw}"
            );
        }
        assert!(matches!(
            read_message(&mut Cursor::new(b"Content-Length : 2\r\n\r\n{}")),
            Err(ProtocolError::MissingContentLength)
        ));
    }
}
