// WebSocket framing and the opening handshake's checks, without V values. The
// server in this runtime and the client crate `seseragi-native-clients`
// compile this same file, so both sides follow one set of frame rules.

const NATIVE_WS_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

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
pub(crate) fn native_ws_base64(bytes: &[u8]) -> String {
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

// The `Sec-WebSocket-Accept` that answers a key.
pub(crate) fn native_ws_accept(key: &str) -> String {
    native_ws_base64(&native_sha1(format!("{key}{NATIVE_WS_GUID}").as_bytes()))
}

pub(crate) fn native_ws_token(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte))
}

pub(crate) fn native_ws_header<'a>(headers: &'a [(String, String)], name: &str) -> Vec<&'a str> {
    headers
        .iter()
        .filter(|(field, _)| field == name)
        .map(|(_, value)| value.as_str())
        .collect()
}
#[derive(Clone)]
pub(crate) enum NativeWsEvent {
    Text(String),
    Bytes(Vec<u8>),
    Closed(i64, String, bool),
}

pub(crate) fn native_ws_close_payload(code: i64, reason: &str) -> Vec<u8> {
    let mut payload = (code as u16).to_be_bytes().to_vec();
    payload.extend_from_slice(reason.as_bytes());
    payload
}

// One final frame. A client masks it with a fresh key; a server passes none.
pub(crate) fn native_ws_encode(opcode: u8, payload: &[u8], mask: Option<[u8; 4]>) -> Vec<u8> {
    let length = payload.len();
    let flag = if mask.is_some() { 0x80 } else { 0 };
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
    let Some(mask) = mask else {
        frame.extend_from_slice(payload);
        return frame;
    };
    frame.extend_from_slice(&mask);
    frame.extend(
        payload
            .iter()
            .enumerate()
            .map(|(index, byte)| byte ^ mask[index % 4]),
    );
    frame
}

pub(crate) enum NativeWsEnd {
    // The peer's close frame: the code, or 1005, and the reason.
    Closed(i64, String),
    // A protocol violation, with the close code it calls for and its reason.
    Violation(i64, &'static str),
    // The connection ended or broke without a close frame.
    Lost,
}

fn native_ws_valid_close_code(code: i64) -> bool {
    matches!(code, 1000..=1003 | 1007..=1014 | 3000..=4999)
}

// What a peer sends before the connection ends.
pub(crate) enum NativeWsIncoming {
    // `Text` or `Bytes`, joined from its fragments.
    Message(NativeWsEvent),
    // The payload to answer with a pong.
    Ping(Vec<u8>),
}

// The largest message a server takes, as the Bun and Node servers. A client
// chooses its peer and has no limit.
const NATIVE_WS_SERVER_MESSAGE_BYTES: u64 = 16 * 1024 * 1024;

// Reads frames until the connection ends, delivering each message and ping.
// `server` tells which side reads.
pub(crate) fn native_ws_read_frames(
    reader: &mut impl std::io::Read,
    server: bool,
    mut deliver: impl FnMut(NativeWsIncoming),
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
            if length < 126 {
                return NativeWsEnd::Violation(1002, "");
            }
        } else if length == 127 {
            let mut extended = [0u8; 8];
            if reader.read_exact(&mut extended).is_err() {
                return NativeWsEnd::Lost;
            }
            length = u64::from_be_bytes(extended);
            if length >> 63 != 0 || length < 65_536 {
                return NativeWsEnd::Violation(1002, "");
            }
        }
        // Judged before the payload is read, with the fragments it continues.
        let held = match &fragments {
            Some((_, data)) if opcode == 0 => data.len() as u64,
            _ => 0,
        };
        if server && held.saturating_add(length) > NATIVE_WS_SERVER_MESSAGE_BYTES {
            return NativeWsEnd::Violation(1009, "Received too big message");
        }
        let mut mask = [0u8; 4];
        if masked && reader.read_exact(&mut mask).is_err() {
            return NativeWsEnd::Lost;
        }
        let mut payload = Vec::new();
        let mut body = std::io::Read::take(&mut *reader, length);
        match std::io::Read::read_to_end(&mut body, &mut payload) {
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
                deliver(NativeWsIncoming::Ping(payload));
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
        deliver(NativeWsIncoming::Message(event));
    }
}

#[cfg(test)]
mod websocket_frame_tests {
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
        assert_eq!(
            native_ws_accept("dGhlIHNhbXBsZSBub25jZQ=="),
            "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
        );
    }

    #[test]
    fn a_server_refuses_a_message_past_its_limit_before_reading_it() {
        fn frame(first: u8, length: u64, payload: usize) -> Vec<u8> {
            let mut frame = vec![first, 0x80 | 127];
            frame.extend_from_slice(&length.to_be_bytes());
            frame.extend_from_slice(&[0; 4]);
            frame.resize(frame.len() + payload, 0);
            frame
        }
        let limit = NATIVE_WS_SERVER_MESSAGE_BYTES;
        let half = limit as usize / 2;
        let parts = |last: u64, payload| {
            [frame(0x02, half as u64, half), frame(0x80, last, payload)].concat()
        };
        for frames in [
            frame(0x82, limit + 1, 0),
            frame(0x02, limit + 1, 0),
            parts(half as u64 + 1, 0),
        ] {
            let end = native_ws_read_frames(&mut frames.as_slice(), true, |_| panic!());
            assert!(matches!(end, NativeWsEnd::Violation(1009, _)));
        }
        for frames in [frame(0x82, limit, limit as usize), parts(half as u64, half)] {
            let mut received = 0;
            let end = native_ws_read_frames(&mut frames.as_slice(), true, |incoming| {
                if let NativeWsIncoming::Message(NativeWsEvent::Bytes(bytes)) = incoming {
                    received = bytes.len() as u64;
                }
            });
            assert!(matches!(end, NativeWsEnd::Lost));
            assert_eq!(received, limit);
        }
    }

    #[test]
    fn masked_frames_read_back_as_the_same_message() {
        for (length, header) in [(5usize, 2usize), (126, 4), (70_000, 10)] {
            let payload = vec![7u8; length];
            let mask = [1, 2, 3, 4];
            let frame = native_ws_encode(2, &payload, Some(mask));
            assert_eq!(frame[0], 0x82);
            assert_eq!(frame.len(), header + 4 + length);
            assert_eq!(frame[header..header + 4], mask);
            let mut received = Vec::new();
            let end = native_ws_read_frames(&mut frame.as_slice(), true, |incoming| {
                if let NativeWsIncoming::Message(NativeWsEvent::Bytes(bytes)) = incoming {
                    received.push(bytes);
                }
            });
            assert!(matches!(end, NativeWsEnd::Lost));
            assert_eq!(received, [payload]);
            // Only a client's frames are masked.
            let end = native_ws_read_frames(&mut frame.as_slice(), false, |_| panic!());
            assert!(matches!(end, NativeWsEnd::Violation(1002, _)));
        }
    }

    #[test]
    fn non_minimal_extended_payload_lengths_are_rejected() {
        for length in [0u16, 125] {
            let mut frame = vec![0x82, 126];
            frame.extend_from_slice(&length.to_be_bytes());
            frame.resize(frame.len() + usize::from(length), 0);
            let end = native_ws_read_frames(&mut frame.as_slice(), false, |_| panic!());
            assert!(
                matches!(end, NativeWsEnd::Violation(1002, _)),
                "16-bit {length}"
            );
        }
        for length in [0u64, 126, 65_535] {
            let mut frame = vec![0x82, 127];
            frame.extend_from_slice(&length.to_be_bytes());
            frame.resize(frame.len() + length as usize, 0);
            let end = native_ws_read_frames(&mut frame.as_slice(), false, |_| panic!());
            assert!(
                matches!(end, NativeWsEnd::Violation(1002, _)),
                "64-bit {length}"
            );
        }
        for (marker, encoded, length) in [
            (126u8, 126u16.to_be_bytes().to_vec(), 126usize),
            (127u8, 65_536u64.to_be_bytes().to_vec(), 65_536usize),
        ] {
            let mut frame = vec![0x82, marker];
            frame.extend_from_slice(&encoded);
            frame.resize(frame.len() + length, 9);
            let mut received = Vec::new();
            let end = native_ws_read_frames(&mut frame.as_slice(), false, |incoming| {
                if let NativeWsIncoming::Message(NativeWsEvent::Bytes(bytes)) = incoming {
                    received.push(bytes.len());
                }
            });
            assert!(matches!(end, NativeWsEnd::Lost));
            assert_eq!(received, [length]);
        }
    }
}
