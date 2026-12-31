// std/http and std/sse values that need no HttpClient match on every target.
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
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

#[test]
fn http_values_match_bun_node_and_native() {
    let scratch =
        Scratch(std::env::temp_dir().join(format!("seseragi-native-http-{}", std::process::id())));
    fs::create_dir(&scratch.0).unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    for (name, sample) in [
        ("http-values", false),
        ("sse-values", false),
        ("provider-partial-application", false),
    ] {
        let input = if sample {
            root.join(format!("examples/samples/{name}/main.ssrg"))
        } else {
            root.join(format!("examples/spec/fixtures/rust-backend/{name}.ssrg"))
        };
        let directory = scratch.0.join(name);
        fs::create_dir(&directory).unwrap();
        let expected = if sample {
            successful(bounded(
                Command::new(env!("CARGO_BIN_EXE_seseragi"))
                    .arg("run")
                    .arg(&input),
                &directory,
            ))
            .stdout
        } else {
            fs::read(input.with_extension("stdout")).unwrap()
        };
        let input = process::copy_input(&input, &directory);
        let native = directory.join("native");
        successful(bounded(
            Command::new(env!("CARGO_BIN_EXE_seseragi"))
                .args(["experimental", "build-native"])
                .arg(&input)
                .args(["--entry", "main", "--out-dir"])
                .arg(&native),
            &directory,
        ));
        let output = successful(bounded(
            Command::new(native.join(format!("program{}", std::env::consts::EXE_SUFFIX)))
                .env("PATH", "")
                .env("SESERAGI_NATIVE_METRICS", "1"),
            &directory,
        ));
        assert_eq!(output.stdout, expected, "{name}/native");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("managed-live=0"),
            "{name}: {output:?}"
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
                    .env("PATH", ""),
                &directory,
            ));
            assert_eq!(output.stdout, expected, "{name}/{engine}");
            assert!(output.stderr.is_empty(), "{name}/{engine}: {output:?}");
        }
    }
}

#[test]
fn https_and_wss_never_fall_back_to_plain_connections() {
    let scratch = tempfile::tempdir().unwrap();
    let directory = scratch.path();
    let input = directory.join("client.ssrg");
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    // A server without TLS: it records how each client greets it.
    let server = std::thread::spawn(move || {
        (0..4)
            .map(|_| {
                use std::io::{Read, Write};
                let (mut peer, _) = listener.accept().unwrap();
                let mut first = [0];
                peer.read_exact(&mut first).unwrap();
                let _ = peer.write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n");
                first[0]
            })
            .collect::<Vec<_>>()
    });
    let source = r#"import * as http from "std/http"
import * as ws from "std/websocket"
import * as effects from "std/effect"
import * as streams from "std/stream"
import * as text from "std/text"

fn result response: Either<http.HttpError, http.Response> -> String = match response {
  Left (http.HttpTlsFailure _) -> "HttpTlsFailure"
  _ -> "unexpected response"
}

pub effect fn main -> Unit with Console, { httpClient: http.HttpClient, webSocketClient: ws.WebSocketClient } fails String = do {
  url <- http.parseUrl "https://ADDRESS/" |> effects.fromEither |> effects.mapError show
  let request = http.request http.post url
  let limit = http.defaultBodyLimit ()
  empty <- effects.attempt (http.sendEmpty limit request)
  sent <- effects.attempt (http.sendBytes limit (text.encodeUtf8 "body") request)
  events <- effects.attempt (http.exchange (http.emptyBody<{}, Never> ()) request |> streams.runCollect)
  capacity <- streams.bufferCapacity 1 |> effects.fromEither |> effects.mapError show
  socket <- effects.attempt (ws.connect { url: "wss://ADDRESS/", protocols: [], receiveBuffer: capacity })
  println (result empty) |> effects.mapError show
  println (result sent) |> effects.mapError show
  println (match events { Left (Right (http.HttpTlsFailure _)) -> "HttpTlsFailure"; _ -> "unexpected events" }) |> effects.mapError show
  println (match socket { Left (ws.WebSocketConnectionFailed _) -> "WebSocketConnectionFailed"; _ -> "unexpected socket" }) |> effects.mapError show
}
"#;
    fs::write(&input, source.replace("ADDRESS", &address.to_string())).unwrap();
    let native = directory.join("native");
    successful(bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .args(["experimental", "build-native"])
            .arg(&input)
            .args(["--entry", "main", "--out-dir"])
            .arg(&native),
        directory,
    ));
    let mut program = Command::new(native.join(format!("program{}", std::env::consts::EXE_SUFFIX)));
    let output = successful(
        process::OwnedChild::start(&mut program, directory)
            .wait(std::time::Duration::from_secs(10)),
    );
    assert_eq!(
        output.stdout,
        b"HttpTlsFailure\nHttpTlsFailure\nHttpTlsFailure\nWebSocketConnectionFailed\n"
    );
    // Every connection starts with a TLS handshake record.
    assert_eq!(server.join().unwrap(), [0x16; 4]);
}

// The chunked end tells a server that it has the whole body, so a body that
// was cancelled or raised a defect must not get one.
#[test]
fn a_request_body_cut_short_is_not_ended() {
    let scratch = tempfile::tempdir().unwrap();
    let directory = scratch.path();
    let input = directory.join("client.ssrg");
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    // It answers nothing and keeps what each client sends.
    let server = std::thread::spawn(move || {
        (0..2)
            .map(|_| {
                use std::io::Read;
                let (mut peer, _) = listener.accept().unwrap();
                peer.set_read_timeout(Some(std::time::Duration::from_secs(10)))
                    .unwrap();
                let mut received = Vec::new();
                let _ = peer.read_to_end(&mut received);
                String::from_utf8_lossy(&received).into_owned()
            })
            .collect::<Vec<_>>()
    });
    let source = r#"import * as http from "std/http"
import * as bytes from "std/bytes"
import * as deferred from "std/deferred"
import * as effects from "std/effect"
import * as streams from "std/stream"
import * as text from "std/text"
import * as time from "std/time"

effect fn wait gate: deferred.Deferred<Never, bytes.Bytes> -> bytes.Bytes = deferred.await gate

effect fn stalled -> bytes.Bytes = do {
  gate <- deferred.make ()
  wait gate
}

fn stalling -> http.Body<{}, Never> =
  http.streamBody (streams.flatMap (\n: Int ->
    if n == 0 then streams.singleton (text.encodeUtf8 "part")
    else streams.fromEffect (stalled ())) (streams.fromArray [0, 1]))

fn part value: Int -> bytes.Bytes = text.encodeUtf8 (show (8 / value))

fn broken -> http.Body<{}, Never> = http.streamBody (streams.map part (streams.fromArray [1, 0]))

pub effect fn main -> Unit with Console, Clock, { httpClient: http.HttpClient } fails String = do {
  url <- http.parseUrl "http://ADDRESS/" |> effects.fromEither |> effects.mapError show
  let request = http.request http.post url
  limit <- time.milliseconds 500 |> effects.fromEither |> effects.mapError show
  result <- effects.timeout limit (effects.attempt (http.exchange (stalling ()) request |> streams.runCollect))
  println (match result {
    Just _ -> "answered"
    Nothing -> "timed out"
  }) |> effects.mapError show
  _ <- effects.attempt (http.exchange (broken ()) request |> streams.runCollect)
  println "unreachable" |> effects.mapError show
}
"#;
    fs::write(&input, source.replace("ADDRESS", &address.to_string())).unwrap();
    let native = directory.join("native");
    successful(bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .args(["experimental", "build-native"])
            .arg(&input)
            .args([
                "--provider",
                "std/clock::Clock=seseragi/runtime-native#clock",
            ])
            .args(["--entry", "main", "--out-dir"])
            .arg(&native),
        directory,
    ));
    let mut program = Command::new(native.join(format!("program{}", std::env::consts::EXE_SUFFIX)));
    let output = process::OwnedChild::start(&mut program, directory)
        .wait(std::time::Duration::from_secs(20));
    // The defect of the second body ends the program.
    assert!(!output.status.success());
    assert_eq!(output.stdout, b"timed out\n");
    let received = server.join().unwrap();
    assert!(
        received[0].ends_with("\r\n\r\n4\r\npart\r\n"),
        "{received:?}"
    );
    assert!(received[1].ends_with("\r\n\r\n1\r\n8\r\n"), "{received:?}");
}

fn serve() -> String {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::sync::{Arc, Condvar, Mutex};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    // Whether the connection of the last /hang request has been closed.
    let hang: Arc<(Mutex<bool>, Condvar)> = Arc::new((Mutex::new(true), Condvar::new()));
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let hang = hang.clone();
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                if reader.read_line(&mut line).is_err() {
                    return;
                }
                let mut parts = line.split_whitespace();
                let method = parts.next().unwrap_or("").to_owned();
                let path = parts.next().unwrap_or("").to_owned();
                let mut length = 0;
                let mut declared = false;
                let mut chunked = false;
                loop {
                    let mut header = String::new();
                    if reader.read_line(&mut header).unwrap_or(0) == 0 || header.trim().is_empty() {
                        break;
                    }
                    if let Some((name, value)) = header.split_once(':') {
                        if name.eq_ignore_ascii_case("content-length") {
                            length = value.trim().parse().unwrap_or(0);
                            declared = true;
                        }
                        if name.eq_ignore_ascii_case("transfer-encoding") {
                            chunked = value.to_ascii_lowercase().contains("chunked");
                        }
                    }
                }
                let plain = |status: &str, headers: &str, body: &[u8]| {
                    let mut response = format!(
                        "HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    )
                    .into_bytes();
                    response.extend_from_slice(body);
                    response
                };
                // Answers before the request body ends, then reads the rest
                // of the request until the client stops sending, so closing
                // the connection never discards the response.
                let early = |stream: &mut std::net::TcpStream,
                             reader: &mut BufReader<std::net::TcpStream>,
                             response: Vec<u8>| {
                    let _ = stream.write_all(&response);
                    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
                    let mut rest = [0u8; 4096];
                    while matches!(reader.read(&mut rest), Ok(read) if read > 0) {}
                    let _ = stream.shutdown(std::net::Shutdown::Both);
                };
                if path == "/reject" {
                    // The body is never read.
                    early(
                        &mut stream,
                        &mut reader,
                        plain("413 Payload Too Large", "", b"too large"),
                    );
                    return;
                }
                if path == "/first" {
                    // Only the first chunk of the body is read.
                    let mut size = String::new();
                    let _ = reader.read_line(&mut size);
                    let size = usize::from_str_radix(size.trim(), 16).unwrap_or(0);
                    let mut chunk = vec![0; size];
                    let _ = reader.read_exact(&mut chunk);
                    let mut answer = b"first ".to_vec();
                    answer.extend_from_slice(&chunk);
                    early(&mut stream, &mut reader, plain("200 OK", "", &answer));
                    return;
                }
                let mut body = vec![0; length];
                let _ = reader.read_exact(&mut body);
                // A request body of unknown length arrives chunked.
                let mut sizes = Vec::new();
                while chunked {
                    let mut size = String::new();
                    if reader.read_line(&mut size).unwrap_or(0) == 0 {
                        break;
                    }
                    let size =
                        usize::from_str_radix(size.trim().split(';').next().unwrap_or(""), 16)
                            .unwrap_or(0);
                    let mut chunk = vec![0; size + 2];
                    if reader.read_exact(&mut chunk).is_err() {
                        break;
                    }
                    if size == 0 {
                        break;
                    }
                    sizes.push(size.to_string());
                    body.extend_from_slice(&chunk[..size]);
                }
                if path == "/hang" {
                    // Never answer; record when the client closes.
                    *hang.0.lock().unwrap() = false;
                    let mut rest = [0u8; 64];
                    while matches!(reader.read(&mut rest), Ok(read) if read > 0) {}
                    *hang.0.lock().unwrap() = true;
                    hang.1.notify_all();
                    return;
                }
                let closed = || {
                    let (closed, changed) = &*hang;
                    let guard = changed
                        .wait_timeout_while(
                            closed.lock().unwrap(),
                            std::time::Duration::from_secs(5),
                            |closed| !*closed,
                        )
                        .unwrap()
                        .0;
                    if *guard {
                        "closed"
                    } else {
                        "open"
                    }
                };
                let response = match path.as_str() {
                    "/text" => plain("200 OK", "", b"hello"),
                    "/trailers" => b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n2\r\nab\r\n2\r\ncd\r\n0\r\nX-T: 1\r\n\r\n".to_vec(),
                    "/early" => {
                        let mut response = b"HTTP/1.1 103 Early Hints\r\nLink: </a>\r\n\r\n".to_vec();
                        response.extend(plain("200 OK", "", b"early"));
                        response
                    }
                    "/closed" => plain("200 OK", "", closed().as_bytes()),
                    "/chunked" => b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n2\r\nab\r\n2\r\ncd\r\n0\r\n\r\n".to_vec(),
                    "/empty" => b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n".to_vec(),
                    "/headers" => plain("200 OK", "X-Multi: a\r\nX-Multi: b\r\n", b"ok"),
                    "/big" => plain("200 OK", "", &[b'x'; 100]),
                    // How the request body was framed.
                    "/framing" => {
                        let framing = if chunked {
                            format!("chunks {}", sizes.join(","))
                        } else if declared {
                            format!("length {length}")
                        } else {
                            "none".into()
                        };
                        plain("200 OK", "", framing.as_bytes())
                    }
                    "/echo" => {
                        let mut echoed = format!("{method} {} ", body.len()).into_bytes();
                        echoed.extend_from_slice(&body);
                        plain("200 OK", "", &echoed)
                    }
                    _ => plain("404 Not Found", "", b"not found"),
                };
                let _ = stream.write_all(&response);
                let _ = stream.shutdown(std::net::Shutdown::Both);
            });
        }
    });
    base
}

#[test]
fn http_exchanges_match_bun_node_and_native() {
    let scratch = Scratch(std::env::temp_dir().join(format!(
        "seseragi-native-http-client-{}",
        std::process::id()
    )));
    fs::create_dir(&scratch.0).unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let base = serve();
    let source = root.join("examples/spec/fixtures/rust-backend/http-client.ssrg");
    let expected = fs::read(source.with_extension("stdout")).unwrap();
    let directory = scratch.0.join("http-client");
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
            .env("PATH", ""),
        &directory,
    ));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&expected),
        "native"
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
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&expected),
            "{engine}"
        );
    }
}

// A port that was free a moment ago, for a server under test.
fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

// The program's own HttpClient talks to its std/http/server, with plain
// responses and with Server-Sent Events. The process target serves with
// Bun's provider, so the TS side runs on Bun.
#[test]
fn http_server_matches_bun_and_native() {
    let scratch = Scratch(std::env::temp_dir().join(format!(
        "seseragi-native-http-server-{}",
        std::process::id()
    )));
    fs::create_dir(&scratch.0).unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    // Whether the program uses the native Clock.
    for (name, clock) in [("http-server", true), ("sse-server", false)] {
        let source = root.join(format!("examples/spec/fixtures/rust-backend/{name}.ssrg"));
        let expected = fs::read(source.with_extension("stdout")).unwrap();
        let directory = scratch.0.join(name);
        fs::create_dir(&directory).unwrap();
        let input = process::copy_input(&source, &directory);
        let native = directory.join("native");
        let mut build = Command::new(env!("CARGO_BIN_EXE_seseragi"));
        build
            .args(["experimental", "build-native"])
            .arg(&input)
            .args(["--entry", "main"]);
        if clock {
            build.args([
                "--provider",
                "std/clock::Clock=seseragi/runtime-native#clock",
            ]);
        }
        successful(bounded(build.args(["--out-dir"]).arg(&native), &directory));
        let output = successful(bounded(
            Command::new(native.join(format!("program{}", std::env::consts::EXE_SUFFIX)))
                .arg(free_port().to_string())
                .env("PATH", "")
                .env("SESERAGI_NATIVE_METRICS", "1"),
            &directory,
        ));
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&expected),
            "{name} native"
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
        let output = successful(bounded(
            Command::new(runtime("bun", &directory))
                .arg(&entry)
                .arg(free_port().to_string())
                .env("PATH", ""),
            &directory,
        ));
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&expected),
            "{name} bun"
        );
    }
}

// Sends raw bytes, asks the server to close the connection, and reads until it
// does. With
// `continued`, the rest is sent after the interim 100 response.
fn exchange(port: u16, request: &[u8], continued: Option<&[u8]>) -> String {
    use std::io::{Read, Write};
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(30)))
        .unwrap();
    let host = b"Host: x\r\n";
    let request = match request.windows(host.len()).position(|bytes| bytes == host) {
        Some(at) => {
            let (before, after) = request.split_at(at + host.len());
            [before, b"Connection: close\r\n", after].concat()
        }
        None => request.to_vec(),
    };
    stream.write_all(&request).unwrap();
    let mut response = Vec::new();
    if let Some(rest) = continued {
        let interim = b"HTTP/1.1 100 Continue\r\n\r\n";
        let mut head = vec![0; interim.len()];
        stream.read_exact(&mut head).unwrap();
        assert_eq!(head, interim);
        stream.write_all(rest).unwrap();
    }
    let _ = stream.read_to_end(&mut response);
    String::from_utf8_lossy(&response).into_owned()
}

// What the TS hosts leave to each host's HTTP stack, on the native server:
// request framing, refused requests, and handlers that end in a Defect.
#[test]
fn native_http_server_speaks_http1() {
    let scratch = Scratch(std::env::temp_dir().join(format!(
        "seseragi-native-http-protocol-{}",
        std::process::id()
    )));
    fs::create_dir(&scratch.0).unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let source = root.join("examples/spec/fixtures/rust-backend/http-server-protocol.ssrg");
    let directory = scratch.0.join("http-server-protocol");
    fs::create_dir(&directory).unwrap();
    let input = process::copy_input(&source, &directory);
    let native = directory.join("native");
    successful(bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .args(["experimental", "build-native"])
            .arg(&input)
            .args(["--entry", "main", "--out-dir"])
            .arg(&native),
        &directory,
    ));
    let port = free_port();
    let mut server = process::OwnedChild::start(
        Command::new(native.join(format!("program{}", std::env::consts::EXE_SUFFIX)))
            .arg(port.to_string())
            .env("PATH", ""),
        &directory,
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !fs::read_to_string(directory.join("stdout"))
        .unwrap()
        .contains("listening")
    {
        assert!(std::time::Instant::now() < deadline, "server did not start");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let close = "connection: close\r\n\r\n";
    assert_eq!(
        exchange(port, b"GET /status HTTP/1.1\r\nHost: x\r\n\r\n", None),
        format!("HTTP/1.1 500 Internal Server Error\r\ncontent-length: 0\r\n{close}")
    );
    assert_eq!(
        exchange(port, b"GET /header HTTP/1.1\r\nHost: x\r\n\r\n", None),
        format!("HTTP/1.1 500 Internal Server Error\r\ncontent-length: 0\r\n{close}")
    );
    // An empty chunk ends the response before its last chunk.
    assert_eq!(
        exchange(port, b"GET /chunk HTTP/1.1\r\nHost: x\r\n\r\n", None),
        format!("HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n{close}2\r\nab\r\n")
    );
    let streamed = format!(
        "HTTP/1.1 200 OK\r\ncontent-type: text/plain\r\ntransfer-encoding: chunked\r\n{close}"
    );
    assert_eq!(
        exchange(port, b"GET /stream HTTP/1.1\r\nHost: x\r\n\r\n", None),
        format!("{streamed}2\r\nab\r\n2\r\ncd\r\n0\r\n\r\n")
    );
    assert_eq!(
        exchange(port, b"HEAD /stream HTTP/1.1\r\nHost: x\r\n\r\n", None),
        streamed
    );
    // A status without a body ends after its head.
    assert_eq!(
        exchange(port, b"GET /none HTTP/1.1\r\nHost: x\r\n\r\n", None),
        format!("HTTP/1.1 204 No Content\r\n{close}")
    );
    // A body that is not sent is not read, so one that never ends is released.
    assert_eq!(
        exchange(port, b"HEAD /endless HTTP/1.1\r\nHost: x\r\n\r\n", None),
        format!("HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n{close}")
    );
    assert_eq!(
        exchange(port, b"GET /endless-none HTTP/1.1\r\nHost: x\r\n\r\n", None),
        format!("HTTP/1.1 204 No Content\r\n{close}")
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !exchange(port, b"GET /released HTTP/1.1\r\nHost: x\r\n\r\n", None).ends_with("\r\n\r\n2")
    {
        assert!(
            std::time::Instant::now() < deadline,
            "a body was not released"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let echoed = |method: &str, body: &str| {
        format!(
            "HTTP/1.1 200 OK\r\nx-method: {method}\r\ncontent-length: {}\r\n{close}{body}",
            body.len()
        )
    };
    assert_eq!(
        exchange(
            port,
            b"POST /echo HTTP/1.1\r\nHost: x\r\nContent-Length: 3\r\n\r\nabc",
            None
        ),
        echoed("POST", "abc")
    );
    // HTTP/1.0 requests may leave the host out.
    assert_eq!(
        exchange(port, b"GET /echo HTTP/1.0\r\n\r\n", None),
        echoed("GET", "")
    );
    // Fetch upper-cases the standard methods, and only those.
    assert_eq!(
        exchange(
            port,
            b"post /echo HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2;x=y\r\nde\r\n0\r\nx-t: 1\r\n\r\n",
            None
        ),
        echoed("POST", "abcde")
    );
    assert_eq!(
        exchange(
            port,
            b"patch /echo HTTP/1.1\r\nHost: x\r\nContent-Length: 1\r\n\r\nz",
            None
        ),
        echoed("patch", "z")
    );
    assert_eq!(
        exchange(
            port,
            b"POST /echo HTTP/1.1\r\nHost: x\r\nContent-Length: 2\r\nExpect: 100-continue\r\n\r\n",
            Some(b"hi")
        ),
        echoed("POST", "hi")
    );
    let refused = |status: &str, body: &str| {
        format!(
            "HTTP/1.1 {status}\r\ncontent-type: text/plain; charset=utf-8\r\ncontent-length: {}\r\n{close}{body}",
            body.len()
        )
    };
    assert_eq!(
        exchange(
            port,
            b"POST /echo HTTP/1.1\r\nHost: x\r\nContent-Length: 8388609\r\n\r\n",
            None
        ),
        refused("413 Payload Too Large", "Request body too large")
    );
    assert_eq!(
        exchange(
            port,
            b"POST /echo HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\n\r\n800001\r\n",
            None
        ),
        refused("413 Payload Too Large", "Request body too large")
    );
    for request in [
        &b"GARBAGE\r\n\r\n"[..],
        b"GET /echo HTTP/2.0\r\nHost: x\r\n\r\n",
        b"GET /echo HTTP/1.1\r\nHost: x\r\nContent-Length: 1\r\nTransfer-Encoding: chunked\r\n\r\n",
        b"GET /echo HTTP/1.1\r\nHost: a/b\r\n\r\n",
        b"GET /echo HTTP/1.1\r\n\r\n",
    ] {
        assert_eq!(
            exchange(port, request, None),
            refused("400 Bad Request", "")
        );
    }
    // The request line and the headers share a limit of 16 KiB.
    let filled = |start: &str, length: usize, end: &str| {
        let fill = "a".repeat(length - start.len() - end.len());
        format!("{start}{fill}{end}").into_bytes()
    };
    let line_end = " HTTP/1.1\r\nhost: x\r\nconnection: close\r\n\r\n";
    let header = "GET /echo HTTP/1.1\r\nhost: x\r\nX-A: ";
    assert_eq!(
        exchange(port, &filled("GET /echo?", 16384, line_end), None),
        echoed("GET", "")
    );
    for request in [filled("GET /echo?", 16385, ""), filled(header, 16385, "")] {
        assert_eq!(
            exchange(port, &request, None),
            refused("431 Request Header Fields Too Large", "")
        );
    }
    // A connection cut inside the request line is refused. One closed before
    // it sends anything gets no answer.
    for (request, expected) in [
        (&b"GET /echo"[..], refused("400 Bad Request", "")),
        (b"", String::new()),
    ] {
        use std::io::{Read, Write};
        let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(30)))
            .unwrap();
        stream.write_all(request).unwrap();
        stream.shutdown(std::net::Shutdown::Write).unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        assert_eq!(response, expected);
    }
    // Without `Connection: close`, the connection takes the next request, also
    // when it arrived before the response. A handler that fails and a response
    // without a body leave it open.
    let kept = "connection: keep-alive\r\nkeep-alive: timeout=5\r\n\r\n";
    let requests = b"GET /stream HTTP/1.1\r\nHost: x\r\n\r\n\
        HEAD /stream HTTP/1.1\r\nHost: x\r\n\r\n\
        GET /none HTTP/1.1\r\nHost: x\r\n\r\n\
        GET /status HTTP/1.1\r\nHost: x\r\n\r\n\
        POST /echo HTTP/1.1\r\nHost: x\r\nContent-Length: 3\r\n\r\nabc\
        POST /echo HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nde\r\n0\r\n\r\n\
        GET /echo HTTP/1.1\r\nhost: x\r\nconnection: x, Close\r\n\r\n\
        GET /never-read HTTP/1.1\r\nhost: x\r\n\r\n";
    let streamed_head = streamed.replace(close, kept);
    let expected = [
        format!("{streamed_head}2\r\nab\r\n2\r\ncd\r\n0\r\n\r\n"),
        streamed_head,
        format!("HTTP/1.1 204 No Content\r\n{kept}"),
        format!("HTTP/1.1 500 Internal Server Error\r\ncontent-length: 0\r\n{kept}"),
        echoed("POST", "abc").replace(close, kept),
        echoed("POST", "de").replace(close, kept),
        echoed("GET", ""),
    ];
    let mut client = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    client
        .set_read_timeout(Some(std::time::Duration::from_secs(30)))
        .unwrap();
    std::io::Write::write_all(&mut client, requests).unwrap();
    let mut responses = Vec::new();
    let _ = std::io::Read::read_to_end(&mut client, &mut responses);
    assert_eq!(String::from_utf8_lossy(&responses), expected.concat());
    // A connection that waits for its next request.
    let mut waiting = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    waiting
        .set_read_timeout(Some(std::time::Duration::from_secs(30)))
        .unwrap();
    std::io::Write::write_all(&mut waiting, b"GET /echo HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
    let mut response = vec![0; echoed("GET", "").replace(close, kept).len()];
    std::io::Read::read_exact(&mut waiting, &mut response).unwrap();
    // The whole response arrives before the request fails.
    assert_eq!(
        exchange(port, b"GET /unreleasable HTTP/1.1\r\nHost: x\r\n\r\n", None),
        format!("HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n{close}2\r\nab\r\n0\r\n\r\n")
    );
    // A request that fails while the server closes does not fail the program.
    let mut unreleasable = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    unreleasable
        .set_read_timeout(Some(std::time::Duration::from_secs(30)))
        .unwrap();
    std::io::Write::write_all(
        &mut unreleasable,
        b"GET /unreleasable-endless HTTP/1.1\r\nHost: x\r\n\r\n",
    )
    .unwrap();
    std::io::Read::read_exact(&mut unreleasable, &mut [0]).unwrap();
    // Closing the server cuts the connection of the request that closes it,
    // as Bun's forced stop does.
    let stopping = std::time::Instant::now();
    exchange(port, b"GET /stop HTTP/1.1\r\nHost: x\r\n\r\n", None);
    // It also cuts the connections that only wait.
    assert_eq!(std::io::Read::read(&mut waiting, &mut [0]).unwrap_or(0), 0);
    assert!(stopping.elapsed() < std::time::Duration::from_secs(4));
    let output = successful(server.wait(std::time::Duration::from_secs(60)));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "listening\n");
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "native HTTP server: request handler failed: HTTP server response status must be 200 through 599\n\
         native HTTP server: request handler failed: HTTP header is invalid\n\
         native HTTP server: request handler failed: HTTP server response body chunks must contain 1 through 65536 bytes\n\
         native HTTP server: request handler failed: HTTP server response status must be 200 through 599\n\
         native HTTP server: request handler failed: Seseragi Int division by zero\n\
         native HTTP server: request handler failed: Seseragi Int division by zero\n"
    );
}

// `attempt` catches failures only, so a defect of a stream given to a provider
// must end the program on every target.
fn a_division_by_zero_ends_the_program(input: &Path) {
    let directory = input.parent().unwrap();
    let native = directory.join("native");
    successful(bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .args(["experimental", "build-native"])
            .arg(input)
            .args(["--entry", "main", "--out-dir"])
            .arg(&native),
        directory,
    ));
    let ts = directory.join("ts");
    successful(bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .arg("build")
            .arg(input)
            .args(["--target", "process", "--out-dir"])
            .arg(&ts),
        directory,
    ));
    let mut programs = vec![(
        "native",
        Command::new(native.join(format!("program{}", std::env::consts::EXE_SUFFIX))),
    )];
    for engine in ["bun", "node"] {
        let mut command = Command::new(runtime(engine, directory));
        command.arg(ts.join("entry.js"));
        programs.push((engine, command));
    }
    for (engine, mut program) in programs {
        let output = process::OwnedChild::start(&mut program, directory)
            .wait(std::time::Duration::from_secs(20));
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{engine}");
        assert_eq!(output.stdout, b"started\n", "{engine}");
        assert!(stderr.to_lowercase().contains("zero"), "{engine}: {stderr}");
    }
}

#[test]
fn a_defect_of_a_request_body_ends_the_program() {
    let scratch = tempfile::tempdir().unwrap();
    let directory = scratch.path();
    let input = directory.join("client.ssrg");
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    // It answers nothing and waits until each client leaves.
    let server = std::thread::spawn(move || {
        for _ in 0..3 {
            let (mut peer, _) = listener.accept().unwrap();
            peer.set_read_timeout(Some(std::time::Duration::from_secs(20)))
                .unwrap();
            let _ = std::io::copy(&mut peer, &mut std::io::sink());
        }
    });
    let source = r#"import * as http from "std/http"
import * as bytes from "std/bytes"
import * as effects from "std/effect"
import * as streams from "std/stream"
import * as text from "std/text"

fn part value: Int -> bytes.Bytes = text.encodeUtf8 (show (8 / value))

fn broken -> http.Body<{}, Never> = http.streamBody (streams.map part (streams.fromArray [1, 0]))

pub effect fn main -> Unit with Console, { httpClient: http.HttpClient } fails String = do {
  url <- http.parseUrl "http://ADDRESS/" |> effects.fromEither |> effects.mapError show
  println "started" |> effects.mapError show
  _ <- effects.attempt (http.exchange (broken ()) (http.request http.post url) |> streams.runCollect)
  println "unreachable" |> effects.mapError show
}
"#;
    fs::write(&input, source.replace("ADDRESS", &address.to_string())).unwrap();
    a_division_by_zero_ends_the_program(&input);
    server.join().unwrap();
}

#[cfg(unix)]
#[test]
fn a_defect_of_a_child_input_ends_the_program() {
    let scratch = tempfile::tempdir().unwrap();
    let input = scratch.path().join("child.ssrg");
    let source = r#"import * as child from "std/child-process"
import * as effects from "std/effect"
import * as streams from "std/stream"
import * as text from "std/text"

fn part value: Int -> child.ChildInput = child.WriteChildStdin (text.encodeUtf8 (show (8 / value)))

pub effect fn main -> Unit with Console, { childProcesses: child.ChildProcesses } fails String = do {
  cat <- child.command (child.SearchPath "cat") |> effects.fromEither |> effects.mapError show
  println "started" |> effects.mapError show
  _ <- effects.attempt (child.runStreaming (streams.map part (streams.fromArray [1, 0])) cat |> streams.runCollect)
  println "unreachable" |> effects.mapError show
}
"#;
    fs::write(&input, source).unwrap();
    a_division_by_zero_ends_the_program(&input);
}

#[test]
fn http_server_listen_and_serve_once_validate_options_like_ts() {
    let scratch = tempfile::tempdir().unwrap();
    let occupied = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let occupied_port = occupied.local_addr().unwrap().port();
    let run_case = |target: &str, name: &str, source: &str| {
        let path = scratch.path().join(name);
        fs::write(&path, source).unwrap();
        let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_seseragi"));
        cmd.args(["run", "--target", target]).arg(&path);
        cmd.output().unwrap()
    };
    for (op, label, host, port) in [
        ("listen", "listen-port-neg", "\"127.0.0.1\"", -1i64),
        ("listen", "listen-port-big", "\"127.0.0.1\"", 65536),
        ("listen", "listen-host-empty", "\"\"", 0),
        ("listen", "listen-host-space", "\" 127.0.0.1 \"", 0),
        ("listen", "listen-host-bom", "\"localhost\\u{feff}\"", 0),
        ("listen", "listen-host-crlf", "\"local\\r\\nhost\"", 0),
        ("listen", "listen-host-nul", "\"127.0.0.1\\0bad\"", 0),
        ("serveOnce", "serve-port-neg", "\"127.0.0.1\"", -1),
        ("serveOnce", "serve-host-crlf", "\"local\\r\\nhost\"", 0),
    ] {
        let body = if op == "listen" {
            format!(
                "res <- e.attempt (hs.listen {{ hostname: {host}, port: {port}, handler: \\_ -> e.succeed (hs.textResponse 200 empty \"ok\") }})\n  match res {{ Left err -> println (hs.errorMessage err); Right h -> hs.close h }}"
            )
        } else {
            format!(
                "res <- e.attempt (hs.serveOnce {{ hostname: {host}, port: {port}, handler: \\_ -> e.succeed (hs.textResponse 200 empty \"ok\") }})\n  match res {{ Left err -> println (hs.errorMessage err); Right _ -> println \"OK\" }}"
            )
        };
        let source = format!(
            "import * as hs from \"std/http/server\"\nimport * as e from \"std/effect\"\npub effect fn main -> Unit with Console, httpServer: hs.HttpServer fails ConsoleError = do {{\n  let empty: Array<hs.HttpHeader> = []\n  {body}\n}}\n"
        );
        for target in ["process", "native"] {
            let output = run_case(target, &format!("{label}.ssrg"), &source);
            assert_eq!(
                output.status.code(),
                Some(70),
                "{label} ({target}): {output:?}"
            );
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                stderr.contains("Seseragi Defect: HTTP server options are invalid"),
                "{label} ({target}): {stderr}"
            );
            // Native call-site source location for AcquireRelease defects is fixed in #2416.
            if target == "process" {
                assert!(
                    stderr.contains(&format!("{label}.ssrg:")),
                    "{label} ({target}): missing source location in {stderr}"
                );
            }
        }
    }

    // Well-formed but unresolvable hostname and already-in-use port stay HttpServerError.
    for (label, host, port) in [
        ("unresolvable", "\"nonexistent.invalid\"", 0i64),
        ("nel-hostname", "\"127.0.0.1\\u{85}\"", 0i64),
        ("occupied", "\"127.0.0.1\"", i64::from(occupied_port)),
    ] {
        let source = format!(
            "import * as hs from \"std/http/server\"\nimport * as e from \"std/effect\"\npub effect fn main -> Unit with Console, httpServer: hs.HttpServer fails ConsoleError = do {{\n  let empty: Array<hs.HttpHeader> = []\n  res <- e.attempt (hs.listen {{ hostname: {host}, port: {port}, handler: \\_ -> e.succeed (hs.textResponse 200 empty \"ok\") }})\n  match res {{ Left _ -> println \"typed-error\"; Right h -> do {{ hs.close h; println \"unexpected\" }} }}\n}}\n"
        );
        for target in ["process", "native"] {
            let output = run_case(target, &format!("{label}.ssrg"), &source);
            assert_eq!(
                output.status.code(),
                Some(0),
                "{label} ({target}): {output:?}"
            );
            assert_eq!(
                String::from_utf8_lossy(&output.stdout),
                "typed-error\n",
                "{label} ({target}): {output:?}"
            );
        }
    }
    drop(occupied);
}
