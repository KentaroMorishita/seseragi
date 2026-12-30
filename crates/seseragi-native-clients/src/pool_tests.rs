//! Which exchanges share a connection.
use crate::exchange;
use crate::tests::{
    body, bytes, collect, open, read_head, request, test_roots, tls_server, LOCALHOST, TLS12,
    TLS13, WAIT,
};
use seseragi_provider_abi::Provider;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

const HELLO: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello";

/// Hands every connection, with its number, to `serve` on its own thread.
fn server(serve: impl Fn(usize, TcpStream) + Send + Sync + 'static) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let serve = Arc::new(serve);
    std::thread::spawn(move || {
        for (number, socket) in listener.incoming().enumerate() {
            let (socket, serve) = (socket.unwrap(), serve.clone());
            socket.set_read_timeout(Some(WAIT)).unwrap();
            std::thread::spawn(move || serve(number, socket));
        }
    });
    format!("http://127.0.0.1:{port}/")
}

/// Whether another request comes on the connection.
fn head_follows(socket: &TcpStream) -> bool {
    matches!(socket.peek(&mut [0]), Ok(1))
}

fn get(provider: &Provider, url: &str) -> Vec<u8> {
    collect(&open(provider, request("GET", url, Some(0)), body(vec![]))).unwrap()
}

fn post(provider: &Provider, url: &str) -> Vec<u8> {
    let sent = body(vec![bytes(b"data")]);
    collect(&open(provider, request("POST", url, Some(4)), sent)).unwrap()
}

/// Answers every request with the number of its connection.
fn counting(end: &'static str, headers: &'static str) -> String {
    server(move |number, mut socket| {
        while head_follows(&socket) {
            if read_head(&mut socket).starts_with("POST") {
                socket.read_exact(&mut [0; 4]).unwrap();
            }
            let answer = format!("HTTP/1.1 200 OK\r\nContent-Length: 1\r\n{headers}\r\n{number}");
            socket.write_all(answer.as_bytes()).unwrap();
            match end {
                "close" => return,
                "stray" => socket.write_all(HELLO).unwrap(),
                _ => {}
            }
        }
    })
}

/// Gives the peer's last bytes, or its end, the time to arrive.
fn settle() {
    std::thread::sleep(Duration::from_millis(100));
}

#[test]
fn requests_that_follow_each_other_share_a_connection() {
    let provider = exchange::provider(test_roots);
    let url = counting("", "");
    for _ in 0..3 {
        assert_eq!(get(&provider, &url), b"0");
    }
    // A request that must not be sent twice opens its own connection, which
    // may then serve others.
    assert_eq!(post(&provider, &url), b"1");
    assert_eq!(get(&provider, &url), b"1");
    assert_eq!(post(&provider, &url), b"2");
    // Another client has connections of its own.
    assert_eq!(get(&exchange::provider(test_roots), &url), b"3");
}

#[test]
fn a_connection_that_the_server_closed_is_not_used_again() {
    let provider = exchange::provider(test_roots);
    for (end, headers) in [
        ("close", ""),
        ("stray", ""),
        ("", "Connection: Keep-Alive, Close\r\n"),
        ("", "Keep-Alive: timeout=0\r\n"),
    ] {
        let url = counting(end, headers);
        assert_eq!(get(&provider, &url), b"0", "{end}{headers}");
        settle();
        assert_eq!(get(&provider, &url), b"1", "{end}{headers}");
        settle();
        assert_eq!(post(&provider, &url), b"2", "{end}{headers}");
    }
}

#[test]
fn a_request_is_sent_again_when_its_connection_closes_without_an_answer() {
    let provider = exchange::provider(test_roots);
    // The server takes the second request of its first connection and closes.
    let url = server(|number, mut socket| {
        while head_follows(&socket) {
            read_head(&mut socket);
            socket.write_all(HELLO).unwrap();
            if number == 0 {
                read_head(&mut socket);
                return;
            }
        }
    });
    assert_eq!(get(&provider, &url), b"hello");
    assert_eq!(get(&provider, &url), b"hello");

    // An answer that has begun is not asked for again.
    let url = server(|_, mut socket| {
        read_head(&mut socket);
        socket.write_all(HELLO).unwrap();
        read_head(&mut socket);
        socket.write_all(b"HTTP/1.1 200").unwrap();
    });
    assert_eq!(get(&provider, &url), b"hello");
    let second = open(&provider, request("GET", &url, Some(0)), body(vec![]));
    assert_eq!(collect(&second).unwrap_err().0, "HttpProtocolFailure");

    // Neither is a request that already had a new connection.
    let url = server(|_, mut socket| {
        read_head(&mut socket);
    });
    let failed = open(&provider, request("GET", &url, Some(0)), body(vec![]));
    assert!(collect(&failed).is_err());
}

#[test]
fn a_cancelled_exchange_closes_its_connection() {
    let (ended, end) = mpsc::channel();
    let url = server(move |number, mut socket| {
        read_head(&mut socket);
        if number == 0 {
            socket.write_all(&HELLO[..HELLO.len() - 1]).unwrap();
            ended.send(socket.read(&mut [0]).unwrap_or(0)).unwrap();
        } else {
            socket.write_all(HELLO).unwrap();
        }
    });
    let provider = exchange::provider(test_roots);
    let first = open(&provider, request("GET", &url, Some(0)), body(vec![]));
    first.demand(1);
    first.next().unwrap();
    first.unsubscribe().unwrap();
    assert_eq!(end.recv_timeout(WAIT).unwrap(), 0);
    assert_eq!(get(&provider, &url), b"hello");
}

#[test]
fn a_waiting_connection_closes_when_its_time_is_up() {
    let (ended, end) = mpsc::channel();
    let url = server(move |_, mut socket| {
        read_head(&mut socket);
        socket
            .write_all(b"HTTP/1.1 204 No Content\r\nKeep-Alive: max=9, timeout=1\r\n\r\n")
            .unwrap();
        let start = Instant::now();
        assert!(!head_follows(&socket));
        ended.send(start.elapsed()).unwrap();
    });
    let provider = exchange::provider(test_roots);
    assert_eq!(get(&provider, &url), b"");
    let waited = end.recv_timeout(WAIT).unwrap();
    assert!(waited > Duration::from_millis(900), "{waited:?}");
    assert!(waited < Duration::from_secs(4), "{waited:?}");
}

#[test]
fn a_tls_connection_serves_several_requests() {
    for versions in [&TLS12, &TLS13] {
        let port = tls_server(LOCALHOST, versions, |mut peer| {
            for _ in 0..3 {
                read_head(&mut peer);
                peer.write_all(HELLO).unwrap();
            }
        });
        let provider = exchange::provider(test_roots);
        let url = format!("https://localhost:{port}/");
        for _ in 0..3 {
            assert_eq!(get(&provider, &url), b"hello");
        }
    }
}
