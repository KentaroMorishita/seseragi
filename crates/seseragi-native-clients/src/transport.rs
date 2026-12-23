//! The connection of one exchange: plain TCP for `http://`, TLS for
//! `https://`. Reading and writing run on different threads.
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, RootCertStore};
use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::{Arc, Mutex, OnceLock};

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

pub(crate) struct Transport {
    pub(crate) reader: Box<dyn Read + Send>,
    pub(crate) writer: Box<dyn Write + Send>,
}

pub(crate) fn plain(stream: &TcpStream) -> io::Result<Transport> {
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
pub(crate) fn tls(
    stream: &TcpStream,
    host: &str,
    config: fn() -> Arc<ClientConfig>,
) -> Result<Transport, String> {
    if let Some(feature) = missing_cpu_feature() {
        return Err(format!("TLS needs the CPU feature {feature}"));
    }
    let name = ServerName::try_from(host.to_owned()).map_err(|error| error.to_string())?;
    let mut connection =
        ClientConnection::new(config(), name).map_err(|error| error.to_string())?;
    let mut socket = stream.try_clone().map_err(|error| error.to_string())?;
    while connection.is_handshaking() {
        connection
            .complete_io(&mut socket)
            .map_err(|error| error.to_string())?;
    }
    // The client's last handshake message may still be buffered.
    while connection.wants_write() {
        connection
            .write_tls(&mut socket)
            .map_err(|error| error.to_string())?;
    }
    let writer = stream.try_clone().map_err(|error| error.to_string())?;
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

/// Stops both directions; a thread blocked on the connection wakes up.
pub(crate) fn shut_down(stream: &TcpStream) {
    let _ = stream.shutdown(Shutdown::Both);
}
