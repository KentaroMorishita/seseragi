use crate::{HandleToken, Value};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};

/// The result of an operation (spec 15.58). There is no defect variant: a
/// provider reports a defect with [`ProviderError`] or a panic.
#[derive(Debug, PartialEq)]
pub enum Outcome {
    /// The Contract's success value.
    Success(Value),
    /// A typed failure the Contract declares.
    Failure(Value),
}

/// A defect a provider reports instead of an [`Outcome`], like a thrown
/// error of the TypeScript ABI. The bridge turns it into a
/// `provider-boundary` defect and keeps its source chain as the cause; it is
/// never a typed failure.
#[derive(Debug)]
pub struct ProviderError {
    message: String,
    source: Option<Box<dyn std::error::Error + Send + Sync>>,
}

impl ProviderError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            source: None,
        }
    }

    pub fn with_source(
        message: impl Into<String>,
        source: impl Into<Box<dyn std::error::Error + Send + Sync>>,
    ) -> Self {
        Self {
            message: message.into(),
            source: Some(source.into()),
        }
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

impl std::fmt::Display for ProviderError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for ProviderError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.source
            .as_deref()
            .map(|source| source as &(dyn std::error::Error + 'static))
    }
}

/// What a one-shot or resource handler returns.
pub enum Completion {
    /// The result, returned from the handler itself.
    Done(Result<Outcome, ProviderError>),
    /// The handler took the call's [`Completer`] and completes it later,
    /// from any thread.
    Pending,
}

impl From<Result<Outcome, ProviderError>> for Completion {
    fn from(result: Result<Outcome, ProviderError>) -> Self {
        Self::Done(result)
    }
}

/// One call of an operation, given to its handler (spec 15.58, 15.59).
pub struct Call {
    pub(crate) state: Arc<CallState>,
}

impl Call {
    /// Whether the caller requested cancellation.
    pub fn is_cancelled(&self) -> bool {
        self.state.cancelled.load(Ordering::SeqCst)
    }

    /// Registers the cancellation hook of a cooperative operation. The
    /// bridge calls it at most once, after the request and only when the call
    /// has not completed yet. A later registration replaces an earlier one;
    /// one registered after cancellation won runs at once, and one
    /// registered after a result won never runs.
    pub fn on_cancel(&self, hook: impl FnOnce() + Send + 'static) {
        let mut slot = self.state.hook.lock().unwrap();
        if self.state.hook_ran.load(Ordering::SeqCst) {
            return;
        }
        // The hook lock is held, so a cancellation committing now takes the
        // stored hook after this returns.
        let terminal = match self.state.slot.lock().unwrap().0 {
            Slot::Empty => None,
            Slot::Cancelled => Some(true),
            _ => Some(false),
        };
        match terminal {
            None => *slot = Some(Box::new(hook)),
            Some(true) => {
                self.state.hook_ran.store(true, Ordering::SeqCst);
                drop(slot);
                hook();
            }
            Some(false) => {}
        }
    }

    /// The completer of this call. Only the first request gets one.
    pub fn completer(&self) -> Option<Completer> {
        (!self.state.completer_taken.swap(true, Ordering::SeqCst)).then(|| Completer {
            state: Arc::clone(&self.state),
            done: false,
        })
    }
}

/// Completes a call from any thread, exactly once. Dropping it without
/// completing is a defect of the call.
pub struct Completer {
    state: Arc<CallState>,
    done: bool,
}

impl Completer {
    pub fn complete(mut self, result: Result<Outcome, ProviderError>) {
        self.done = true;
        self.state.commit(Slot::Completed(result));
    }
}

impl Drop for Completer {
    fn drop(&mut self) {
        if !self.done {
            self.state.commit(Slot::Dropped);
        }
    }
}

pub(crate) enum Slot {
    Empty,
    Completed(Result<Outcome, ProviderError>),
    Dropped,
    PendingWithoutCompleter,
    Panicked(PanicCause),
    Cancelled,
    /// The bridge took the outcome; later completions are protocol defects.
    Taken,
}

#[derive(Default)]
pub(crate) struct CallState {
    pub(crate) cancelled: AtomicBool,
    hook: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    hook_ran: AtomicBool,
    pub(crate) completer_taken: AtomicBool,
    pub(crate) slot: Mutex<SlotCell>,
    pub(crate) ready: Condvar,
    /// Completions after the first, each a protocol defect (spec 15.34).
    pub(crate) extra_completions: AtomicUsize,
    /// A resource handle that succeeded after cancellation, which the bridge
    /// releases before discarding it (spec 15.27).
    pub(crate) late_handle: Mutex<Option<HandleToken>>,
    /// Defects that arrived after cancellation won.
    pub(crate) late_defects: Mutex<Vec<LateDefect>>,
}

pub(crate) enum LateDefect {
    Error(ProviderError),
    Panic(PanicCause),
    Dropped,
}

/// The payload of a provider panic, kept as the defect's cause (spec 15.58).
/// Its message is the payload's text when it is a string.
pub struct PanicCause {
    message: String,
    payload: Mutex<Option<Box<dyn std::any::Any + Send>>>,
}

impl PanicCause {
    pub(crate) fn new(payload: Box<dyn std::any::Any + Send>) -> Self {
        let message = payload
            .downcast_ref::<&str>()
            .map(|text| (*text).to_owned())
            .or_else(|| payload.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "a panic with a non-text payload".to_owned());
        Self {
            message,
            payload: Mutex::new(Some(payload)),
        }
    }

    /// Takes the original payload, as `std::panic::catch_unwind` gave it.
    pub fn take_payload(&self) -> Option<Box<dyn std::any::Any + Send>> {
        self.payload.lock().unwrap().take()
    }
}

impl std::fmt::Debug for PanicCause {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PanicCause")
            .field("message", &self.message)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Display for PanicCause {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for PanicCause {}

pub(crate) struct SlotCell(pub(crate) Slot);

impl Default for SlotCell {
    fn default() -> Self {
        Self(Slot::Empty)
    }
}

impl CallState {
    /// The first commit decides the terminal state; later ones are late.
    pub(crate) fn commit(&self, next: Slot) {
        let mut slot = self.slot.lock().unwrap();
        match (&slot.0, next) {
            (Slot::Empty, next) => {
                slot.0 = next;
                self.ready.notify_all();
            }
            (Slot::Cancelled, Slot::Completed(Ok(Outcome::Success(Value::Handle(handle))))) => {
                *self.late_handle.lock().unwrap() = Some(handle);
            }
            // A late defect does not change the cancellation, but stays as a
            // diagnostic note (spec 15.27).
            (Slot::Cancelled, Slot::Completed(Err(error))) => {
                self.late_defects
                    .lock()
                    .unwrap()
                    .push(LateDefect::Error(error));
            }
            (Slot::Cancelled, Slot::Panicked(cause)) => {
                self.late_defects
                    .lock()
                    .unwrap()
                    .push(LateDefect::Panic(cause));
            }
            (Slot::Cancelled, Slot::Dropped) => {
                self.late_defects.lock().unwrap().push(LateDefect::Dropped);
            }
            (_, Slot::Completed(_)) => {
                if !matches!(slot.0, Slot::Cancelled) {
                    self.extra_completions.fetch_add(1, Ordering::SeqCst);
                }
            }
            _ => {}
        }
    }

    /// Commits a panic the bridge caught from the handler. It wins over a
    /// completer the same unwind dropped, so the panic stays the cause.
    pub(crate) fn commit_panic(&self, cause: PanicCause) {
        let mut slot = self.slot.lock().unwrap();
        if matches!(slot.0, Slot::Empty | Slot::Dropped) {
            slot.0 = Slot::Panicked(cause);
            self.ready.notify_all();
        } else {
            drop(slot);
            self.commit(Slot::Panicked(cause));
        }
    }

    /// Requests cancellation and, when it wins, calls the hook once.
    pub(crate) fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        let won = {
            let mut slot = self.slot.lock().unwrap();
            if matches!(slot.0, Slot::Empty) {
                slot.0 = Slot::Cancelled;
                self.ready.notify_all();
                true
            } else {
                false
            }
        };
        if won {
            let hook = {
                let mut hook = self.hook.lock().unwrap();
                (!self.hook_ran.swap(true, Ordering::SeqCst))
                    .then(|| hook.take())
                    .flatten()
            };
            if let Some(hook) = hook {
                hook();
            }
        }
    }
}
