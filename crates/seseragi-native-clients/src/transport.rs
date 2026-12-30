//! The connection of one exchange or WebSocket: plain TCP for `http://` and
//! `ws://`, TLS for `https://` and `wss://`. Reading and writing run on
//! different threads.
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, RootCertStore};
use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::time::Duration;

/// The certificate authorities shipped with the toolchain, and nothing else:
/// neither the OS store nor environment variables are read (spec 15.55).
pub(crate) fn bundled_roots() -> Arc<ClientConfig> {
    static CONFIG: OnceLock<Arc<ClientConfig>> = OnceLock::new();
    CONFIG
        .get_or_init(|| {
            client_config(RootCertStore {
                roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
            })
        })
        .clone()
}

pub(crate) fn client_config(roots: RootCertStore) -> Arc<ClientConfig> {
    let mut config =
        ClientConfig::builder_with_provider(Arc::new(rustls_graviola::default_provider()))
            .with_safe_default_protocol_versions()
            .expect("the bundled cryptography supports TLS 1.2 and 1.3")
            .with_root_certificates(roots)
            .with_no_client_auth();
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Arc::new(config)
}

pub(crate) struct Target {
    pub(crate) tls: bool,
    pub(crate) host: String,
    pub(crate) port: u16,
    pub(crate) authority: String,
    pub(crate) path: String,
}

/// The target of an `http`, `https`, `ws` or `wss` URL.
pub(crate) fn target(url: &str) -> Option<Target> {
    let (scheme, rest) = url.split_once("://")?;
    let (tls, default_port) = match scheme {
        "http" | "ws" => (false, 80),
        "https" | "wss" => (true, 443),
        _ => return None,
    };
    // `parseUrl` rejects every fragment; a fragment is never sent.
    let rest = rest.split('#').next().unwrap_or("");
    let end = rest.find(['/', '?']).unwrap_or(rest.len());
    let (authority, path) = rest.split_at(end);
    let (host, port) = match authority.strip_prefix('[') {
        Some(rest) => {
            let (host, port) = rest.split_once(']')?;
            (host, port.strip_prefix(':'))
        }
        None => match authority.rsplit_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (authority, None),
        },
    };
    Some(Target {
        tls,
        host: host.into(),
        port: port
            .and_then(|port| port.parse().ok())
            .unwrap_or(default_port),
        authority: authority.into(),
        path: if path.starts_with('/') {
            path.into()
        } else {
            format!("/{path}")
        },
    })
}

/// The connection of a call that can stop at any time, also while it opens.
#[derive(Default)]
pub(crate) struct Line {
    stopped: AtomicBool,
    stream: Mutex<Option<TcpStream>>,
}

pub(crate) enum OpenError {
    Stopped,
    Dns(String),
    Connection(String),
    Tls(String),
    /// The certificate is for other names. The message has them and the host.
    CertificateName(String),
}

impl OpenError {
    fn connection(error: impl ToString) -> Self {
        Self::Connection(error.to_string())
    }

    fn tls(error: impl ToString) -> Self {
        Self::Tls(error.to_string())
    }

    fn handshake(error: io::Error) -> Self {
        use rustls::{CertificateError, Error};
        let cause = error
            .get_ref()
            .and_then(|cause| cause.downcast_ref::<Error>());
        match cause {
            Some(Error::InvalidCertificate(
                CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. },
            )) => Self::CertificateName(error.to_string()),
            _ => Self::tls(error),
        }
    }
}

impl Line {
    pub(crate) fn stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }

    pub(crate) fn stop(&self) {
        self.stopped.store(true, Ordering::Release);
        self.disconnect();
    }

    /// Stops both directions; a thread blocked on the connection wakes up.
    pub(crate) fn disconnect(&self) {
        if let Some(stream) = self.stream.lock().unwrap().as_ref() {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }

    pub(crate) fn stop_writing(&self) {
        if let Some(stream) = self.stream.lock().unwrap().as_ref() {
            let _ = stream.shutdown(Shutdown::Write);
        }
    }

    /// Connects to `target`, with a completed handshake for TLS.
    pub(crate) fn open(
        self: &Arc<Self>,
        target: &Target,
        config: fn() -> Arc<ClientConfig>,
    ) -> Result<Transport, OpenError> {
        let stream = self.connect(target)?;
        // Each write is a whole record or frame, so waiting to join them only
        // delays it.
        let _ = stream.set_nodelay(true);
        self.keep(&stream)?;
        let opened = if target.tls {
            tls(&stream, &target.host, config)
        } else {
            plain(&stream).map_err(OpenError::connection)
        };
        match opened {
            Err(_) if self.stopped() => Err(OpenError::Stopped),
            opened => opened,
        }
    }

    /// Lets go of the connection, so `stop` no longer reaches it.
    pub(crate) fn release(&self) -> Option<TcpStream> {
        let stream = self.stream.lock().unwrap().take();
        stream.filter(|_| !self.stopped())
    }

    /// Keeps the connection for `stop`, or refuses it when that came first.
    pub(crate) fn keep(&self, stream: &TcpStream) -> Result<(), OpenError> {
        let shared = stream.try_clone().map_err(OpenError::connection)?;
        *self.stream.lock().unwrap() = Some(shared);
        if self.stopped() {
            self.disconnect();
            return Err(OpenError::Stopped);
        }
        Ok(())
    }

    /// Connects on another thread, since name resolution and connecting block
    /// in the OS. After a stop no further attempt starts, and a connection
    /// that still opens is dropped unused.
    fn connect(self: &Arc<Self>, target: &Target) -> Result<TcpStream, OpenError> {
        let (connected, connecting) = mpsc::channel();
        let (host, port, connector) = (target.host.clone(), target.port, self.clone());
        std::thread::spawn(move || {
            let attempt = || {
                let addresses = (host.as_str(), port)
                    .to_socket_addrs()
                    .map_err(|error| OpenError::Dns(error.to_string()))?;
                let mut last = None;
                for address in addresses {
                    if connector.stopped() {
                        return Err(OpenError::Stopped);
                    }
                    match TcpStream::connect(address) {
                        Ok(stream) => return Ok(stream),
                        Err(error) => last = Some(error),
                    }
                }
                Err(match last {
                    Some(error) => OpenError::connection(error),
                    None => OpenError::Dns(format!("no address for {host}")),
                })
            };
            let _ = connected.send(attempt());
        });
        loop {
            if self.stopped() {
                return Err(OpenError::Stopped);
            }
            match connecting.recv_timeout(Duration::from_millis(20)) {
                Ok(result) => return result,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(OpenError::connection(
                        "connection attempt ended without a result",
                    ))
                }
            }
        }
    }
}

pub(crate) struct Transport {
    pub(crate) reader: Box<dyn Read + Send>,
    pub(crate) writer: Box<dyn Write + Send>,
}

fn plain(stream: &TcpStream) -> io::Result<Transport> {
    Ok(Transport {
        reader: Box::new(stream.try_clone()?),
        writer: Box::new(stream.try_clone()?),
    })
}

/// The first CPU feature the bundled cryptography needs and this CPU lacks.
/// The cryptography panics without them, so they are checked before its use.
fn missing_cpu_feature() -> Option<&'static str> {
    #[cfg(target_arch = "x86_64")]
    {
        macro_rules! first_missing {
            ($($feature:tt),*) => {
                [$(($feature, std::arch::is_x86_feature_detected!($feature))),*]
                    .into_iter()
                    .find_map(|(feature, present)| (!present).then_some(feature))
            };
        }
        first_missing!("aes", "pclmulqdq", "bmi1", "bmi2", "adx", "avx", "avx2")
    }
    #[cfg(target_arch = "aarch64")]
    {
        macro_rules! first_missing {
            ($($feature:tt),*) => {
                [$(($feature, std::arch::is_aarch64_feature_detected!($feature))),*]
                    .into_iter()
                    .find_map(|(feature, present)| (!present).then_some(feature))
            };
        }
        first_missing!("neon", "aes", "pmull", "sha2")
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    {
        Some("x86_64 or aarch64")
    }
}

/// Completes the handshake, so a certificate is checked before any byte of
/// the request is sent. Shutting `stream` down ends a blocked handshake.
fn tls(
    stream: &TcpStream,
    host: &str,
    config: fn() -> Arc<ClientConfig>,
) -> Result<Transport, OpenError> {
    if let Some(feature) = missing_cpu_feature() {
        return Err(OpenError::Tls(format!(
            "TLS needs the CPU feature {feature}"
        )));
    }
    let name = ServerName::try_from(host.to_owned()).map_err(OpenError::tls)?;
    let mut connection = ClientConnection::new(config(), name).map_err(OpenError::tls)?;
    let mut socket = stream.try_clone().map_err(OpenError::tls)?;
    while connection.is_handshaking() {
        connection
            .complete_io(&mut socket)
            .map_err(OpenError::handshake)?;
    }
    // The client's last handshake message may still be buffered.
    while connection.wants_write() {
        connection.write_tls(&mut socket).map_err(OpenError::tls)?;
    }
    let writer = stream.try_clone().map_err(OpenError::tls)?;
    let shared = Arc::new(Shared {
        connection: Mutex::new(connection),
        socket: Mutex::new(writer),
    });
    Ok(Transport {
        reader: Box::new(TlsReader {
            shared: shared.clone(),
            socket,
            records: Vec::new(),
            taken: 0,
        }),
        writer: Box::new(TlsWriter { shared }),
    })
}

struct Shared {
    connection: Mutex<ClientConnection>,
    /// Held while records are taken from `connection` and sent, so they reach
    /// the peer in order. It is always locked before `connection`.
    socket: Mutex<TcpStream>,
}

impl Shared {
    /// Sends the buffered records without holding the connection, so a peer
    /// that stops reading does not stop the response.
    fn flush(&self) -> io::Result<()> {
        let mut socket = self.socket.lock().unwrap();
        let mut records = Vec::new();
        {
            let mut connection = self.connection.lock().unwrap();
            while connection.wants_write() {
                connection.write_tls(&mut records)?;
            }
        }
        socket.write_all(&records)
    }
}

struct TlsReader {
    shared: Arc<Shared>,
    socket: TcpStream,
    /// Bytes from the socket; `taken` of them are already in the connection.
    records: Vec<u8>,
    taken: usize,
}

impl Read for TlsReader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        loop {
            // The connection refuses more records while it holds much
            // plaintext, so the plaintext always leaves first.
            match self.shared.connection.lock().unwrap().reader().read(buffer) {
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                // An end without `close_notify` is an error here, so a body
                // that runs to the end of the connection is not cut short.
                result => return result,
            }
            if self.taken == self.records.len() {
                self.records.resize(16 * 1024, 0);
                let count = self.socket.read(&mut self.records);
                self.records.truncate(*count.as_ref().unwrap_or(&0));
                self.taken = 0;
                match count {
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                    count => count?,
                };
            }
            let mut connection = self.shared.connection.lock().unwrap();
            // At the end of the socket this passes the end on.
            self.taken += connection.read_tls(&mut &self.records[self.taken..])?;
            connection
                .process_new_packets()
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        }
    }
}

struct TlsWriter {
    shared: Arc<Shared>,
}

impl Write for TlsWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let count = self
            .shared
            .connection
            .lock()
            .unwrap()
            .writer()
            .write(bytes)?;
        self.shared.flush()?;
        Ok(count)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.shared.flush()
    }
}
