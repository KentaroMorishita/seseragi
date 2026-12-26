// `std/websocket/server` on the native target. A worker thread accepts
// connections, and a thread per connection checks its opening handshake as
// the TS target's Bun host does: another path is refused with 404, a server
// with protocols refuses a request offering none of them with 400, and a
// request that is not a WebSocket upgrade with 426. The protocol chosen is
// the server's first one the client offered. An accepted connection then
// has the reader and writer of `runtime_websocket.rs`, on the server side.
//
// The runtime takes each connection from the server's queue and runs the
// handler in a Fiber of the server. When the handler ends, the connection
// closes with 1000 "handler completed", or 1011 "handler failed" when it
// did not succeed. Closing the server stops accepting, closes the
// connections still open with 1001 "server shutdown", and waits for their
// handlers, as on TS.

const NATIVE_WS_SERVER_HANDLE: &str = "std/websocket/server::WebSocketServerHandle";
const NATIVE_WS_SERVER_HEAD_BYTES: usize = 16 * 1024;

struct NativeWsServerOptions {
    path: String,
    protocols: Vec<String>,
    capacity: usize,
}

// A connection an external provider accepted: the provider glue's number,
// the subprotocol, where the handler's outcome goes (true when it
// completed), and whether the provider abandoned it.
struct NativeWsExternalAccept {
    id: i64,
    protocol: String,
    done: std::sync::mpsc::Sender<bool>,
    abandoned: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

// What a dispatcher takes next.
enum NativeWsAccepted {
    Link(NativeWsLink),
    External(NativeWsExternalAccept),
}

// The handler Fiber of a connection: the built-in host's connection number,
// or the outcome channel of an external provider's connection.
enum NativeWsServerHandler {
    Builtin(i64),
    External(
        std::sync::mpsc::Sender<bool>,
        std::sync::Arc<std::sync::atomic::AtomicBool>,
    ),
}

#[derive(Default)]
struct NativeWsServerQueue {
    closed: bool,
    accepted: std::collections::VecDeque<NativeWsLink>,
    external: std::collections::VecDeque<NativeWsExternalAccept>,
    // Connections still in their opening handshake.
    handshaking: BTreeMap<u64, std::net::TcpStream>,
    next: u64,
}

struct NativeWsServerShared {
    queue: std::sync::Mutex<NativeWsServerQueue>,
    options: NativeWsServerOptions,
    runtime: std::thread::Thread,
}

impl NativeWsServerShared {
    fn queue(&self) -> std::sync::MutexGuard<'_, NativeWsServerQueue> {
        self.queue
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

struct NativeWsServerEntry {
    shared: std::sync::Arc<NativeWsServerShared>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    acceptor: Option<std::thread::JoinHandle<()>>,
    // The connections the server accepted, and how many handlers run.
    connections: Vec<i64>,
    running: usize,
    // The handlers are to be cancelled, as the program was.
    cancelling: bool,
}

#[derive(Default)]
struct NativeWsServerHost {
    next: i64,
    servers: BTreeMap<i64, NativeWsServerEntry>,
    // The server and connection of each handler Fiber.
    tasks: BTreeMap<usize, (i64, NativeWsServerHandler)>,
}

thread_local! {
    static NATIVE_WS_SERVERS: RefCell<NativeWsServerHost> = RefCell::new(NativeWsServerHost::default());
}

fn native_ws_server_host<T>(action: impl FnOnce(&mut NativeWsServerHost) -> T) -> T {
    NATIVE_WS_SERVERS.with(|host| action(&mut host.borrow_mut()))
}

fn native_ws_server_refuse(stream: &mut std::net::TcpStream, status: &str) {
    use std::io::Write;
    let _ = stream.write_all(
        format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes(),
    );
    let _ = stream.flush();
    let _ = stream.shutdown(std::net::Shutdown::Both);
}

fn native_ws_server_tokens(headers: &[(String, String)], name: &str) -> Vec<String> {
    native_ws_header(headers, name)
        .iter()
        .flat_map(|value| value.split(','))
        .map(|token| token.trim().to_owned())
        .filter(|token| !token.is_empty())
        .collect()
}

// Reads the opening handshake and answers it. Returns the protocol chosen
// for an accepted connection, or None once the request is refused.
fn native_ws_server_handshake(
    reader: &mut impl std::io::BufRead,
    stream: &mut std::net::TcpStream,
    options: &NativeWsServerOptions,
) -> Option<String> {
    use std::io::Write;
    let mut budget = NATIVE_WS_SERVER_HEAD_BYTES;
    let Ok(line) = native_http_read_line(reader, &mut budget) else {
        native_ws_server_refuse(stream, "400 Bad Request");
        return None;
    };
    let line = String::from_utf8_lossy(&line).into_owned();
    let mut parts = line.split(' ');
    let (method, target) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    let mut headers = Vec::new();
    loop {
        match native_http_read_line(reader, &mut budget) {
            Ok(line) if line.is_empty() => break,
            Ok(line) => match native_http_header_line(&line) {
                Ok(header) => headers.push(header),
                Err(_) => {
                    native_ws_server_refuse(stream, "400 Bad Request");
                    return None;
                }
            },
            Err(_) => {
                native_ws_server_refuse(stream, "400 Bad Request");
                return None;
            }
        }
    }
    if target.split('?').next() != Some(options.path.as_str()) {
        native_ws_server_refuse(stream, "404 Not Found");
        return None;
    }
    let offered = native_ws_server_tokens(&headers, "sec-websocket-protocol");
    let protocol = options
        .protocols
        .iter()
        .find(|protocol| offered.contains(protocol))
        .cloned();
    if !options.protocols.is_empty() && protocol.is_none() {
        native_ws_server_refuse(stream, "400 Bad Request");
        return None;
    }
    let has = |name: &str, token: &str| {
        native_ws_server_tokens(&headers, name)
            .iter()
            .any(|value| value.eq_ignore_ascii_case(token))
    };
    let key = native_ws_header(&headers, "sec-websocket-key");
    if method != "GET"
        || !has("upgrade", "websocket")
        || !has("connection", "upgrade")
        || key.len() != 1
        || key[0].is_empty()
        || native_ws_header(&headers, "sec-websocket-version") != ["13"]
    {
        native_ws_server_refuse(stream, "426 Upgrade Required");
        return None;
    }
    let accept = native_ws_accept(key[0]);
    let protocol_header = protocol
        .as_ref()
        .map(|protocol| format!("Sec-WebSocket-Protocol: {protocol}\r\n"))
        .unwrap_or_default();
    let answered = stream
        .write_all(
            format!("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n{protocol_header}\r\n").as_bytes(),
        )
        .and_then(|()| stream.flush());
    if answered.is_err() {
        let _ = stream.shutdown(std::net::Shutdown::Both);
        return None;
    }
    Some(protocol.unwrap_or_default())
}

fn native_ws_server_connection(
    shared: std::sync::Arc<NativeWsServerShared>,
    connection: u64,
    mut stream: std::net::TcpStream,
) {
    let accepted = (|| {
        let reading: Box<dyn std::io::Read + Send> = Box::new(stream.try_clone().ok()?);
        let mut reader = std::io::BufReader::new(reading);
        let protocol = native_ws_server_handshake(&mut reader, &mut stream, &shared.options)?;
        let writer: Box<dyn std::io::Write + Send> = Box::new(stream.try_clone().ok()?);
        let shutdown: std::sync::Arc<dyn NativeHttpShutdown> =
            std::sync::Arc::new(stream.try_clone().ok()?);
        native_ws_start(
            reader,
            writer,
            shutdown,
            shared.options.capacity,
            protocol,
            &shared.runtime,
        )
        .ok()
    })();
    let mut queue = shared.queue();
    queue.handshaking.remove(&connection);
    match accepted {
        // A link the server no longer takes closes its socket when dropped.
        Some(link) if !queue.closed => queue.accepted.push_back(link),
        Some(_) => {}
        None => {
            let _ = stream.shutdown(std::net::Shutdown::Both);
        }
    }
    drop(queue);
    shared.runtime.unpark();
}

fn native_ws_server_accept_loop(
    shared: std::sync::Arc<NativeWsServerShared>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    listener: std::net::TcpListener,
) {
    while !stop.load(std::sync::atomic::Ordering::Acquire) {
        match listener.accept() {
            Ok((stream, _)) => {
                if stream.set_nonblocking(false).is_err() {
                    continue;
                }
                let Ok(registered) = stream.try_clone() else {
                    continue;
                };
                let connection = {
                    let mut queue = shared.queue();
                    if queue.closed {
                        continue;
                    }
                    let connection = queue.next;
                    queue.next += 1;
                    queue.handshaking.insert(connection, registered);
                    connection
                };
                let worker = shared.clone();
                let spawned = std::thread::Builder::new()
                    .name("seseragi-websocket-handshake".into())
                    .spawn(move || native_ws_server_connection(worker, connection, stream));
                if spawned.is_err() {
                    if let Some(stream) = shared.queue().handshaking.remove(&connection) {
                        let _ = stream.shutdown(std::net::Shutdown::Both);
                    }
                }
            }
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(5)),
        }
    }
}

fn native_ws_server_invalid() -> NativeExit {
    NativeExit::defects(vec!["WebSocket server options are invalid".into()])
}

fn native_ws_server_options_valid(
    hostname: Option<&str>,
    port: i64,
    path: &str,
    protocols: &[String],
    capacity: i64,
) -> bool {
    let unique: std::collections::BTreeSet<_> = protocols.iter().collect();
    hostname.is_none_or(native_http_server_hostname_valid)
        && (0..=65535).contains(&port)
        && path.starts_with('/')
        && !path.contains('?')
        && !path.contains('#')
        && protocols.iter().all(|protocol| native_ws_token(protocol))
        && unique.len() == protocols.len()
        && capacity > 0
}

// Binds the listener and starts accepting. Captures: the options.
fn native_ws_server_listen(c: &[V], _: &mut NativeContext) -> NativeOutcome {
    let options = &c[0];
    let hostname_field = options.optional_field("hostname");
    let explicit_hostname = hostname_field
        .tagged("std/prelude::Just")
        .then(|| native_text(&hostname_field.payload()).to_owned());
    let port = native_http_int(&options.field("port"));
    let path = native_text(&options.field("path")).to_owned();
    let protocols: Vec<String> = native_sse_list(&options.field("protocols"))
        .iter()
        .map(|protocol| native_text(protocol).to_owned())
        .collect();
    let capacity = native_http_int(native_http_inner(
        &options.field("receiveBuffer"),
        "std/stream::BufferCapacity",
    ));
    if !native_ws_server_options_valid(
        explicit_hostname.as_deref(),
        port,
        &path,
        &protocols,
        capacity,
    ) {
        return Err(native_ws_server_invalid());
    }
    let hostname = explicit_hostname.unwrap_or_else(|| "0.0.0.0".to_owned());
    let unavailable = |error: std::io::Error| {
        native_ws_failure(
            "std/websocket::WebSocketConnectionFailed",
            &if error.kind() == std::io::ErrorKind::AddrInUse {
                format!("Failed to start server. Is port {port} in use?")
            } else {
                error.to_string()
            },
        )
    };
    let listener =
        std::net::TcpListener::bind((hostname.as_str(), port as u16)).map_err(unavailable)?;
    listener.set_nonblocking(true).map_err(unavailable)?;
    let shared = std::sync::Arc::new(NativeWsServerShared {
        queue: Default::default(),
        options: NativeWsServerOptions {
            path,
            protocols,
            capacity: capacity as usize,
        },
        runtime: std::thread::current(),
    });
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let acceptor = {
        let (shared, stop) = (shared.clone(), stop.clone());
        std::thread::Builder::new()
            .name("seseragi-websocket-server".into())
            .spawn(move || native_ws_server_accept_loop(shared, stop, listener))
            .map_err(unavailable)?
    };
    let id = native_ws_server_host(|host| {
        host.next += 1;
        let id = host.next;
        host.servers.insert(
            id,
            NativeWsServerEntry {
                shared,
                stop,
                acceptor: Some(acceptor),
                connections: Vec::new(),
                running: 0,
                cancelling: false,
            },
        );
        id
    });
    Ok(V::Int(id))
}

// The next accepted connection of a server: Some(None) once the server is
// closed, None while it waits for one.
fn native_ws_server_take(server: i64) -> Option<Option<NativeWsAccepted>> {
    native_ws_server_host(|host| {
        let Some(entry) = host.servers.get(&server) else {
            return Some(None);
        };
        let mut queue = entry.shared.queue();
        if let Some(link) = queue.accepted.pop_front() {
            return Some(Some(NativeWsAccepted::Link(link)));
        }
        match queue.external.pop_front() {
            Some(accept) => Some(Some(NativeWsAccepted::External(accept))),
            None => queue.closed.then_some(None),
        }
    })
}

// The connection value of an accepted connection, and its handler's record.
fn native_ws_server_accepted(accepted: NativeWsAccepted) -> (V, NativeWsServerHandler) {
    match accepted {
        NativeWsAccepted::Link(link) => {
            let connection = native_ws_connection_value(link);
            let id =
                native_http_int(&native_http_inner(&connection, NATIVE_WS_CONNECTION).field("id"));
            (connection, NativeWsServerHandler::Builtin(id))
        }
        NativeWsAccepted::External(accept) => (
            native_websocket_server_external_connection(accept.id, &accept.protocol),
            NativeWsServerHandler::External(accept.done, accept.abandoned),
        ),
    }
}

fn native_ws_server_attach(server: i64, handler: NativeWsServerHandler, task: usize) {
    native_ws_server_host(|host| {
        if let Some(entry) = host.servers.get_mut(&server) {
            if let NativeWsServerHandler::Builtin(id) = handler {
                entry.connections.push(id);
            }
            entry.running += 1;
        }
        host.tasks.insert(task, (server, handler));
    });
}

// A handler Fiber ended: its connection closes, as the TS host closes it
// once the handler's execution has closed.
fn native_ws_server_task_ended(task: usize, outcome: &NativeOutcome) {
    let Some((server, connection)) = native_ws_server_host(|host| {
        let ended = host.tasks.remove(&task)?;
        if let Some(entry) = host.servers.get_mut(&ended.0) {
            entry.running -= 1;
        }
        Some(ended)
    }) else {
        return;
    };
    let connection = match connection {
        NativeWsServerHandler::Builtin(connection) => connection,
        // An external provider closes its connection once it learns how the
        // handler ended, as the TypeScript host does.
        NativeWsServerHandler::External(done, _) => {
            let _ = done.send(outcome.is_ok());
            return;
        }
    };
    let (code, reason) = match outcome {
        Ok(_) => (1000, "handler completed"),
        Err(_) => (1011, "handler failed"),
    };
    native_ws_by_id(connection, |connection| {
        native_ws_close_socket(
            &mut native_ws_lock(&connection.state),
            &connection.writer,
            code,
            reason,
            None,
        );
    });
    let _ = server;
}

fn native_ws_server_drained(server: i64) -> bool {
    native_ws_server_host(|host| {
        host.servers
            .get(&server)
            .is_none_or(|entry| entry.running == 0)
    })
}

// Stops accepting, releases the port and closes the open connections.
fn native_ws_server_close(server: i64) {
    let Some((shared, stop, acceptor, connections)) = native_ws_server_host(|host| {
        host.servers.get_mut(&server).map(|entry| {
            (
                entry.shared.clone(),
                entry.stop.clone(),
                entry.acceptor.take(),
                entry.connections.clone(),
            )
        })
    }) else {
        return;
    };
    stop.store(true, std::sync::atomic::Ordering::Release);
    if let Some(acceptor) = acceptor {
        let _ = acceptor.join();
    }
    let unclaimed = {
        let mut queue = shared.queue();
        queue.closed = true;
        for stream in queue.handshaking.values() {
            let _ = stream.shutdown(std::net::Shutdown::Both);
        }
        (
            std::mem::take(&mut queue.accepted),
            std::mem::take(&mut queue.external),
        )
    };
    drop(unclaimed);
    for connection in connections {
        native_ws_by_id(connection, |connection| {
            native_ws_close_socket(
                &mut native_ws_lock(&connection.state),
                &connection.writer,
                1001,
                "server shutdown",
                None,
            );
        });
    }
    shared.runtime.unpark();
}

// The handlers of servers whose close found the program cancelled. On TS a
// handler runs in an execution linked to the cancellation of `listen`.
fn native_ws_server_tasks_to_cancel() -> Vec<usize> {
    native_ws_server_host(|host| {
        let cancelling: Vec<i64> = host
            .servers
            .iter_mut()
            .filter(|(_, entry)| entry.cancelling)
            .map(|(server, entry)| {
                entry.cancelling = false;
                *server
            })
            .collect();
        // A handler whose external connection the provider abandoned is
        // cancelled too.
        host.tasks
            .iter()
            .filter(|(_, (server, handler))| {
                cancelling.contains(server)
                    || matches!(
                        handler,
                        NativeWsServerHandler::External(_, abandoned)
                            if abandoned.swap(false, std::sync::atomic::Ordering::AcqRel)
                    )
            })
            .map(|(task, _)| *task)
            .collect()
    })
}

fn native_ws_server_forget(server: i64) {
    native_ws_server_host(|host| host.servers.remove(&server));
}

fn native_ws_server_wait(operation: NativeWebSocketOperation, captures: Vec<V>) -> V {
    V::effect(Instruction::WebSocket(operation), captures)
}

// The dispatcher Fiber: each connection starts a handler Fiber of the
// server. Once the server closes, it waits for the handlers to end.
fn native_ws_server_dispatch(server: V, handler: V) -> V {
    V::bind(
        native_ws_server_wait(
            NativeWebSocketOperation::ServerAccept,
            vec![server.clone(), handler.clone()],
        ),
        V::fun(vec![server, handler], |c, more| {
            if more.boolean() {
                native_ws_server_dispatch(c[0].clone(), c[1].clone())
            } else {
                native_ws_server_wait(NativeWebSocketOperation::ServerDrained, vec![c[0].clone()])
            }
        }),
    )
}

// One connection's handler, in its own scope.
fn native_ws_server_handler_plan(handler: V, connection: V) -> V {
    V::effect(
        Instruction::Scoped,
        vec![native_stream_defer(vec![handler, connection], |c, _| {
            c[0].apply(c[1].clone())
        })],
    )
}

fn native_ws_server_parts(handle: &V) -> (V, V) {
    let handle = native_http_inner(handle, NATIVE_WS_SERVER_HANDLE);
    (handle.field("server"), handle.field("dispatcher"))
}

// Closes a server and waits for its handlers, then stops its dispatcher.
// A program that is cancelled also cancels the handlers. Closing twice does
// nothing more.
fn native_ws_server_close_effect(handle: V) -> V {
    let (server, dispatcher) = native_ws_server_parts(&handle);
    V::bind(
        V::leaf(vec![server.clone()], |c, context| {
            let server = native_http_int(&c[0]);
            native_ws_server_close(server);
            if context.cancelled {
                native_ws_server_host(|host| {
                    if let Some(entry) = host.servers.get_mut(&server) {
                        entry.cancelling = true;
                    }
                });
            }
            Ok(V::Unit)
        }),
        V::fun(vec![server, dispatcher], |c, _| {
            // An external provider closes its connections and its listener,
            // and waits for the handlers, which end meanwhile.
            let drained = match NATIVE_EXTERNAL_WEBSOCKET_SERVER.get() {
                Some(start) => V::bind(
                    native_external_effect(start, vec![V::text("closeServer"), c[0].clone()]),
                    V::fun(vec![c[0].clone()], |c, _| {
                        native_ws_server_wait(
                            NativeWebSocketOperation::ServerDrained,
                            vec![c[0].clone()],
                        )
                    }),
                ),
                None => native_ws_server_wait(
                    NativeWebSocketOperation::ServerDrained,
                    vec![c[0].clone()],
                ),
            };
            V::bind(
                drained,
                V::fun(c.to_vec(), |c, _| {
                    V::bind(
                        native_operation("std/effect::interrupt", vec![c[1].clone()]),
                        V::fun(vec![c[0].clone()], |c, _| {
                            V::leaf(vec![c[0].clone()], |c, _| {
                                native_ws_server_forget(native_http_int(&c[0]));
                                Ok(V::Unit)
                            })
                        }),
                    )
                }),
            )
        }),
    )
}

// Listens and starts the dispatcher in the current scope, which closes the
// server when it ends.
fn native_ws_server_listen_effect(options: V) -> V {
    let listen = match NATIVE_EXTERNAL_WEBSOCKET_SERVER.get() {
        Some(start) => native_external_effect(start, vec![V::text("listen"), options.clone()]),
        None => V::leaf(vec![options.clone()], native_ws_server_listen),
    };
    let acquire = V::bind(
        listen,
        V::fun(vec![options.field("handler")], |c, server| {
            V::bind(
                native_operation(
                    "std/effect::fork",
                    vec![native_ws_server_dispatch(server.clone(), c[0].clone())],
                ),
                V::fun(vec![server], |c, dispatcher| {
                    stream_pure(V::adt(
                        NATIVE_WS_SERVER_HANDLE,
                        native_http_record(vec![
                            ("server", c[0].clone()),
                            ("dispatcher", dispatcher),
                        ]),
                    ))
                }),
            )
        }),
    );
    V::effect(
        Instruction::AcquireRelease,
        vec![
            acquire,
            V::fun(vec![], |_, handle| native_ws_server_close_effect(handle)),
        ],
    )
}

/// The listen options as an external provider receives them: the hostname,
/// the port, the path, the subprotocols, and the receive buffer. Options the
/// built-in host rejects are the same defect.
pub fn native_websocket_server_listen_options(
    options: &V,
) -> Result<(Option<String>, i64, String, Vec<String>, i64), NativeExit> {
    let hostname = options.optional_field("hostname");
    let hostname = hostname
        .tagged("std/prelude::Just")
        .then(|| native_text(&hostname.payload()).to_owned());
    let port = native_http_int(&options.field("port"));
    let path = native_text(&options.field("path")).to_owned();
    let protocols: Vec<String> = native_sse_list(&options.field("protocols"))
        .iter()
        .map(|protocol| native_text(protocol).to_owned())
        .collect();
    let capacity = native_http_int(native_http_inner(
        &options.field("receiveBuffer"),
        "std/stream::BufferCapacity",
    ));
    if !native_ws_server_options_valid(hostname.as_deref(), port, &path, &protocols, capacity) {
        return Err(native_ws_server_invalid());
    }
    Ok((hostname, port, path, protocols, capacity))
}

/// Opens a server whose connections an external provider hands over
/// through the returned inlet. It runs on the runtime's thread.
pub fn native_websocket_server_external_open() -> (i64, NativeWsServerInlet) {
    let shared = std::sync::Arc::new(NativeWsServerShared {
        queue: Default::default(),
        options: NativeWsServerOptions {
            path: String::new(),
            protocols: Vec::new(),
            capacity: 1,
        },
        runtime: std::thread::current(),
    });
    let id = native_ws_server_host(|host| {
        host.next += 1;
        let id = host.next;
        host.servers.insert(
            id,
            NativeWsServerEntry {
                shared: shared.clone(),
                stop: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
                acceptor: None,
                connections: Vec::new(),
                running: 0,
                cancelling: false,
            },
        );
        id
    });
    (id, NativeWsServerInlet { shared })
}

/// Forgets a server whose provider did not start it.
pub fn native_websocket_server_external_forget(server: i64) {
    native_ws_server_forget(server);
}

/// Where an external provider's accepted connections enter a server, from
/// any thread.
#[derive(Clone)]
pub struct NativeWsServerInlet {
    shared: std::sync::Arc<NativeWsServerShared>,
}

/// An accepted connection's handler, as an external provider waits for it.
pub struct NativeWsServerHandling {
    done: std::sync::Mutex<std::sync::mpsc::Receiver<bool>>,
    abandoned: std::sync::Arc<std::sync::atomic::AtomicBool>,
    runtime: std::thread::Thread,
}

impl NativeWsServerHandling {
    /// Waits until the handler ends: true when it completed, false when it
    /// failed, was cancelled, or never ran.
    pub fn completed(&self) -> bool {
        self.done.lock().unwrap().recv().unwrap_or(false)
    }

    /// Cancels the handler, as the provider gave up the connection.
    pub fn abandon(&self) {
        self.abandoned
            .store(true, std::sync::atomic::Ordering::Release);
        self.runtime.unpark();
    }
}

impl NativeWsServerInlet {
    /// Hands one connection, by the provider glue's number, to the server's
    /// handler, or None once the server closed.
    pub fn offer(&self, id: i64, protocol: String) -> Option<NativeWsServerHandling> {
        let (done, received) = std::sync::mpsc::channel();
        let abandoned = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        {
            let mut queue = self.shared.queue();
            if queue.closed {
                return None;
            }
            queue.external.push_back(NativeWsExternalAccept {
                id,
                protocol,
                done,
                abandoned: abandoned.clone(),
            });
        }
        self.shared.runtime.unpark();
        Some(NativeWsServerHandling {
            done: std::sync::Mutex::new(received),
            abandoned,
            runtime: self.shared.runtime.clone(),
        })
    }

    /// Takes no more connections and drops the ones not taken yet, for a
    /// server whose `listen` did not succeed.
    pub fn close(&self) {
        let pending = {
            let mut queue = self.shared.queue();
            queue.closed = true;
            std::mem::take(&mut queue.external)
        };
        drop(pending);
    }
}

pub fn native_websocket_server_operation(name: &str, arguments: Vec<V>) -> V {
    match name {
        "std/websocket/server::listen" => native_ws_server_listen_effect(arguments[0].clone()),
        "std/websocket/server::closeServer" => native_ws_server_close_effect(arguments[0].clone()),
        _ => panic!("Rust ABI: unknown std/websocket/server operation {name}"),
    }
}

#[cfg(test)]
mod ws_server_tests {
    use super::native_ws_server_options_valid;

    #[test]
    fn rejects_empty_or_untrimmed_hostname() {
        assert!(!native_ws_server_options_valid(Some(""), 0, "/ws", &[], 4));
        assert!(!native_ws_server_options_valid(
            Some(" 127.0.0.1"),
            0,
            "/ws",
            &[],
            4
        ));
        assert!(!native_ws_server_options_valid(
            Some("localhost "),
            0,
            "/ws",
            &[],
            4
        ));
        assert!(!native_ws_server_options_valid(
            Some("local host"),
            0,
            "/ws",
            &[],
            4
        ));
        assert!(!native_ws_server_options_valid(
            Some("127.0.0.1\0bad"),
            0,
            "/ws",
            &[],
            4
        ));
        assert!(!native_ws_server_options_valid(
            Some("local\r\nhost"),
            0,
            "/ws",
            &[],
            4
        ));
        assert!(!native_ws_server_options_valid(
            Some("host\x7fname"),
            0,
            "/ws",
            &[],
            4
        ));
    }

    #[test]
    fn rejects_path_fragment_and_query() {
        assert!(!native_ws_server_options_valid(
            Some("127.0.0.1"),
            0,
            "/ws#frag",
            &[],
            4
        ));
        assert!(!native_ws_server_options_valid(
            Some("127.0.0.1"),
            0,
            "/ws?a=1",
            &[],
            4
        ));
    }

    #[test]
    fn accepts_valid_options() {
        assert!(!native_ws_server_options_valid(
            Some("localhost\u{feff}"),
            0,
            "/ws",
            &[],
            4
        ));
        assert!(native_ws_server_options_valid(
            Some("localhost\u{85}"),
            0,
            "/ws",
            &[],
            4
        ));
        assert!(native_ws_server_options_valid(None, 0, "/ws", &[], 4));
        assert!(native_ws_server_options_valid(
            Some("127.0.0.1"),
            8080,
            "/ws/events",
            &["chat".to_owned()],
            4
        ));
    }

    #[test]
    fn invalid_listen_options_defect_keeps_call_site_source() {
        use crate::{
            native_http_record, native_locate_value, native_websocket_server_operation,
            NativeContext, NativeExit, NativeSource, Shared, V,
        };
        const CALL_SITE: &NativeSource = &NativeSource {
            file: "ws.ssrg",
            line: 9,
            column: 25,
        };
        let options = native_http_record(vec![
            ("hostname", V::text("127.0.0.1")),
            ("port", V::Int(-1)),
            ("path", V::text("/ws")),
            ("protocols", V::Array(Shared::new(Vec::new()))),
            (
                "receiveBuffer",
                V::adt("std/stream::BufferCapacity", V::Int(4)),
            ),
            ("handler", V::fun(vec![], |_, _| V::Unit)),
        ]);
        let effect = native_locate_value(
            CALL_SITE,
            native_websocket_server_operation("std/websocket/server::listen", vec![options]),
        );
        let outcome = NativeContext::default().root(effect);
        let Err(NativeExit::Defect(defects)) = outcome else {
            panic!("expected Defect for invalid listen options");
        };
        assert_eq!(defects[0].source, Some(CALL_SITE));
        assert_eq!(defects[0].value, "WebSocket server options are invalid");
    }
}
