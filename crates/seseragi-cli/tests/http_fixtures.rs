//! Runs the project fixtures whose `services.json` describes HTTP exchanges.
//!
//! The program runs as a user runs it. A server in this process answers from
//! the scenario, so nothing reaches the network. A scenario for `127.0.0.1` is
//! served on the port its URL names; any other host reaches the server through
//! `HTTP_PROXY`, which the small-response functions follow and `exchange` does
//! not.

#[path = "support/project_stdout.rs"]
mod project_stdout;

use std::{
    fs,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::Command,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};

use serde::Deserialize;

/// Headers the client adds to every request; a scenario does not list them.
const TRANSPORT_HEADERS: [&str; 8] = [
    "accept",
    "accept-encoding",
    "connection",
    "content-length",
    "host",
    "proxy-connection",
    "transfer-encoding",
    "user-agent",
];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Services {
    schema: u32,
    http: Vec<Exchange>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Exchange {
    request: Request,
    events: Vec<Event>,
}

#[derive(Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Request {
    method: String,
    url: String,
    headers: Vec<(String, String)>,
    body_hex: String,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all_fields = "camelCase", deny_unknown_fields)]
enum Event {
    ResponseStarted {
        version: String,
        status: u16,
        headers: Vec<(String, String)>,
    },
    ResponseBodyChunk {
        bytes_hex: String,
    },
    ResponseTrailers {
        headers: Vec<(String, String)>,
    },
}

fn bytes(hex: &str) -> Vec<u8> {
    assert!(hex.len() % 2 == 0, "odd hexadecimal length: {hex}");
    (0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
        .collect()
}

fn read_request(connection: &mut TcpStream) -> Request {
    connection
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut received = Vec::new();
    let mut buffer = [0_u8; 1024];
    let mut fill = |received: &mut Vec<u8>| {
        let count = connection.read(&mut buffer).unwrap();
        assert!(count > 0, "the client closed before its request ended");
        received.extend_from_slice(&buffer[..count]);
    };
    let head_end = loop {
        if let Some(end) = received.windows(4).position(|part| part == b"\r\n\r\n") {
            break end;
        }
        fill(&mut received);
    };
    let head = String::from_utf8(received[..head_end].to_vec()).unwrap();
    let mut lines = head.split("\r\n");
    let mut start = lines.next().unwrap().split(' ');
    let (method, url) = (start.next().unwrap(), start.next().unwrap());
    let headers = lines
        .map(|line| {
            let (name, value) = line.split_once(':').unwrap();
            (name.to_ascii_lowercase(), value.trim().to_owned())
        })
        .collect::<Vec<_>>();
    assert!(
        headers.iter().all(|(name, _)| name != "transfer-encoding"),
        "the scenario server reads only bodies with a known length"
    );
    let length = headers
        .iter()
        .find(|(name, _)| name == "content-length")
        .map_or(0, |(_, value)| value.parse::<usize>().unwrap());
    let body_start = head_end + 4;
    while received.len() < body_start + length {
        fill(&mut received);
    }
    // A proxy receives the whole URL, and a server only its path.
    let url = if url.starts_with('/') {
        let host = headers.iter().find(|(name, _)| name == "host").unwrap();
        format!("http://{}{url}", host.1)
    } else {
        url.to_owned()
    };
    Request {
        method: method.to_owned(),
        url,
        headers: headers
            .into_iter()
            .filter(|(name, _)| !TRANSPORT_HEADERS.contains(&name.as_str()))
            .collect(),
        body_hex: received[body_start..]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
    }
}

fn answer(connection: &mut TcpStream, events: &[Event]) {
    let trailer_names = events
        .iter()
        .filter_map(|event| match event {
            Event::ResponseTrailers { headers } => Some(headers),
            _ => None,
        })
        .flatten()
        .map(|(name, _)| name.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let mut ended = false;
    for (index, event) in events.iter().enumerate() {
        assert_eq!(
            matches!(event, Event::ResponseStarted { .. }),
            index == 0,
            "a response starts exactly once"
        );
        match event {
            Event::ResponseStarted {
                version,
                status,
                headers,
            } => {
                assert_eq!(version, "Http1_1", "the scenario server speaks HTTP/1.1");
                let mut head = format!(
                    "HTTP/1.1 {status} Scenario\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n"
                );
                if !trailer_names.is_empty() {
                    head.push_str(&format!("Trailer: {trailer_names}\r\n"));
                }
                for (name, value) in headers {
                    head.push_str(&format!("{name}: {value}\r\n"));
                }
                connection
                    .write_all(format!("{head}\r\n").as_bytes())
                    .unwrap();
            }
            Event::ResponseBodyChunk { bytes_hex } => {
                let chunk = bytes(bytes_hex);
                let mut framed = format!("{:x}\r\n", chunk.len()).into_bytes();
                framed.extend_from_slice(&chunk);
                framed.extend_from_slice(b"\r\n");
                connection.write_all(&framed).unwrap();
            }
            Event::ResponseTrailers { headers } => {
                ended = true;
                let mut end = "0\r\n".to_owned();
                for (name, value) in headers {
                    end.push_str(&format!("{name}: {value}\r\n"));
                }
                connection
                    .write_all(format!("{end}\r\n").as_bytes())
                    .unwrap();
            }
        }
        connection.flush().unwrap();
        // Each event reaches the program as its own read.
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(ended, "a scenario ends its response with ResponseTrailers");
}

/// Answers the exchanges in order until the program ends. Returns how many
/// were used; a request that does not match the next exchange is a failure.
fn serve(listener: &TcpListener, exchanges: &[Exchange], finished: &AtomicBool) -> usize {
    listener.set_nonblocking(true).unwrap();
    let mut used = 0;
    loop {
        // Read the flag first, so a connection made before the program ended
        // is still seen.
        let last = finished.load(Ordering::SeqCst);
        match listener.accept() {
            Ok((mut connection, _)) => {
                connection.set_nonblocking(false).unwrap();
                let request = read_request(&mut connection);
                let exchange = exchanges
                    .get(used)
                    .unwrap_or_else(|| panic!("no exchange is left for {request:?}"));
                assert_eq!(request, exchange.request);
                answer(&mut connection, &exchange.events);
                used += 1;
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                if last {
                    return used;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(error) => panic!("{error}"),
        }
    }
}

fn copy_directory(source: &Path, destination: &Path) {
    fs::create_dir_all(destination).unwrap();
    for entry in fs::read_dir(source).unwrap() {
        let entry = entry.unwrap();
        let to = destination.join(entry.file_name());
        if entry.path().is_dir() {
            copy_directory(&entry.path(), &to);
        } else if entry.file_name() != "seseragi.lock" {
            fs::copy(entry.path(), to).unwrap();
        }
    }
}

fn run_fixture(name: &str) {
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/spec/fixtures/projects")
        .join(name);
    let services: Services =
        serde_json::from_str(&fs::read_to_string(fixture.join("services.json")).unwrap()).unwrap();
    assert_eq!(services.schema, 1);
    let scratch = tempfile::tempdir().unwrap();
    let package = scratch.path().join("project");
    copy_directory(&fixture, &package);
    let locked = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .args(["lock", "update"])
        .arg(&package)
        .output()
        .unwrap();
    assert!(
        locked.status.success(),
        "{}",
        String::from_utf8_lossy(&locked.stderr)
    );

    let authority = |url: &str| {
        let rest = url.strip_prefix("http://").expect("an http: URL");
        rest.split('/').next().unwrap().to_owned()
    };
    let host = authority(&services.http[0].request.url);
    assert!(
        services
            .http
            .iter()
            .all(|exchange| authority(&exchange.request.url) == host),
        "a scenario uses one host"
    );
    let local = host.starts_with("127.0.0.1:");
    let listener = TcpListener::bind(if local { host.as_str() } else { "127.0.0.1:0" }).unwrap();
    let proxy = format!("http://{}", listener.local_addr().unwrap());
    let finished = Arc::new(AtomicBool::new(false));
    let expected = services.http.len();
    let server = std::thread::spawn({
        let finished = Arc::clone(&finished);
        move || serve(&listener, &services.http, &finished)
    });
    let mut command = Command::new(env!("CARGO_BIN_EXE_seseragi"));
    for variable in [
        "http_proxy",
        "HTTP_PROXY",
        "all_proxy",
        "ALL_PROXY",
        "no_proxy",
        "NO_PROXY",
    ] {
        command.env_remove(variable);
    }
    if !local {
        command.env("HTTP_PROXY", proxy);
    }
    let output = command
        .args(["run", "--target", "process"])
        .arg(&package)
        .output()
        .unwrap();
    finished.store(true, Ordering::SeqCst);
    let used = server.join().unwrap();

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{stderr}");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        fs::read_to_string(project_stdout::expected_file(&fixture)).unwrap()
    );
    assert_eq!(stderr, "");
    assert_eq!(used, expected, "every exchange is used");
}

#[test]
fn a_response_outside_the_success_range_is_not_a_failure() {
    run_fixture("http-non-success-response");
}

#[test]
fn streams_response_events_with_demand_and_trailers() {
    run_fixture("http-stream-events");
}
