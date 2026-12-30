//! Connections that wait for the next request to the same origin.
use crate::transport::{Target, Transport};
use std::collections::VecDeque;
use std::io::{ErrorKind, Read};
use std::net::TcpStream;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// Shorter than the 5 seconds after which a Node server closes a connection.
const LONGEST_WAIT: Duration = Duration::from_secs(4);
const ORIGIN_LIMIT: usize = 8;
const TOTAL_LIMIT: usize = 32;

pub(crate) struct Connection {
    /// The socket of `transport`.
    pub(crate) stream: TcpStream,
    pub(crate) transport: Transport,
}

impl Connection {
    /// Whether the peer neither closed the connection nor sent anything since
    /// the last response. This does not wait. TLS may still bring messages of
    /// its own here, such as session tickets.
    fn is_quiet(&mut self) -> bool {
        self.stream.set_nonblocking(true).is_ok()
            && matches!(
                self.transport.reader.read(&mut [0]),
                Err(error) if error.kind() == ErrorKind::WouldBlock
            )
            && self.stream.set_nonblocking(false).is_ok()
    }
}

#[derive(Clone, PartialEq)]
struct Origin {
    tls: bool,
    host: String,
    port: u16,
}

impl Origin {
    fn of(target: &Target) -> Self {
        Self {
            tls: target.tls,
            host: target.host.clone(),
            port: target.port,
        }
    }
}

struct Waiting {
    origin: Origin,
    until: Instant,
    connection: Connection,
}

#[derive(Default)]
struct State {
    /// The connection that came last is at the end.
    waiting: VecDeque<Waiting>,
    /// Whether a thread closes the connections whose time is up.
    watched: bool,
}

#[derive(Default)]
pub(crate) struct Pool {
    state: Mutex<State>,
    changed: Condvar,
}

impl Pool {
    pub(crate) fn take(&self, target: &Target) -> Option<Connection> {
        let origin = Origin::of(target);
        loop {
            let mut found = {
                let mut state = self.state.lock().unwrap();
                let index = state
                    .waiting
                    .iter()
                    .rposition(|waiting| waiting.origin == origin)?;
                state.waiting.remove(index)?
            };
            if found.until > Instant::now() && found.connection.is_quiet() {
                return Some(found.connection);
            }
        }
    }

    /// Keeps `connection` for a while. `offered` is the time that the server
    /// said it waits.
    pub(crate) fn put(
        self: &Arc<Self>,
        target: &Target,
        connection: Connection,
        offered: Option<Duration>,
    ) {
        let wait = offered.map_or(LONGEST_WAIT, |offered| offered.min(LONGEST_WAIT));
        if wait.is_zero() {
            return;
        }
        let origin = Origin::of(target);
        let mut state = self.state.lock().unwrap();
        if !state.watched {
            let pool = self.clone();
            let watch = std::thread::Builder::new()
                .name("seseragi-http-idle".into())
                .spawn(move || pool.close_expired());
            if watch.is_err() {
                return;
            }
            state.watched = true;
        }
        let same = |waiting: &Waiting| waiting.origin == origin;
        if state.waiting.iter().filter(|waiting| same(waiting)).count() >= ORIGIN_LIMIT {
            let oldest = state.waiting.iter().position(same);
            oldest.and_then(|index| state.waiting.remove(index));
        }
        if state.waiting.len() >= TOTAL_LIMIT {
            state.waiting.pop_front();
        }
        state.waiting.push_back(Waiting {
            origin,
            until: Instant::now() + wait,
            connection,
        });
        self.changed.notify_one();
    }

    /// Closes each connection when its time is up, and ends with the last.
    fn close_expired(&self) {
        let mut state = self.state.lock().unwrap();
        loop {
            let now = Instant::now();
            state.waiting.retain(|waiting| waiting.until > now);
            let Some(next) = state.waiting.iter().map(|waiting| waiting.until).min() else {
                state.watched = false;
                return;
            };
            state = self.changed.wait_timeout(state, next - now).unwrap().0;
        }
    }
}
