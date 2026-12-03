//! The runtime side of the boundary: starting calls and subscriptions of a
//! registered [`Provider`] and observing their outcome (spec 15.58, 15.59).
//!
//! These functions run a handler on the calling thread; the runtime chooses
//! that thread, such as a worker it may block. Decoding values against the
//! Contract's logical types is the runtime's part, so a result-stage defect
//! comes from there.

pub use crate::call::PanicCause;
use crate::call::{CallState, LateDefect, Slot};
use crate::provider::Handler;
use crate::subscription::{Event, SinkState};
use crate::{
    Call, Completion, HandleToken, Outcome, Provider, ProviderError, Registration, Sink, Value,
};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::Ordering;
use std::sync::Arc;

pub use crate::subscription::Event as SubscriptionEvent;

/// Where a `provider-boundary` defect happened (spec 15.19).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Stage {
    Input,
    Call,
    Result,
}

/// A `provider-boundary` defect. Its cause is the [`ProviderError`] with its
/// source chain, or the panic payload as text.
#[derive(Debug)]
pub struct Defect {
    pub stage: Stage,
    pub message: String,
    pub cause: Option<Box<dyn std::error::Error + Send + Sync>>,
}

impl Defect {
    fn call(message: impl Into<String>) -> Self {
        Self {
            stage: Stage::Call,
            message: message.into(),
            cause: None,
        }
    }

    fn panic(cause: PanicCause) -> Self {
        Self {
            stage: Stage::Call,
            message: "the provider panicked".to_owned(),
            cause: Some(Box::new(cause)),
        }
    }

    fn provider_error(error: ProviderError) -> Self {
        Self {
            stage: Stage::Call,
            message: error.message().to_owned(),
            cause: Some(Box::new(error)),
        }
    }
}

/// The terminal outcome of one call (spec 15.26).
#[derive(Debug)]
pub enum CallOutcome {
    Success(Value),
    Failure(Value),
    Defect(Defect),
    Cancelled,
}

/// Why the bridge could not start an operation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StartError {
    /// No handler of the right kind has this name. A checked registration
    /// never reaches this.
    NoHandler(String),
}

/// A started one-shot or resource call.
pub struct PendingCall {
    state: Arc<CallState>,
}

/// Starts a one-shot or resource operation, running its handler on this
/// thread. A panic, a [`ProviderError`], a dropped completer, or a pending
/// handler without a completer each becomes a defect.
pub fn start_call(
    provider: &Provider,
    operation: &str,
    input: Value,
) -> Result<PendingCall, StartError> {
    let Some(Handler::Call(_, handler)) = provider.operations.get(operation) else {
        return Err(StartError::NoHandler(operation.to_owned()));
    };
    let state = Arc::new(CallState::default());
    let call = Call {
        state: Arc::clone(&state),
    };
    match catch_unwind(AssertUnwindSafe(|| handler(input, call))) {
        Ok(Completion::Done(result)) => state.commit(Slot::Completed(result)),
        Ok(Completion::Pending) => {
            if !state.completer_taken.load(Ordering::SeqCst) {
                state.commit(Slot::PendingWithoutCompleter);
            }
        }
        Err(payload) => state.commit_panic(PanicCause::new(payload)),
    }
    Ok(PendingCall { state })
}

impl PendingCall {
    /// Requests cancellation. It changes the outcome only when no result was
    /// committed yet; then the provider's hook runs once.
    pub fn cancel(&self) {
        self.state.cancel();
    }

    /// The outcome once it is committed.
    pub fn try_outcome(&self) -> Option<CallOutcome> {
        let mut slot = self.state.slot.lock().unwrap();
        take_outcome(&mut slot.0)
    }

    /// Waits for the outcome.
    pub fn wait(self) -> CallOutcome {
        let mut slot = self.state.slot.lock().unwrap();
        loop {
            if let Some(outcome) = take_outcome(&mut slot.0) {
                return outcome;
            }
            slot = self.state.ready.wait(slot).unwrap();
        }
    }

    /// Completions after the first, each a protocol defect that was
    /// recorded and discarded.
    pub fn protocol_violations(&self) -> usize {
        self.state.extra_completions.load(Ordering::SeqCst)
    }

    /// Defects that arrived after cancellation won. They do not change the
    /// outcome; the runtime keeps them as diagnostic notes (spec 15.27).
    pub fn take_late_defects(&self) -> Vec<Defect> {
        std::mem::take(&mut *self.state.late_defects.lock().unwrap())
            .into_iter()
            .map(|late| match late {
                LateDefect::Error(error) => Defect::provider_error(error),
                LateDefect::Panic(cause) => Defect::panic(cause),
                LateDefect::Dropped => Defect::call(DROPPED_COMPLETER),
            })
            .collect()
    }

    /// A resource handle that succeeded after cancellation won. The runtime
    /// releases it before discarding it (spec 15.27).
    pub fn take_late_handle(&self) -> Option<HandleToken> {
        self.state.late_handle.lock().unwrap().take()
    }
}

const DROPPED_COMPLETER: &str = "the provider dropped the completer without completing the call";

fn take_outcome(slot: &mut Slot) -> Option<CallOutcome> {
    let outcome = match std::mem::replace(slot, Slot::Taken) {
        Slot::Empty => {
            *slot = Slot::Empty;
            return None;
        }
        Slot::Taken => return None,
        Slot::Cancelled => {
            // Cancellation stays committed, so a late resource success is
            // still kept for release.
            *slot = Slot::Cancelled;
            return Some(CallOutcome::Cancelled);
        }
        Slot::Completed(Ok(Outcome::Success(value))) => CallOutcome::Success(value),
        Slot::Completed(Ok(Outcome::Failure(value))) => CallOutcome::Failure(value),
        Slot::Completed(Err(error)) => CallOutcome::Defect(Defect::provider_error(error)),
        Slot::Dropped => CallOutcome::Defect(Defect::call(DROPPED_COMPLETER)),
        Slot::PendingWithoutCompleter => CallOutcome::Defect(Defect::call(
            "the handler returned Pending without taking the completer",
        )),
        Slot::Panicked(cause) => CallOutcome::Defect(Defect::panic(cause)),
    };
    Some(outcome)
}

/// A registered subscription.
pub struct Subscription {
    state: Arc<SinkState>,
    registration: Registration,
}

/// Starts a subscription. Events the host sends while the handler registers
/// stay queued and reach the consumer only after the registration succeeds;
/// if it fails, they are discarded.
pub fn start_subscription(
    provider: &Provider,
    operation: &str,
    input: Value,
) -> Result<Result<Subscription, Defect>, StartError> {
    let Some(Handler::Subscribe(handler)) = provider.operations.get(operation) else {
        return Err(StartError::NoHandler(operation.to_owned()));
    };
    let state = Arc::new(SinkState::default());
    let sink = Sink {
        state: Arc::clone(&state),
    };
    let defect = match catch_unwind(AssertUnwindSafe(|| handler(input, sink))) {
        Ok(Ok(registration)) => {
            return Ok(Ok(Subscription {
                state,
                registration,
            }))
        }
        Ok(Err(error)) => Defect::provider_error(error),
        Err(payload) => Defect {
            stage: Stage::Call,
            message: "the provider panicked".to_owned(),
            cause: Some(Box::new(PanicCause::new(payload))),
        },
    };
    // A sink the handler kept stays closed: its later events are late.
    let mut inner = state.inner.lock().unwrap();
    inner.unsubscribed = true;
    inner.queue.clear();
    Ok(Err(defect))
}

impl Subscription {
    /// Asks the source for `count` more events. Demand is a positive count
    /// (spec 15.36); none reaches the source after the producer ended or the
    /// consumer unsubscribed.
    pub fn demand(&self, count: u64) {
        if count == 0 {
            return;
        }
        {
            let inner = self.state.inner.lock().unwrap();
            if inner.ended || inner.unsubscribed {
                return;
            }
        }
        self.registration.demand(count);
    }

    /// The next event, without waiting.
    pub fn try_next(&self) -> Option<Event> {
        self.state.inner.lock().unwrap().queue.pop_front()
    }

    /// Waits for the next event; `None` once the subscription ended and its
    /// events were taken, or after unsubscribing.
    pub fn next(&self) -> Option<Event> {
        let mut inner = self.state.inner.lock().unwrap();
        loop {
            if let Some(event) = inner.queue.pop_front() {
                return Some(event);
            }
            if inner.ended || inner.unsubscribed {
                return None;
            }
            inner = self.state.ready.wait(inner).unwrap();
        }
    }

    /// Detaches from the host once. Before the producer ended, it discards
    /// queued events and later events are late. After the producer ended,
    /// the committed terminal and the values before it stay (spec 15.38).
    pub fn unsubscribe(&mut self) {
        {
            let mut inner = self.state.inner.lock().unwrap();
            if inner.unsubscribed {
                return;
            }
            inner.unsubscribed = true;
            if !inner.ended {
                inner.queue.clear();
            }
            self.state.ready.notify_all();
        }
        self.registration.unsubscribe();
    }

    /// Events that arrived after the end or after unsubscribing.
    pub fn late_events(&self) -> usize {
        self.state.inner.lock().unwrap().late
    }
}

/// A handle the bridge owns, with the metadata it checks before passing the
/// token back to a provider (spec 15.20, 15.59).
pub struct OwnedHandle {
    token: HandleToken,
    pub provider: String,
    pub service: String,
    pub handle_type: String,
}

/// Why a handle cannot go back to a provider.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum HandleError {
    WrongOwner,
}

impl OwnedHandle {
    pub fn new(
        token: HandleToken,
        provider: impl Into<String>,
        service: impl Into<String>,
        handle_type: impl Into<String>,
    ) -> Self {
        Self {
            token,
            provider: provider.into(),
            service: service.into(),
            handle_type: handle_type.into(),
        }
    }

    /// The token as a [`Value::Handle`] for its owner, after checking the
    /// provider, service, and handle type.
    pub fn pass_to(
        &self,
        provider: &str,
        service: &str,
        handle_type: &str,
    ) -> Result<Value, HandleError> {
        if self.provider == provider && self.service == service && self.handle_type == handle_type {
            Ok(Value::Handle(self.token.share()))
        } else {
            Err(HandleError::WrongOwner)
        }
    }
}

/// Dropping a subscription unsubscribes it, so an early exit still detaches
/// from the host and closes the sink.
impl Drop for Subscription {
    fn drop(&mut self) {
        self.unsubscribe();
    }
}

#[cfg(test)]
mod tests;
