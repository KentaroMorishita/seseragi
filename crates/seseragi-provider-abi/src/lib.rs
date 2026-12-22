//! The Rust Provider Runtime ABI v1 (spec 15.57–15.59).
//!
//! A native provider crate depends on this crate and exports a function that
//! returns a [`Provider`]. The native runtime registers that provider before
//! the application's `main` starts, checks it against the service Contract,
//! and calls its handlers with [`Value`]s, never with the runtime's internal
//! representation.
//!
//! The provider side of the boundary is [`Provider`], [`Value`], [`Outcome`],
//! [`ProviderError`], [`Call`], [`Completer`], [`HandleToken`], [`Sink`],
//! [`Registration`], and the application's [`Callback`] with its
//! [`Invocation`]. The bridge side, which the runtime uses to drive a call,
//! is in [`bridge`].

pub mod bridge;
mod call;
mod callback;
mod handle;
mod provider;
mod subscription;
mod value;

pub use call::{Call, Completer, Completion, Outcome, ProviderError};
pub use callback::{Callback, Invocation, Pull, Reply};
pub use handle::HandleToken;
pub use provider::{OperationKind, Provider, RegistrationError};
pub use subscription::{Attachment, AttachmentItem, AttachmentSource, Registration, Sink};
pub use value::{Value, ValueError, MAX_SAFE_INT, MIN_SAFE_INT};

/// The ABI identity a provider manifest's backend names (spec 15.57).
pub const ABI_IDENTITY: &str = "seseragi/provider-abi/rust";
/// The ABI major; it equals this crate's major version.
pub const ABI_MAJOR: u64 = 1;

#[cfg(test)]
mod tests {
    #[test]
    fn identity_and_major_match_the_spec_artifact() {
        let artifact = include_str!(
            "../../../examples/spec/artifacts/provider-rust-abi-schema-1/core/abi.json"
        );
        assert!(artifact.contains(&format!("\"identity\": \"{}\"", super::ABI_IDENTITY)));
        assert!(artifact.contains(&format!("\"abiMajor\": {}", super::ABI_MAJOR)));
        assert!(artifact.contains(&format!("\"name\": \"{}\"", env!("CARGO_PKG_NAME"))));
        assert_eq!(
            env!("CARGO_PKG_VERSION_MAJOR"),
            super::ABI_MAJOR.to_string()
        );
    }
}
