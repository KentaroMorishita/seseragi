//! The toolchain's own `std/http::HttpClient` provider for native programs
//! (spec 15.55): one HTTP/1.1 exchange per connection, over TCP or TLS. It
//! uses the same Rust ABI as an external provider.
mod exchange;
mod http1;
mod transport;

#[cfg(test)]
mod tests;

pub use exchange::http_client_provider;
