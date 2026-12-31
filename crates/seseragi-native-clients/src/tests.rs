//! Exchanges through the ABI bridge against servers in this process. The
//! certificates in `testdata` are for these tests only: `localhost.pem`,
//! `other.pem` and `expired.pem` are issued by `ca.pem` for `server.key`.
use crate::{exchange, transport};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::{ClientConfig, RootCertStore, ServerConfig, ServerConnection, StreamOwned};
use seseragi_provider_abi::bridge::{
    start_subscription_with_attachment, Subscription, SubscriptionEvent,
};
use seseragi_provider_abi::{Attachment, AttachmentItem, AttachmentSource, Provider, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{mpsc, Arc, OnceLock};
use std::time::Duration;

pub(crate) const LOCALHOST: &[u8] = include_bytes!("testdata/localhost.pem");
pub(crate) const OTHER: &[u8] = include_bytes!("testdata/other.pem");
pub(crate) const EXPIRED: &[u8] = include_bytes!("testdata/expired.pem");
pub(crate) static TLS12: [&rustls::SupportedProtocolVersion; 1] = [&rustls::version::TLS12];
pub(crate) static TLS13: [&rustls::SupportedProtocolVersion; 1] = [&rustls::version::TLS13];
pub(crate) const WAIT: Duration = Duration::from_secs(10);

pub(crate) fn test_roots() -> Arc<ClientConfig> {
    static CONFIG: OnceLock<Arc<ClientConfig>> = OnceLock::new();
    CONFIG
        .get_or_init(|| {
            let mut roots = RootCertStore::empty();
            let ca = CertificateDer::from_pem_slice(include_bytes!("testdata/ca.pem")).unwrap();
            roots.add(ca).unwrap();
            transport::client_config(roots)
        })
        .clone()
}

pub(crate) type Peer = StreamOwned<ServerConnection, TcpStream>;

/// Accepts one connection and hands it to `serve` over TLS.
pub(crate) fn tls_server(
    certificate: &'static [u8],
    versions: &'static [&'static rustls::SupportedProtocolVersion],
    serve: impl FnOnce(Peer) + Send + 'static,
) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let config =
            ServerConfig::builder_with_provider(Arc::new(rustls_graviola::default_provider()))
                .with_protocol_versions(versions)
                .unwrap()
                .with_no_client_auth()
                .with_single_cert(
                    vec![CertificateDer::from_pem_slice(certificate).unwrap()],
                    PrivateKeyDer::from_pem_slice(include_bytes!("testdata/server.key")).unwrap(),
                )
                .unwrap();
        let (socket, _) = listener.accept().unwrap();
        socket.set_read_timeout(Some(WAIT)).unwrap();
        serve(StreamOwned::new(
            ServerConnection::new(Arc::new(config)).unwrap(),
            socket,
        ));
    });
    port
}

pub(crate) fn read_head(peer: &mut impl Read) -> String {
    let mut head = Vec::new();
    let mut byte = [0];
    while !head.ends_with(b"\r\n\r\n") {
        peer.read_exact(&mut byte).unwrap();
        head.push(byte[0]);
    }
    String::from_utf8(head).unwrap()
}

/// Reads until the client closes the connection; `true` if it did in time.
pub(crate) fn closed(peer: &mut Peer) -> bool {
    let mut buffer = [0; 1024];
    loop {
        match peer.sock.read(&mut buffer) {
            Ok(0) => return true,
            Ok(_) => {}
            Err(error) => return error.kind() == std::io::ErrorKind::ConnectionReset,
        }
    }
}

struct Items(std::vec::IntoIter<AttachmentItem>);

impl AttachmentSource for Items {
    fn next(&mut self) -> AttachmentItem {
        self.0.next().unwrap_or(AttachmentItem::End)
    }
}

pub(crate) fn body(items: Vec<AttachmentItem>) -> Attachment {
    Attachment::from_source(Items(items.into_iter()))
}

pub(crate) fn bytes(bytes: &[u8]) -> AttachmentItem {
    AttachmentItem::Value(Value::Bytes(bytes.to_vec()))
}

pub(crate) fn request(method: &str, url: &str, length: Option<i64>) -> Value {
    Value::record([
        ("method", Value::String(method.into())),
        ("url", Value::String(url.into())),
        ("headers", Value::Array(vec![])),
        ("hasKnownLength", Value::Bool(length.is_some())),
        ("knownLength", Value::Int(length.unwrap_or(0))),
    ])
}

pub(crate) fn open(provider: &Provider, request: Value, body: Attachment) -> Subscription {
    start_subscription_with_attachment(provider, "exchange", request, body, 0)
        .unwrap()
        .unwrap()
}

/// The body of a whole response, or the tag and value of its failure.
pub(crate) fn collect(subscription: &Subscription) -> Result<Vec<u8>, (String, Value)> {
    let mut received = Vec::new();
    loop {
        subscription.demand(1);
        match subscription.next() {
            Some(SubscriptionEvent::Next(Value::Variant { tag, value })) => {
                if let ("ResponseBodyChunk", Value::Bytes(bytes)) = (tag.as_str(), *value) {
                    received.extend(bytes);
                }
            }
            Some(SubscriptionEvent::Complete) => return Ok(received),
            Some(SubscriptionEvent::Failure(Value::Variant { tag, value })) => {
                return Err((tag, *value))
            }
            other => panic!("unexpected event {other:?}"),
        }
    }
}

fn get(provider: &Provider, url: &str) -> Result<Vec<u8>, (String, Value)> {
    collect(&open(provider, request("GET", url, Some(0)), body(vec![])))
}

fn failure_tag(result: Result<Vec<u8>, (String, Value)>) -> String {
    result.unwrap_err().0
}

#[test]
fn https_exchanges_succeed_over_tls_1_2_and_1_3() {
    for version in [&TLS12, &TLS13] {
        let (send, heads) = mpsc::channel();
        let port = tls_server(LOCALHOST, version, move |mut peer| {
            send.send(read_head(&mut peer)).unwrap();
            peer.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 5\r\n\r\nhello")
                .unwrap();
        });
        let provider = exchange::provider(test_roots);
        let url = format!("https://localhost:{port}/a?b=c");
        assert_eq!(get(&provider, &url).unwrap(), b"hello");
        assert_eq!(
            heads.recv_timeout(WAIT).unwrap(),
            format!("GET /a?b=c HTTP/1.1\r\nhost: localhost:{port}\r\ncontent-length: 0\r\n\r\n")
        );
    }
}

/// Each write becomes a full record and a short one, so one read from the
/// socket can end one record and hold the whole next one.
#[test]
fn records_of_mixed_sizes_are_read_whole() {
    const WRITE: usize = 17_000;
    const WRITES: usize = 60;
    for version in [&TLS12, &TLS13] {
        let port = tls_server(LOCALHOST, version, |mut peer| {
            read_head(&mut peer);
            let head = format!(
                "HTTP/1.1 200 OK\r\ncontent-length: {}\r\n\r\n",
                WRITE * WRITES
            );
            peer.write_all(head.as_bytes()).unwrap();
            for index in 0..WRITES {
                // The client may already have failed and gone away.
                if peer.write_all(&[index as u8; WRITE]).is_err() {
                    return;
                }
            }
        });
        let provider = exchange::provider(test_roots);
        let received = get(&provider, &format!("https://localhost:{port}/")).unwrap();
        let expected: Vec<u8> = (0..WRITES).flat_map(|index| [index as u8; WRITE]).collect();
        assert!(received == expected, "{} bytes", received.len());
    }
}

#[test]
fn untrusted_certificates_fail_before_the_request_is_sent() {
    for (certificate, provider) in [
        (OTHER, exchange::provider(test_roots)),
        (EXPIRED, exchange::provider(test_roots)),
        // The bundled authorities do not include the test one.
        (LOCALHOST, crate::http_client_provider()),
    ] {
        let (send, received) = mpsc::channel();
        let port = tls_server(certificate, rustls::DEFAULT_VERSIONS, move |mut peer| {
            let mut byte = [0];
            send.send(peer.read(&mut byte).is_ok_and(|count| count > 0))
                .unwrap();
        });
        let result = get(&provider, &format!("https://localhost:{port}/"));
        assert_eq!(failure_tag(result), "HttpTlsFailure");
        assert!(!received.recv_timeout(WAIT).unwrap());
    }
}

#[test]
fn a_peer_without_tls_is_a_tls_failure() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let (mut peer, _) = listener.accept().unwrap();
        let _ = peer.write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n");
        let _ = peer.read(&mut [0; 1024]);
    });
    let result = get(
        &exchange::provider(test_roots),
        &format!("https://localhost:{port}/"),
    );
    assert_eq!(failure_tag(result), "HttpTlsFailure");
}

#[test]
fn a_truncated_tls_body_is_not_a_complete_response() {
    let port = tls_server(LOCALHOST, rustls::DEFAULT_VERSIONS, |mut peer| {
        read_head(&mut peer);
        // No length: only `close_notify` could mark the end of this body.
        peer.write_all(b"HTTP/1.1 200 OK\r\n\r\npart").unwrap();
        peer.sock.shutdown(std::net::Shutdown::Write).unwrap();
        closed(&mut peer);
    });
    let result = get(
        &exchange::provider(test_roots),
        &format!("https://localhost:{port}/"),
    );
    assert_eq!(failure_tag(result), "HttpConnectionFailure");
}

#[test]
fn a_large_body_is_echoed_while_it_is_sent() {
    let port = tls_server(LOCALHOST, rustls::DEFAULT_VERSIONS, |mut peer| {
        assert!(read_head(&mut peer).contains("transfer-encoding: chunked"));
        peer.write_all(b"HTTP/1.1 100 Continue\r\n\r\n").unwrap();
        let mut reader = BufReader::new(peer);
        let mut received = Vec::new();
        loop {
            let mut size = String::new();
            reader.read_line(&mut size).unwrap();
            let size = usize::from_str_radix(size.trim(), 16).unwrap();
            let mut chunk = vec![0; size + 2];
            reader.read_exact(&mut chunk).unwrap();
            received.extend_from_slice(&chunk[..size]);
            if size == 0 {
                break;
            }
        }
        let head = format!(
            "HTTP/1.1 200 OK\r\ncontent-length: {}\r\n\r\n",
            received.len()
        );
        let peer = reader.get_mut();
        peer.write_all(head.as_bytes()).unwrap();
        peer.write_all(&received).unwrap();
    });
    let chunks: Vec<Vec<u8>> = (0..40u8).map(|index| vec![index; 64 * 1024]).collect();
    let url = format!("https://localhost:{port}/");
    let subscription = open(
        &exchange::provider(test_roots),
        request("POST", &url, None),
        body(chunks.iter().map(|chunk| bytes(chunk)).collect()),
    );
    assert!(collect(&subscription).unwrap() == chunks.concat());
}

#[test]
fn an_early_response_is_read_while_the_body_waits() {
    struct Endless(mpsc::Receiver<()>);
    impl AttachmentSource for Endless {
        fn next(&mut self) -> AttachmentItem {
            let _ = self.0.recv();
            AttachmentItem::End
        }
    }
    let port = tls_server(LOCALHOST, rustls::DEFAULT_VERSIONS, |mut peer| {
        read_head(&mut peer);
        peer.write_all(b"HTTP/1.1 413 Too Large\r\ncontent-length: 3\r\n\r\nbig")
            .unwrap();
        closed(&mut peer);
    });
    let (stop, stopped) = mpsc::channel();
    let input = Attachment::from_source_with_stop(Endless(stopped), move || {
        let _ = stop.send(());
    });
    let url = format!("https://localhost:{port}/");
    let subscription = open(
        &exchange::provider(test_roots),
        request("POST", &url, None),
        input,
    );
    assert_eq!(collect(&subscription).unwrap(), b"big");
}

/// A chunked body that sends one chunk and then waits until it is closed. The
/// wait after `stop` lets the writer run before the connection is shut down.
fn interrupted_body() -> Attachment {
    struct Interrupted(Option<AttachmentItem>, mpsc::Receiver<()>);
    impl AttachmentSource for Interrupted {
        fn next(&mut self) -> AttachmentItem {
            self.0.take().unwrap_or_else(|| {
                let _ = self.1.recv();
                AttachmentItem::End
            })
        }
    }
    let (stop, stopped) = mpsc::channel();
    Attachment::from_source_with_stop(Interrupted(Some(bytes(b"part")), stopped), move || {
        let _ = stop.send(());
        std::thread::sleep(Duration::from_millis(50));
    })
}

/// Everything the client still sends, up to the end of the connection.
fn rest(peer: &mut Peer) -> Vec<u8> {
    let mut received = Vec::new();
    let _ = peer.read_to_end(&mut received);
    received
}

#[test]
fn a_body_cut_by_the_final_response_does_not_look_complete() {
    let (send, received) = mpsc::channel();
    let port = tls_server(LOCALHOST, rustls::DEFAULT_VERSIONS, move |mut peer| {
        read_head(&mut peer);
        let mut first = [0; 9];
        peer.read_exact(&mut first).unwrap();
        assert_eq!(&first, b"4\r\npart\r\n");
        peer.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\nok")
            .unwrap();
        send.send(rest(&mut peer)).unwrap();
    });
    let url = format!("https://localhost:{port}/");
    let subscription = open(
        &exchange::provider(test_roots),
        request("POST", &url, None),
        interrupted_body(),
    );
    assert_eq!(collect(&subscription).unwrap(), b"ok");
    assert_eq!(received.recv_timeout(WAIT).unwrap(), b"");
}

#[test]
fn a_cancelled_body_does_not_look_complete() {
    let (started, start) = mpsc::channel();
    let (send, received) = mpsc::channel();
    let port = tls_server(LOCALHOST, rustls::DEFAULT_VERSIONS, move |mut peer| {
        read_head(&mut peer);
        let mut first = [0; 9];
        peer.read_exact(&mut first).unwrap();
        started.send(()).unwrap();
        send.send(rest(&mut peer)).unwrap();
    });
    let url = format!("https://localhost:{port}/");
    let subscription = open(
        &exchange::provider(test_roots),
        request("POST", &url, None),
        interrupted_body(),
    );
    start.recv_timeout(WAIT).unwrap();
    subscription.unsubscribe().unwrap();
    assert_eq!(received.recv_timeout(WAIT).unwrap(), b"");
}

#[test]
fn a_failed_body_closes_the_connection_and_decides_the_failure() {
    let (send, released) = mpsc::channel();
    let port = tls_server(LOCALHOST, rustls::DEFAULT_VERSIONS, move |mut peer| {
        read_head(&mut peer);
        send.send(closed(&mut peer)).unwrap();
    });
    let error = || Value::String("broken".into());
    let url = format!("https://localhost:{port}/");
    let subscription = open(
        &exchange::provider(test_roots),
        request("POST", &url, None),
        body(vec![bytes(b"a"), AttachmentItem::Failure(error())]),
    );
    assert_eq!(
        collect(&subscription),
        Err(("HttpRequestBodyFailure".into(), error()))
    );
    assert!(released.recv_timeout(WAIT).unwrap());
}

#[test]
fn unsubscribing_releases_the_connection() {
    // While the response is awaited, and while the handshake is.
    let (send, released) = mpsc::channel();
    let (arrived, ready) = mpsc::channel();
    let answered = send.clone();
    let port = tls_server(LOCALHOST, rustls::DEFAULT_VERSIONS, move |mut peer| {
        read_head(&mut peer);
        arrived.send(()).unwrap();
        answered.send(closed(&mut peer)).unwrap();
    });
    let provider = exchange::provider(test_roots);
    let url = format!("https://localhost:{port}/");
    let subscription = open(&provider, request("GET", &url, Some(0)), body(vec![]));
    ready.recv_timeout(WAIT).unwrap();
    subscription.unsubscribe().unwrap();
    assert!(released.recv_timeout(WAIT).unwrap());

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!(
        "https://localhost:{}/",
        listener.local_addr().unwrap().port()
    );
    let subscription = open(&provider, request("GET", &url, Some(0)), body(vec![]));
    let (mut peer, _) = listener.accept().unwrap();
    peer.set_read_timeout(Some(WAIT)).unwrap();
    // The client's hello has arrived, and no answer follows.
    peer.read_exact(&mut [0; 5]).unwrap();
    subscription.unsubscribe().unwrap();
    let mut rest = Vec::new();
    assert!(peer.read_to_end(&mut rest).is_ok());
}

#[test]
fn urls_name_their_host_port_and_path() {
    let parts = |url| {
        let target = transport::target(url).unwrap();
        (
            target.tls,
            target.host,
            target.port,
            target.authority,
            target.path,
        )
    };
    let expected = |https, host: &str, port, authority: &str, path: &str| {
        (
            https,
            host.to_owned(),
            port,
            authority.to_owned(),
            path.to_owned(),
        )
    };
    assert_eq!(
        parts("https://a.example?q"),
        expected(true, "a.example", 443, "a.example", "/?q")
    );
    assert_eq!(
        parts("http://[::1]:81/x#y"),
        expected(false, "::1", 81, "[::1]:81", "/x")
    );
    assert_eq!(
        parts("wss://a.example/x"),
        expected(true, "a.example", 443, "a.example", "/x")
    );
    assert!(transport::target("ftp://a.example").is_none());
}
