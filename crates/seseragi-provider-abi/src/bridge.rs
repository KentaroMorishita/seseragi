//! The runtime side of the boundary: starting calls and subscriptions of a
//! registered [`Provider`] and observing their outcome (spec 15.58, 15.59).
//!
//! These functions run a handler on the calling thread; the runtime chooses
//! that thread, such as a worker it may block. Decoding values against the
//! Contract's logical types is the runtime's part, so a result-stage defect
//! comes from there.

pub use crate::call::PanicCause;
use crate::call::{CallState, LateDefect, Slot};
use crate::provider::CallHandler;
use crate::provider::Handler;
use crate::subscription::{Event, SinkState};
use crate::{
    Attachment, Call, Callback, Completion, HandleToken, Outcome, Provider, ProviderError,
    Registration, Sink, Value,
};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::Ordering;
use std::sync::Arc;

pub use crate::callback::{CallbackTarget, InvocationTarget};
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
    /// The operation is registered as a plain subscription without
    /// [`Attachment`] support, so it cannot satisfy an attachment operation.
    MissingAttachmentSupport(String),
}

/// A one-shot or resource call. The runtime holds it to cancel the call and
/// to observe its outcome, and keeps it after cancellation until the
/// provider settles (spec 15.27).
pub struct PendingCall {
    state: Arc<CallState>,
}

/// Runs a prepared call's handler, on whichever thread the runtime chooses.
/// Dropping it without running the handler is a defect of the call.
pub struct CallRunner {
    state: Arc<CallState>,
    handler: Arc<CallHandler>,
    ran: bool,
}

impl Drop for CallRunner {
    fn drop(&mut self) {
        if !self.ran {
            self.state.commit(Slot::NotRun);
        }
        let mut cell = self.state.cell.lock().unwrap();
        cell.handler_running = false;
        drop(cell);
        self.state.wake();
    }
}

/// Prepares a one-shot or resource operation without running provider code,
/// so the runtime can cancel the call while a worker blocks in the handler.
pub fn prepare_call(
    provider: &Provider,
    operation: &str,
) -> Result<(PendingCall, CallRunner), StartError> {
    let Some(Handler::Call(_, handler)) = provider.operations.get(operation) else {
        return Err(StartError::NoHandler(operation.to_owned()));
    };
    let state = Arc::new(CallState::default());
    Ok((
        PendingCall {
            state: Arc::clone(&state),
        },
        CallRunner {
            state,
            handler: Arc::clone(handler),
            ran: false,
        },
    ))
}

/// The reference to a handle that the runtime passes back to the provider
/// that returned it, in the input of a later operation (spec 15.59, step 2).
/// It is the same token, not a copy: the runtime keeps the owned token and
/// drops it only after the Contract's release completes.
pub fn lend(token: &HandleToken) -> HandleToken {
    token.share()
}

/// Prepares a call and runs its handler on this thread.
pub fn start_call(
    provider: &Provider,
    operation: &str,
    input: Value,
) -> Result<PendingCall, StartError> {
    let (pending, runner) = prepare_call(provider, operation)?;
    runner.run(input);
    Ok(pending)
}

/// Revokes a lent [`Callback`]. The runtime keeps it with the resource and
/// revokes it at the resource's release; later invocations are
/// [`crate::Reply::Aborted`] without reaching the runtime. Dropping the lease
/// does not revoke.
pub struct CallbackLease {
    shared: Arc<crate::callback::CallbackShared>,
}

impl CallbackLease {
    pub fn revoke(&self) {
        let target = self.shared.target.lock().unwrap().take();
        drop(target);
    }

    /// Whether the lease was revoked.
    pub fn is_revoked(&self) -> bool {
        self.shared.target.lock().unwrap().is_none()
    }
}

/// A callback for `target`, to lend with a call, and the lease that revokes it.
pub fn lend_callback(target: impl CallbackTarget + 'static) -> (Callback, CallbackLease) {
    let target: Arc<dyn CallbackTarget> = Arc::new(target);
    let shared = Arc::new(crate::callback::CallbackShared {
        target: std::sync::Mutex::new(Some(target)),
    });
    (
        Callback {
            shared: Arc::clone(&shared),
        },
        CallbackLease { shared },
    )
}

impl CallRunner {
    /// Lends `callback` to the handler, which gets it from
    /// [`crate::Call::callback`].
    pub fn with_callback(self, callback: Callback) -> Self {
        *self.state.callback.lock().unwrap() = Some(callback);
        self
    }
}

impl CallRunner {
    /// Runs the handler. A panic, a [`ProviderError`], a dropped completer,
    /// or a pending handler without a completer each becomes a defect.
    pub fn run(mut self, input: Value) {
        self.ran = true;
        let call = Call {
            state: Arc::clone(&self.state),
        };
        match catch_unwind(AssertUnwindSafe(|| (self.handler)(input, call))) {
            Ok(Completion::Done(result)) => self.state.commit(Slot::Completed(result)),
            Ok(Completion::Pending) => {
                if !self.state.completer_taken.load(Ordering::SeqCst) {
                    self.state.commit(Slot::PendingWithoutCompleter);
                }
            }
            Err(payload) => self.state.commit_panic(PanicCause::new(payload)),
        }
    }
}

impl PendingCall {
    /// Calls `waker` from whichever thread changes the call: a result, a
    /// settlement, or a late note. A runtime wakes its scheduler with it and
    /// then polls; `waker` must not block or touch the call.
    pub fn set_waker(&self, waker: impl Fn() + Send + Sync + 'static) {
        *self.state.waker.lock().unwrap() = Some(std::sync::Arc::new(waker));
        // A change before the waker was set is not missed.
        self.state.wake();
    }

    /// Requests cancellation. It changes the outcome only when no result was
    /// committed yet; then the provider's hook runs once.
    pub fn cancel(&self) {
        self.state.cancel();
    }

    /// The outcome once it is committed. It is returned once; the
    /// cancellation outcome stays and is returned each time.
    pub fn try_outcome(&self) -> Option<CallOutcome> {
        let mut cell = self.state.cell.lock().unwrap();
        take_outcome(&mut cell.slot)
    }

    /// Waits for the outcome.
    pub fn wait(&self) -> CallOutcome {
        let mut cell = self.state.cell.lock().unwrap();
        loop {
            if let Some(outcome) = take_outcome(&mut cell.slot) {
                return outcome;
            }
            cell = self.state.ready.wait(cell).unwrap();
        }
    }

    /// Waits until the provider finished its side of the call, which after
    /// cancellation may be later than the outcome: the handler returned, a
    /// taken completer completed or was dropped, and no cancellation hook is
    /// running. Then the late handles and late defects are final.
    pub fn wait_settled(&self) {
        let mut cell = self.state.cell.lock().unwrap();
        while cell.handler_running || cell.completer_live || cell.hooks_running > 0 {
            cell = self.state.ready.wait(cell).unwrap();
        }
    }

    /// Whether the provider finished its side of the call, including any
    /// cancellation hook.
    pub fn is_settled(&self) -> bool {
        let cell = self.state.cell.lock().unwrap();
        !cell.handler_running && !cell.completer_live && cell.hooks_running == 0
    }

    /// Completions after the first, each a protocol defect that was
    /// recorded and discarded.
    pub fn protocol_violations(&self) -> usize {
        self.state.cell.lock().unwrap().extra_completions
    }

    /// Defects that arrived after the outcome was committed: those after
    /// cancellation won, a panic of the cancellation hook, and a handler
    /// panic after its result. They do not change the outcome; the runtime
    /// keeps them as diagnostic notes (spec 15.27).
    pub fn take_late_defects(&self) -> Vec<Defect> {
        std::mem::take(&mut self.state.cell.lock().unwrap().late_defects)
            .into_iter()
            .map(|late| match late {
                LateDefect::Error(error) => Defect::provider_error(error),
                LateDefect::Panic(cause) => Defect::panic(cause),
                LateDefect::Dropped => Defect::call(DROPPED_COMPLETER),
            })
            .collect()
    }

    /// Resource handles that succeeded after cancellation won. The runtime
    /// releases each before discarding it (spec 15.27).
    pub fn take_late_handles(&self) -> Vec<HandleToken> {
        std::mem::take(&mut self.state.cell.lock().unwrap().late_handles)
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
        Slot::NotRun => CallOutcome::Defect(Defect::call(
            "the runtime dropped the call before running its handler",
        )),
        Slot::Panicked(cause) => CallOutcome::Defect(Defect::panic(cause)),
    };
    Some(outcome)
}

/// A registered subscription.
pub struct Subscription {
    state: Arc<SinkState>,
    registration: Registration,
    attachment: Option<Attachment>,
}

/// Starts a subscription with `initial_demand` values the consumer accepts
/// before its first [`Subscription::demand`]. The bridge prepares that
/// capacity before the handler registers, so events the host sends while it
/// registers stay queued and reach the consumer only after the registration
/// succeeds; if it fails, they are discarded and the sink is closed.
pub fn start_subscription(
    provider: &Provider,
    operation: &str,
    input: Value,
    initial_demand: u64,
) -> Result<Result<Subscription, Defect>, StartError> {
    let Some(Handler::Subscribe(handler)) = provider.operations.get(operation) else {
        return Err(StartError::NoHandler(operation.to_owned()));
    };
    let handler = Arc::clone(handler);
    Ok(run_subscription(initial_demand, None, move |sink| {
        handler(input, sink)
    }))
}

/// Starts a subscription that also pulls an application input stream through
/// an [`Attachment`]. If registration fails or panics, or when the returned
/// [`Subscription`] is unsubscribed or dropped, the bridge closes the
/// attachment.
pub fn start_subscription_with_attachment(
    provider: &Provider,
    operation: &str,
    input: Value,
    attachment: Attachment,
    initial_demand: u64,
) -> Result<Result<Subscription, Defect>, StartError> {
    let handler = match provider.operations.get(operation) {
        Some(Handler::SubscribeWithAttachment(handler)) => Arc::clone(handler),
        Some(Handler::Subscribe(_)) => {
            let _ = attachment.close_caught();
            return Err(StartError::MissingAttachmentSupport(operation.to_owned()));
        }
        _ => {
            let _ = attachment.close_caught();
            return Err(StartError::NoHandler(operation.to_owned()));
        }
    };
    let owned_attachment = attachment.clone();
    let result = run_subscription(
        initial_demand,
        Some(owned_attachment.clone()),
        move |sink| handler(input, attachment, sink),
    );
    if result.is_err() {
        let _ = owned_attachment.close_caught();
    }
    Ok(result)
}

fn run_subscription(
    initial_demand: u64,
    attachment: Option<Attachment>,
    start: impl FnOnce(Sink) -> Result<Registration, ProviderError>,
) -> Result<Subscription, Defect> {
    let state = Arc::new(SinkState::default());
    state.inner.lock().unwrap().demand = initial_demand;
    let sink = Sink {
        state: Arc::clone(&state),
    };
    let defect = match catch_unwind(AssertUnwindSafe(|| start(sink))) {
        Ok(Ok(registration)) => {
            let subscription = Subscription {
                state,
                registration,
                attachment,
            };
            // The initial demand the host did not use while registering goes
            // to the source, as a later `demand` would.
            let remaining = {
                let inner = subscription.state.inner.lock().unwrap();
                (!inner.ended && !inner.unsubscribed).then_some(inner.demand)
            };
            if let Some(remaining) = remaining.filter(|count| *count > 0) {
                subscription.forward_demand(remaining);
            }
            return Ok(subscription);
        }
        Ok(Err(error)) => Defect::provider_error(error),
        Err(payload) => Defect::panic(PanicCause::new(payload)),
    };
    // A sink the handler kept stays closed: its later events are late.
    let mut inner = state.inner.lock().unwrap();
    inner.unsubscribed = true;
    inner.queue.clear();
    Err(defect)
}

impl Subscription {
    /// Asks the source for `count` more events. Demand is a positive count
    /// (spec 15.36); none reaches the source after the producer ended or the
    /// consumer unsubscribed. A panic of the provider's demand callback ends
    /// the subscription with a defect.
    pub fn demand(&self, count: u64) {
        if count == 0 {
            return;
        }
        {
            let mut inner = self.state.inner.lock().unwrap();
            if inner.ended || inner.unsubscribed {
                return;
            }
            inner.demand = inner.demand.saturating_add(count);
        }
        self.forward_demand(count);
    }

    /// Calls the provider's demand callback; its panic ends the
    /// subscription with a defect.
    fn forward_demand(&self, count: u64) {
        let demand = &self.registration.demand;
        if let Err(payload) = catch_unwind(AssertUnwindSafe(|| demand(count))) {
            let mut inner = self.state.inner.lock().unwrap();
            if !inner.ended && !inner.unsubscribed {
                inner.end_with(Event::Defect(ProviderError::with_source(
                    "the provider's demand callback panicked",
                    PanicCause::new(payload),
                )));
                drop(inner);
                self.state.notify();
            }
        }
    }

    /// Runs `waker` from the provider's thread after each event arrives and
    /// when the subscription ends, so a consumer that polls with
    /// [`Subscription::try_next`] does not block. An event already queued
    /// runs it once at once.
    pub fn set_waker(&self, waker: impl Fn() + Send + Sync + 'static) {
        let waker: crate::subscription::Waker = Arc::new(waker);
        *self.state.waker.lock().unwrap() = Some(Arc::clone(&waker));
        let queued = !self.state.inner.lock().unwrap().queue.is_empty();
        if queued {
            waker();
        }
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
    /// the committed terminal and the values before it stay (spec 15.38). A
    /// panic of the provider's unsubscribe callback is a cleanup defect.
    /// It takes `&self`, so a runtime can share the subscription with the
    /// thread that calls the provider.
    pub fn unsubscribe(&self) -> Result<(), Defect> {
        {
            let mut inner = self.state.inner.lock().unwrap();
            if inner.unsubscribed {
                return Ok(());
            }
            inner.unsubscribed = true;
            inner.demand = 0;
            if !inner.ended {
                inner.queue.clear();
            }
            self.state.ready.notify_all();
        }
        let attachment_panic = self
            .attachment
            .as_ref()
            .and_then(|attachment| attachment.close_caught().err());
        let unsubscribe_panic = self
            .registration
            .unsubscribe
            .lock()
            .unwrap()
            .take()
            .and_then(|unsubscribe| catch_unwind(AssertUnwindSafe(unsubscribe)).err());
        match attachment_panic.or(unsubscribe_panic) {
            Some(payload) => Err(Defect::panic(PanicCause::new(payload))),
            None => Ok(()),
        }
    }

    /// Events that arrived after the end or after unsubscribing.
    pub fn late_events(&self) -> usize {
        self.state.inner.lock().unwrap().late
    }

    /// Values the provider sent beyond demand, each a protocol defect.
    pub fn protocol_violations(&self) -> usize {
        self.state.inner.lock().unwrap().protocol_violations
    }
}

/// Dropping a subscription unsubscribes it, so an early exit still detaches
/// from the host and closes the sink. A cleanup defect is then dropped;
/// call [`Subscription::unsubscribe`] first to observe it.
impl Drop for Subscription {
    fn drop(&mut self) {
        let _ = self.unsubscribe();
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

#[cfg(test)]
mod tests;
