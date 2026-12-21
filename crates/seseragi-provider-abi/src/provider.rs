use crate::{Attachment, Call, Completion, ProviderError, Registration, Sink, Value};
use std::collections::BTreeMap;
use std::sync::Arc;

/// The kind of a Contract operation (spec 15.5).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OperationKind {
    OneShot,
    Resource,
    Subscription,
}

pub(crate) type CallHandler = dyn Fn(Value, Call) -> Completion + Send + Sync;
pub(crate) type SubscribeHandler =
    dyn Fn(Value, Sink) -> Result<Registration, ProviderError> + Send + Sync;
pub(crate) type SubscribeWithAttachmentHandler =
    dyn Fn(Value, Attachment, Sink) -> Result<Registration, ProviderError> + Send + Sync;

pub(crate) enum Handler {
    Call(OperationKind, Arc<CallHandler>),
    Subscribe(Arc<SubscribeHandler>),
    SubscribeWithAttachment(Arc<SubscribeWithAttachmentHandler>),
}

impl Handler {
    fn kind(&self) -> OperationKind {
        match self {
            Self::Call(kind, _) => *kind,
            Self::Subscribe(_) | Self::SubscribeWithAttachment(_) => OperationKind::Subscription,
        }
    }
}

/// The handlers of one provider, by Contract operation name (spec 15.58).
///
/// A provider crate's entry function builds it without starting any host
/// work; the runtime registers it once, before `main`, and checks it against
/// the Contract with [`Provider::check`].
#[derive(Default)]
pub struct Provider {
    pub(crate) operations: BTreeMap<String, Handler>,
    duplicates: Vec<String>,
}

impl Provider {
    pub fn new() -> Self {
        Self::default()
    }

    /// A one-shot operation: one start, one success or typed failure.
    pub fn one_shot(
        self,
        name: impl Into<String>,
        handler: impl Fn(Value, Call) -> Completion + Send + Sync + 'static,
    ) -> Self {
        self.register(
            name.into(),
            Handler::Call(OperationKind::OneShot, Arc::new(handler)),
        )
    }

    /// A resource operation, whose success is a [`Value::Handle`].
    pub fn resource(
        self,
        name: impl Into<String>,
        handler: impl Fn(Value, Call) -> Completion + Send + Sync + 'static,
    ) -> Self {
        self.register(
            name.into(),
            Handler::Call(OperationKind::Resource, Arc::new(handler)),
        )
    }

    /// A subscription operation, which delivers events through a [`Sink`].
    pub fn subscription(
        self,
        name: impl Into<String>,
        handler: impl Fn(Value, Sink) -> Result<Registration, ProviderError> + Send + Sync + 'static,
    ) -> Self {
        self.register(name.into(), Handler::Subscribe(Arc::new(handler)))
    }

    /// A subscription operation that also pulls an application input stream
    /// through an [`Attachment`] (spec 15.59).
    pub fn subscription_with_attachment(
        self,
        name: impl Into<String>,
        handler: impl Fn(Value, Attachment, Sink) -> Result<Registration, ProviderError>
            + Send
            + Sync
            + 'static,
    ) -> Self {
        self.register(
            name.into(),
            Handler::SubscribeWithAttachment(Arc::new(handler)),
        )
    }

    /// Whether `operation` is a subscription registered to accept an
    /// [`Attachment`] (`None` when the operation is missing or not a
    /// subscription). [`Provider::check`] does not distinguish attachment
    /// subscriptions from plain subscriptions; callers that start an
    /// attachment operation use this helper or handle
    /// `StartError::MissingAttachmentSupport` from
    /// `start_subscription_with_attachment`.
    pub fn accepts_attachment(&self, operation: &str) -> Option<bool> {
        match self.operations.get(operation)? {
            Handler::Subscribe(_) => Some(false),
            Handler::SubscribeWithAttachment(_) => Some(true),
            Handler::Call(_, _) => None,
        }
    }

    fn register(mut self, name: String, handler: Handler) -> Self {
        if self.operations.contains_key(&name) {
            self.duplicates.push(name);
        } else {
            self.operations.insert(name, handler);
        }
        self
    }

    /// Checks the registration against the Contract's operations and the
    /// operations the program uses (spec 15.58). Every problem is reported.
    pub fn check(
        &self,
        contract: &[(&str, OperationKind)],
        used: &[&str],
    ) -> Result<(), Vec<RegistrationError>> {
        let mut errors = self
            .duplicates
            .iter()
            .map(|name| RegistrationError::Duplicate(name.clone()))
            .collect::<Vec<_>>();
        for (name, handler) in &self.operations {
            match contract.iter().find(|(operation, _)| operation == name) {
                None => errors.push(RegistrationError::Unknown(name.clone())),
                Some((_, kind)) if *kind != handler.kind() => {
                    errors.push(RegistrationError::KindMismatch {
                        operation: name.clone(),
                        contract: *kind,
                        registered: handler.kind(),
                    })
                }
                Some(_) => {}
            }
        }
        for name in used {
            if !self.operations.contains_key(*name) {
                errors.push(RegistrationError::Missing((*name).to_owned()));
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
}

/// Why a registration does not match the Contract. The runtime stops before
/// `main` with exit code 2 and names the provider, service, and operation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RegistrationError {
    /// The program uses an operation that has no handler.
    Missing(String),
    /// The Contract has no operation of this name.
    Unknown(String),
    /// The same name was registered twice.
    Duplicate(String),
    KindMismatch {
        operation: String,
        contract: OperationKind,
        registered: OperationKind,
    },
}

impl std::fmt::Display for RegistrationError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing(name) => write!(formatter, "operation {name} has no handler"),
            Self::Unknown(name) => write!(formatter, "the Contract has no operation {name}"),
            Self::Duplicate(name) => write!(formatter, "operation {name} is registered twice"),
            Self::KindMismatch {
                operation,
                contract,
                registered,
            } => write!(
                formatter,
                "operation {operation} is {contract:?} in the Contract but registered as {registered:?}"
            ),
        }
    }
}

impl std::error::Error for RegistrationError {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Completion, Outcome};

    fn unit(_: Value, _: Call) -> Completion {
        Completion::Done(Ok(Outcome::Success(Value::Unit)))
    }

    #[test]
    fn check_reports_every_mismatch_with_the_contract() {
        let provider = Provider::new()
            .one_shot("now", unit)
            .one_shot("now", unit)
            .resource("sleep", unit)
            .one_shot("tick", unit);
        let contract = [
            ("now", OperationKind::OneShot),
            ("sleep", OperationKind::OneShot),
            ("open", OperationKind::Resource),
        ];
        let errors = provider.check(&contract, &["now", "open"]).unwrap_err();
        assert_eq!(
            errors,
            [
                RegistrationError::Duplicate("now".into()),
                RegistrationError::KindMismatch {
                    operation: "sleep".into(),
                    contract: OperationKind::OneShot,
                    registered: OperationKind::Resource,
                },
                RegistrationError::Unknown("tick".into()),
                RegistrationError::Missing("open".into()),
            ]
        );
        assert!(Provider::new()
            .one_shot("now", unit)
            .check(&contract, &["now"])
            .is_ok());
    }

    #[test]
    fn provider_is_shared_across_threads() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<Provider>();
        assert_send_sync::<Value>();
    }
}
