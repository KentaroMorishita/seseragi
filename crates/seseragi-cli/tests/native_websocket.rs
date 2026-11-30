// The std/websocket client against a scripted local server matches on Bun,
// Node and native.
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{Shutdown, TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex},
};

#[path = "support/generic_impl_process.rs"]
mod process;
use process::{bounded, runtime, successful};

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn sha1(data: &[u8]) -> [u8; 20] {
    let mut state: [u32; 5] = [
        0x6745_2301,
        0xEFCD_AB89,
        0x98BA_DCFE,
        0x1032_5476,
        0xC3D2_E1F0,
    ];
    let mut message = data.to_vec();
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&(data.len() as u64 * 8).to_be_bytes());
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
            (e, d, c, b, a) = (d, c, b.rotate_left(30), a, next);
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

fn base64(bytes: &[u8]) -> String {
    let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut output = String::new();
    for chunk in bytes.chunks(3) {
        let value = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        for index in 0..4 {
            if index <= chunk.len() {
                output.push(alphabet[(value >> (18 - 6 * index) & 63) as usize] as char);
            } else {
                output.push('=');
            }
        }
    }
    output
}

// One unmasked server frame.
fn frame(opcode: u8, fin: bool, payload: &[u8]) -> Vec<u8> {
    let mut frame = vec![u8::from(fin) << 7 | opcode];
    if payload.len() < 126 {
        frame.push(payload.len() as u8);
    } else if payload.len() < 65536 {
        frame.push(126);
        frame.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    } else {
        frame.push(127);
        frame.extend_from_slice(&(payload.len() as u64).to_be_bytes());
    }
    frame.extend_from_slice(payload);
    frame
}

fn close(code: u16, reason: &str) -> Vec<u8> {
    let mut payload = code.to_be_bytes().to_vec();
    payload.extend_from_slice(reason.as_bytes());
    frame(8, true, &payload)
}

// One client frame: its opcode and unmasked payload.
fn read_frame(reader: &mut impl Read) -> Option<(u8, Vec<u8>)> {
    let mut head = [0u8; 2];
    reader.read_exact(&mut head).ok()?;
    let mut length = u64::from(head[1] & 0x7f);
    if length == 126 {
        let mut extended = [0u8; 2];
        reader.read_exact(&mut extended).ok()?;
        length = u64::from(u16::from_be_bytes(extended));
    } else if length == 127 {
        let mut extended = [0u8; 8];
        reader.read_exact(&mut extended).ok()?;
        length = u64::from_be_bytes(extended);
    }
    let mut mask = [0u8; 4];
    reader.read_exact(&mut mask).ok()?;
    let mut payload = vec![0u8; length as usize];
    reader.read_exact(&mut payload).ok()?;
    for (index, byte) in payload.iter_mut().enumerate() {
        *byte ^= mask[index % 4];
    }
    Some((head[0] & 0x0f, payload))
}

// A WebSocket server where each path is one scenario. `/received` answers
// with the last close a client sent on another path.
fn serve() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("ws://{}", listener.local_addr().unwrap());
    let received = Arc::new(Mutex::new(String::from("none")));
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { continue };
            let received = received.clone();
            std::thread::spawn(move || session(stream, &received));
        }
    });
    base
}

fn session(mut stream: TcpStream, received: &Mutex<String>) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() {
        return;
    }
    let path = line.split_whitespace().nth(1).unwrap_or("").to_owned();
    let (mut key, mut offered) = (String::new(), Vec::new());
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header).unwrap_or(0) == 0 || header.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':') {
            if name.eq_ignore_ascii_case("sec-websocket-key") {
                key = value.trim().to_owned();
            } else if name.eq_ignore_ascii_case("sec-websocket-protocol") {
                offered = value.split(',').map(|p| p.trim().to_owned()).collect();
            }
        }
    }
    if path == "/not-found" {
        let _ = stream
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        let _ = stream.shutdown(Shutdown::Both);
        return;
    }
    let accept = base64(&sha1(
        format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11").as_bytes(),
    ));
    let protocol = match path.as_str() {
        "/other-protocol" => Some("other".to_owned()),
        "/unrequested-protocol" => Some("chat".to_owned()),
        _ => offered.first().cloned(),
    };
    let protocol = protocol
        .map(|protocol| format!("Sec-WebSocket-Protocol: {protocol}\r\n"))
        .unwrap_or_default();
    let _ = stream.write_all(format!("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n{protocol}\r\n").as_bytes());
    let sent_close = matches!(path.as_str(), "/script" | "/empty-close" | "/received");
    let script: Vec<u8> = match path.as_str() {
        // A client fails these handshakes; nothing more is sent.
        "/other-protocol" | "/unrequested-protocol" => {
            let _ = stream.shutdown(Shutdown::Both);
            return;
        }
        // A fragmented message with a ping between its frames.
        "/script" => [
            frame(1, true, b"hello"),
            frame(2, true, &[1, 2, 3]),
            frame(1, false, b"frag"),
            frame(9, true, b"p"),
            frame(0, true, b"ment"),
            close(4001, "bye"),
        ]
        .concat(),
        "/empty-close" => frame(8, true, &[]),
        "/drop" => {
            let _ = stream.write_all(&frame(1, true, b"x"));
            let _ = stream.shutdown(Shutdown::Both);
            return;
        }
        "/invalid-utf8" => frame(1, true, &[0x61, 0xff]),
        // Servers must not mask.
        "/masked" => vec![0x81, 0x81, 1, 2, 3, 4, 0x61 ^ 1],
        "/short-close" => frame(8, true, &[3]),
        "/reserved" => vec![0x83, 0],
        "/flood" => (0..5)
            .flat_map(|index| frame(1, true, format!("m{index}").as_bytes()))
            .collect(),
        "/received" => [
            frame(1, true, received.lock().unwrap().as_bytes()),
            close(1000, ""),
        ]
        .concat(),
        _ => Vec::new(),
    };
    let _ = stream.write_all(&script);
    while let Some((opcode, payload)) = read_frame(&mut reader) {
        match opcode {
            8 => {
                if path != "/received" {
                    *received.lock().unwrap() = if payload.len() >= 2 {
                        format!(
                            "{}:{}",
                            u16::from_be_bytes([payload[0], payload[1]]),
                            String::from_utf8_lossy(&payload[2..])
                        )
                    } else {
                        "empty".into()
                    };
                }
                if !sent_close {
                    let _ = stream.write_all(&frame(8, true, &payload));
                }
                break;
            }
            1 | 2 if path == "/echo" => {
                let _ = stream.write_all(&frame(opcode, true, &payload));
            }
            _ => {}
        }
    }
    let _ = stream.shutdown(Shutdown::Both);
}

// Node's WebSocket fails a connection lost without a close frame, words the
// fragment error differently and does not send 1008 on an overflow; these
// lines are compared on Bun and native only.
fn shared_lines(output: &[u8]) -> String {
    String::from_utf8_lossy(output)
        .lines()
        .filter(|line| {
            !["/drop ", "/fragment ", "/received after overflow "]
                .iter()
                .any(|prefix| line.starts_with(prefix))
        })
        .map(|line| format!("{line}\n"))
        .collect()
}

#[test]
fn websocket_client_matches_bun_node_and_native() {
    let scratch = Scratch(
        std::env::temp_dir().join(format!("seseragi-native-websocket-{}", std::process::id())),
    );
    fs::create_dir(&scratch.0).unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let base = serve();
    let source = root.join("examples/spec/fixtures/rust-backend/websocket-client.ssrg");
    let expected = fs::read(source.with_extension("stdout")).unwrap();
    let directory = scratch.0.join("websocket-client");
    fs::create_dir(&directory).unwrap();
    let input = process::copy_input(&source, &directory);
    let native = directory.join("native");
    successful(bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .args(["experimental", "build-native"])
            .arg(&input)
            .args(["--entry", "main"])
            .args([
                "--provider",
                "std/clock::Clock=seseragi/runtime-native#clock",
            ])
            .args(["--out-dir"])
            .arg(&native),
        &directory,
    ));
    let output = successful(bounded(
        Command::new(native.join(format!("program{}", std::env::consts::EXE_SUFFIX)))
            .arg(&base)
            .env("PATH", "")
            .env("SESERAGI_NATIVE_METRICS", "1"),
        &directory,
    ));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&expected),
        "native"
    );
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("managed-live=0"),
        "{output:?}"
    );
    let ts = directory.join("ts");
    successful(bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .arg("build")
            .arg(&input)
            .args(["--target", "process", "--out-dir"])
            .arg(&ts),
        &directory,
    ));
    let manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(ts.join("artifact-manifest.json")).unwrap()).unwrap();
    let entry = ts.join(manifest["entry"].as_str().unwrap());
    for engine in ["bun", "node"] {
        let output = successful(bounded(
            Command::new(runtime(engine, &directory))
                .arg(&entry)
                .arg(&base)
                .env("PATH", ""),
            &directory,
        ));
        if engine == "bun" {
            assert_eq!(
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&expected),
                "{engine}"
            );
        } else {
            assert_eq!(
                shared_lines(&output.stdout),
                shared_lines(&expected),
                "{engine}"
            );
        }
    }
}
