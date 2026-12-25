//! The toolchain's own client providers for native programs (spec 15.55):
//! `std/http::HttpClient` with one HTTP/1.1 exchange per connection, and
//! `std/websocket::WebSocketClient`, both over TCP or TLS. They use the same
//! Rust ABI as an external provider.
mod exchange;
// A client uses a part of what the runtime's file holds.
#[allow(dead_code)]
mod frame;
mod http1;
mod transport;
#[allow(dead_code)]
mod url;
mod websocket;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod websocket_tests;

pub use exchange::http_client_provider;
pub use websocket::websocket_client_provider;
