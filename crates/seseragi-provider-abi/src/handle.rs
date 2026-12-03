use std::any::Any;
use std::sync::Arc;

/// An opaque handle a resource operation returns (spec 15.59).
///
/// It wraps any `Send + Sync + 'static` value of the provider and can be
/// neither cloned nor serialized. The bridge owns the token after the
/// resource succeeds, checks its owner, service, and handle type before
/// passing it back, and drops it only after the Contract's release completes
/// or the process exits. Dropping it is never a substitute for the release.
pub struct HandleToken {
    value: Arc<dyn Any + Send + Sync>,
}

impl HandleToken {
    pub fn new<T: Send + Sync + 'static>(value: T) -> Self {
        Self {
            value: Arc::new(value),
        }
    }

    /// The wrapped value, if it has type `T`. A provider returns a
    /// [`crate::ProviderError`] when the type differs.
    pub fn get<T: 'static>(&self) -> Option<&T> {
        self.value.downcast_ref()
    }

    /// Whether both are the same token.
    pub fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.value, &other.value)
    }

    /// A reference that the bridge passes back to the owning provider. It
    /// is the same token, not a copy.
    pub(crate) fn share(&self) -> Self {
        Self {
            value: Arc::clone(&self.value),
        }
    }
}

impl std::fmt::Debug for HandleToken {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("HandleToken(..)")
    }
}

#[cfg(test)]
mod tests {
    use super::HandleToken;

    #[test]
    fn exposes_the_wrapped_value_only_at_its_type() {
        let token = HandleToken::new(String::from("file"));
        assert_eq!(token.get::<String>().map(String::as_str), Some("file"));
        assert!(token.get::<u32>().is_none());
        assert!(token.same(&token.share()));
    }
}
