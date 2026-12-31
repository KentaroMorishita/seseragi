//! WebSocket connections through the ABI bridge against servers in this
//! process, with the certificates and TLS server of `tests`.
use crate::frame::{
    native_ws_accept, native_ws_close_payload, native_ws_encode, native_ws_read_frames,
    NativeWsEnd, NativeWsEvent, NativeWsIncoming,
};
use crate::tests::{
    closed, read_head, test_roots, tls_server, Peer, EXPIRED, LOCALHOST, OTHER, TLS12, TLS13, WAIT,
};
use crate::websocket::provider;
use seseragi_provider_abi::bridge::{
    lend, prepare_call, start_call, start_subscription, CallOutcome, Subscription,
    SubscriptionEvent,
};
use seseragi_provider_abi::{HandleToken, Provider, Value};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::mpsc;

fn options(port: u16, protocols: &[&str], capacity: i64) -> Value {
    options_at(format!("wss://localhost:{port}/s?q"), protocols, capacity)
}

fn options_at(url: String, protocols: &[&str], capacity: i64) -> Value {
    Value::record([
        ("url", Value::String(url)),
        (
            "protocols",
            Value::Array(
                protocols
                    .iter()
                    .map(|protocol| Value::String((*protocol).into()))
                    .collect(),
            ),
        ),
        ("receiveBuffer", Value::Int(capacity)),
    ])
}

fn call(provider: &Provider, operation: &str, input: Value) -> CallOutcome {
    start_call(provider, operation, input).unwrap().wait()
}

fn connect(provider: &Provider, options: Value) -> HandleToken {
    match call(provider, "connect", options) {
        CallOutcome::Success(Value::Handle(handle)) => handle,
        outcome => panic!("{outcome:?}"),
    }
}

/// The tag and message of a typed failure.
fn refusal(outcome: CallOutcome) -> (String, String) {
    match outcome {
        CallOutcome::Failure(value) => failure(value),
        outcome => panic!("{outcome:?}"),
    }
}

fn failure(value: Value) -> (String, String) {
    match value {
        Value::Variant { tag, value } => match *value {
            Value::String(message) => (tag, message),
            value => panic!("{value:?}"),
        },
        value => panic!("{value:?}"),
    }
}

fn send(provider: &Provider, connection: &HandleToken, message: Value) -> CallOutcome {
    let input = Value::record([
        ("connection", Value::Handle(lend(connection))),
        ("message", message),
    ]);
    call(provider, "send", input)
}

fn close(provider: &Provider, connection: &HandleToken, code: i64, reason: &str) {
    let input = Value::record([
        ("connection", Value::Handle(lend(connection))),
        ("code", Value::Int(code)),
        ("reason", Value::String(reason.into())),
    ]);
    assert!(matches!(
        call(provider, "closeConnection", input),
        CallOutcome::Success(Value::Unit)
    ));
}

fn receive(provider: &Provider, connection: &HandleToken, demand: u64) -> Subscription {
    let handle = Value::Handle(lend(connection));
    start_subscription(provider, "receive", handle, demand)
        .unwrap()
        .unwrap()
}

fn text(text: &str) -> Value {
    Value::variant("TextMessage", Value::String(text.into()))
}

fn bytes(bytes: &[u8]) -> Value {
    Value::variant("BytesMessage", Value::Bytes(bytes.to_vec()))
}

fn remote_closed(code: i64, reason: &str, clean: bool) -> Value {
    Value::variant(
        "RemoteClosed",
        Value::record([
            ("code", Value::Int(code)),
            ("reason", Value::String(reason.into())),
            ("wasClean", Value::Bool(clean)),
        ]),
    )
}

fn next(subscription: &Subscription) -> Value {
    match subscription.next() {
        Some(SubscriptionEvent::Next(value)) => value,
        event => panic!("{event:?}"),
    }
}

/// Answers the opening handshake and returns its request.
fn accept(peer: &mut (impl Read + Write), protocol: &str) -> String {
    let head = read_head(peer);
    let key = head
        .lines()
        .find_map(|line| line.strip_prefix("Sec-WebSocket-Key: "))
        .unwrap();
    let accept = native_ws_accept(key);
    write!(peer, "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n{protocol}\r\n").unwrap();
    head
}

/// Sends every message back until the client closes, then the same close.
fn echo(mut peer: Peer) {
    loop {
        let mut head = [0; 2];
        // One frame at a time, since the reader below ends with its input.
        peer.read_exact(&mut head).unwrap();
        let mut frame = head.to_vec();
        let length = match head[1] & 0x7f {
            126 => {
                let mut length = [0; 2];
                peer.read_exact(&mut length).unwrap();
                frame.extend(length);
                u16::from_be_bytes(length).into()
            }
            127 => {
                let mut length = [0; 8];
                peer.read_exact(&mut length).unwrap();
                frame.extend(length);
                u64::from_be_bytes(length) as usize
            }
            length => length.into(),
        };
        let mut rest = vec![0; length + 4];
        peer.read_exact(&mut rest).unwrap();
        frame.extend(rest);
        let mut answer = Vec::new();
        let end = native_ws_read_frames(&mut frame.as_slice(), true, |incoming| {
            answer = match incoming {
                NativeWsIncoming::Message(NativeWsEvent::Text(text)) => {
                    native_ws_encode(1, text.as_bytes(), None)
                }
                NativeWsIncoming::Message(NativeWsEvent::Bytes(bytes)) => {
                    native_ws_encode(2, &bytes, None)
                }
                _ => panic!("unexpected frame"),
            };
        });
        if let NativeWsEnd::Closed(code, reason) = end {
            let payload = native_ws_close_payload(code, &reason);
            peer.write_all(&native_ws_encode(8, &payload, None))
                .unwrap();
            closed(&mut peer);
            return;
        }
        peer.write_all(&answer).unwrap();
    }
}

#[test]
fn wss_carries_text_and_bytes_over_tls_1_2_and_1_3() {
    for version in [&TLS12, &TLS13] {
        let (request, requested) = mpsc::channel();
        let port = tls_server(LOCALHOST, version, move |mut peer| {
            let head = accept(&mut peer, "Sec-WebSocket-Protocol: b\r\n");
            request.send(head).unwrap();
            echo(peer);
        });
        let provider = provider(test_roots);
        let connection = connect(&provider, options(port, &["a", "b"], 4));
        let head = requested.recv_timeout(WAIT).unwrap();
        assert!(head.starts_with(&format!("GET /s?q HTTP/1.1\r\nHost: localhost:{port}\r\n")));
        assert!(head.contains("\r\nSec-WebSocket-Protocol: a, b\r\n"));
        let protocol = call(&provider, "protocol", Value::Handle(lend(&connection)));
        assert!(matches!(protocol, CallOutcome::Success(Value::String(name)) if name == "b"));

        let subscription = receive(&provider, &connection, 8);
        // Longer than one TLS record and than what a send may leave buffered.
        let large = vec![7; 200_000];
        for message in [text("雪"), bytes(&[0, 255]), bytes(&large)] {
            assert!(matches!(
                send(&provider, &connection, message),
                CallOutcome::Success(Value::Unit)
            ));
        }
        assert_eq!(next(&subscription), text("雪"));
        assert_eq!(next(&subscription), bytes(&[0, 255]));
        assert!(next(&subscription) == bytes(&large));
        close(&provider, &connection, 4000, "done");
        assert_eq!(next(&subscription), remote_closed(4000, "done", true));
        assert!(matches!(
            subscription.next(),
            Some(SubscriptionEvent::Complete)
        ));
        assert_eq!(
            refusal(send(&provider, &connection, text("late"))),
            ("WebSocketClosed".into(), "WebSocket is not open".into())
        );
    }
}

#[test]
fn untrusted_certificates_fail_before_the_handshake_is_sent() {
    for (certificate, provider) in [
        (OTHER, provider(test_roots)),
        (EXPIRED, provider(test_roots)),
        // The bundled authorities do not include the test one.
        (LOCALHOST, crate::websocket_client_provider()),
    ] {
        let (sent, received) = mpsc::channel();
        let port = tls_server(certificate, rustls::DEFAULT_VERSIONS, move |mut peer| {
            sent.send(peer.read(&mut [0]).is_ok_and(|count| count > 0))
                .unwrap();
        });
        let (tag, message) = refusal(call(&provider, "connect", options(port, &[], 1)));
        assert_eq!(tag, "WebSocketConnectionFailed");
        assert!(
            message.starts_with("WebSocket TLS handshake failed: "),
            "{message}"
        );
        for name in ["localhost", "127.0.0.1", "example"] {
            assert!(!message.contains(name), "{message}");
        }
        assert!(!received.recv_timeout(WAIT).unwrap());
    }
}

#[test]
fn a_close_takes_no_place_in_a_full_receive_buffer() {
    let (answer, answered) = mpsc::channel();
    let port = tls_server(LOCALHOST, rustls::DEFAULT_VERSIONS, move |mut peer| {
        accept(&mut peer, "");
        for _ in 0..2 {
            peer.write_all(&native_ws_encode(1, b"m", None)).unwrap();
        }
        let close = native_ws_close_payload(1000, "bye");
        peer.write_all(&native_ws_encode(8, &close, None)).unwrap();
        let end = native_ws_read_frames(&mut peer, true, |_| panic!());
        answer
            .send(matches!(end, NativeWsEnd::Closed(1000, _)))
            .unwrap();
    });
    let provider = provider(test_roots);
    let connection = connect(&provider, options(port, &[], 2));
    // The client answers the close only once it arrived.
    assert!(answered.recv_timeout(WAIT).unwrap());
    let subscription = receive(&provider, &connection, 3);
    for _ in 0..2 {
        assert_eq!(
            next(&subscription),
            Value::variant("TextMessage", Value::String("m".into()))
        );
    }
    assert_eq!(next(&subscription), remote_closed(1000, "bye", true));
    assert!(matches!(
        subscription.next(),
        Some(SubscriptionEvent::Complete)
    ));
}

#[test]
fn a_message_past_the_receive_buffer_fails_and_closes_the_connection() {
    let (answer, answered) = mpsc::channel();
    let port = tls_server(LOCALHOST, rustls::DEFAULT_VERSIONS, move |mut peer| {
        accept(&mut peer, "");
        for _ in 0..3 {
            peer.write_all(&native_ws_encode(1, b"m", None)).unwrap();
        }
        let end = native_ws_read_frames(&mut peer, true, |_| panic!());
        answer
            .send(matches!(end, NativeWsEnd::Closed(1008, _)))
            .unwrap();
    });
    let provider = provider(test_roots);
    let connection = connect(&provider, options(port, &[], 2));
    // The client closes only once the third message arrived.
    assert!(answered.recv_timeout(WAIT).unwrap());
    let subscription = receive(&provider, &connection, 3);
    match subscription.next() {
        Some(SubscriptionEvent::Failure(value)) => assert_eq!(
            failure(value),
            (
                "WebSocketBufferOverflow".into(),
                "WebSocket receive buffer exceeded 2 messages".into()
            )
        ),
        event => panic!("{event:?}"),
    }
}

#[test]
fn a_connection_cut_without_a_close_ends_with_1006() {
    let port = tls_server(LOCALHOST, rustls::DEFAULT_VERSIONS, |mut peer| {
        accept(&mut peer, "");
        peer.write_all(&native_ws_encode(1, b"last", None)).unwrap();
        peer.sock.shutdown(std::net::Shutdown::Write).unwrap();
        closed(&mut peer);
    });
    let provider = provider(test_roots);
    let connection = connect(&provider, options(port, &[], 2));
    let subscription = receive(&provider, &connection, 3);
    assert_eq!(next(&subscription), text("last"));
    assert_eq!(next(&subscription), remote_closed(1006, "", false));
    assert!(matches!(
        subscription.next(),
        Some(SubscriptionEvent::Complete)
    ));
}

#[test]
fn cancelling_a_connect_releases_the_connection() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let provider = provider(test_roots);
    let (pending, runner) = prepare_call(&provider, "connect").unwrap();
    let worker = std::thread::spawn(move || runner.run(options(port, &[], 1)));
    let (mut peer, _) = listener.accept().unwrap();
    peer.set_read_timeout(Some(WAIT)).unwrap();
    // The client's hello has arrived, and no answer follows.
    peer.read_exact(&mut [0; 5]).unwrap();
    pending.cancel();
    assert!(peer.read_to_end(&mut Vec::new()).is_ok());
    worker.join().unwrap();
    assert!(matches!(pending.wait(), CallOutcome::Cancelled));
    assert!(pending.take_late_handles().is_empty());
}

#[test]
fn cancelling_a_send_that_waits_closes_the_connection() {
    let (resume, resumed) = mpsc::channel::<()>();
    let (answer, answered) = mpsc::channel();
    // Without TLS, since the server reads much data in an unoptimized build.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("ws://{}/", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let (mut peer, _) = listener.accept().unwrap();
        peer.set_read_timeout(Some(WAIT)).unwrap();
        accept(&mut peer, "");
        // Reads nothing until the send was cancelled.
        resumed.recv_timeout(WAIT).unwrap();
        let end = native_ws_read_frames(&mut peer, true, |_| {});
        answer
            .send(matches!(end, NativeWsEnd::Closed(1000, reason) if reason == "cancelled"))
            .unwrap();
    });
    let provider = provider(test_roots);
    let connection = connect(&provider, options_at(url, &[], 1));
    let (pending, worker) = waiting_send(&provider, &connection);
    pending.cancel();
    worker.join().unwrap();
    assert!(matches!(pending.wait(), CallOutcome::Cancelled));
    resume.send(()).unwrap();
    assert!(answered.recv_timeout(WAIT).unwrap());
}

/// Sends to a peer that reads nothing until a send waits, and returns that one.
/// A socket of Windows can take a large message whole, so the first send may
/// succeed there.
fn waiting_send(
    provider: &Provider,
    connection: &HandleToken,
) -> (
    seseragi_provider_abi::bridge::PendingCall,
    std::thread::JoinHandle<()>,
) {
    for _ in 0..16 {
        let (pending, runner) = prepare_call(provider, "send").unwrap();
        let input = Value::record([
            ("connection", Value::Handle(lend(connection))),
            ("message", bytes(&vec![0; 8 * 1024 * 1024])),
        ]);
        let worker = std::thread::spawn(move || runner.run(input));
        let limit = std::time::Instant::now() + std::time::Duration::from_secs(1);
        let outcome = loop {
            let outcome = pending.try_outcome();
            if outcome.is_some() || std::time::Instant::now() >= limit {
                break outcome;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        match outcome {
            None => return (pending, worker),
            Some(CallOutcome::Success(Value::Unit)) => worker.join().unwrap(),
            Some(outcome) => panic!("the send ended with {outcome:?}"),
        }
    }
    panic!("no send waits for a peer that reads nothing");
}

/// A client whose peer answers the handshake and then reads nothing, with a
/// send that waits. The peer tells when the client is gone.
fn stuck_send() -> (
    Provider,
    HandleToken,
    seseragi_provider_abi::bridge::PendingCall,
    mpsc::Receiver<()>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("ws://{}/", listener.local_addr().unwrap());
    let (gone, left) = mpsc::channel();
    std::thread::spawn(move || {
        let (mut peer, _) = listener.accept().unwrap();
        accept(&mut peer, "");
        // Pings fail once the client cut the connection.
        while peer.write_all(&native_ws_encode(9, &[], None)).is_ok() {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        gone.send(()).unwrap();
    });
    let provider = provider(test_roots);
    let connection = connect(&provider, options_at(url, &[], 4));
    let (pending, _worker) = waiting_send(&provider, &connection);
    (provider, connection, pending, left)
}

#[test]
fn a_close_does_not_wait_for_a_peer_that_reads_nothing() {
    let (provider, connection, pending, left) = stuck_send();
    let (done, closed) = mpsc::channel();
    std::thread::spawn(move || {
        close(&provider, &connection, 1000, "");
        done.send(()).unwrap();
    });
    closed.recv_timeout(WAIT).unwrap();
    left.recv_timeout(WAIT).unwrap();
    assert_eq!(refusal(pending.wait()).0, "WebSocketClosed");
}

#[test]
fn a_cancelled_send_releases_a_peer_that_reads_nothing() {
    let (_provider, _connection, pending, left) = stuck_send();
    pending.cancel();
    left.recv_timeout(WAIT).unwrap();
}

#[test]
fn a_peer_that_does_not_answer_a_close_is_left() {
    let (gone, left) = mpsc::channel();
    let port = tls_server(LOCALHOST, rustls::DEFAULT_VERSIONS, move |mut peer| {
        accept(&mut peer, "");
        // Takes the close frame and says nothing.
        let _ = peer.read_to_end(&mut Vec::new());
        gone.send(()).unwrap();
    });
    let provider = provider(test_roots);
    let connection = connect(&provider, options(port, &[], 4));
    let subscription = receive(&provider, &connection, 8);
    close(&provider, &connection, 1000, "");
    left.recv_timeout(WAIT).unwrap();
    assert_eq!(next(&subscription), remote_closed(1006, "", false));
    assert!(matches!(
        subscription.next(),
        Some(SubscriptionEvent::Complete)
    ));
}
