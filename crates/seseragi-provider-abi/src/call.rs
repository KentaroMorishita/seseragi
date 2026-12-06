use crate::{Callback, HandleToken, Value};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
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
    /// bridge calls it at most once, and only when cancellation won over the
    /// result. A later registration replaces an earlier one that has not run;
    /// one registered after cancellation won runs at once, and one registered
    /// after a result won never runs.
    pub fn on_cancel(&self, hook: impl FnOnce() + Send + 'static) {
        // Locks are taken hook first, then cell, everywhere. A running hook
        // is counted before the locks are released, so supervision waits for
        // it (see `PendingCall::wait_settled`). A replaced hook is dropped
        // only after both locks are released, since dropping a completer it
        // owns commits to the cell.
        let mut state = self.state.hook.lock().unwrap();
        if matches!(*state, HookState::Ran) {
            return;
        }
        let run = {
            let mut cell = self.state.cell.lock().unwrap();
            match cell.slot {
                Slot::Empty => None,
                Slot::Cancelled => {
                    cell.hooks_running += 1;
                    Some(true)
                }
                _ => Some(false),
            }
        };
        match run {
            None => {
                let replaced = std::mem::replace(&mut *state, HookState::Waiting(Box::new(hook)));
                drop(state);
                drop(replaced);
            }
            Some(true) => {
                *state = HookState::Ran;
                drop(state);
                self.state.run_hook(Box::new(hook));
            }
            Some(false) => {
                drop(state);
                drop(hook);
            }
        }
    }

    /// The application's callback that the runtime lent with this call, if
    /// the operation's input has one, such as the request handler of a
    /// server's `listen` (spec 15.59).
    pub fn callback(&self) -> Option<Callback> {
        self.state.callback.lock().unwrap().clone()
    }

    /// The completer of this call. Only the first request gets one.
    pub fn completer(&self) -> Option<Completer> {
        if self.state.completer_taken.swap(true, Ordering::SeqCst) {
            return None;
        }
        self.state.cell.lock().unwrap().completer_live = true;
        Some(Completer {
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
        // After its commit, so supervision sees the completion first.
        let mut cell = self.state.cell.lock().unwrap();
        cell.completer_live = false;
        self.state.wake();
    }
}

pub(crate) enum Slot {
    Empty,
    Completed(Result<Outcome, ProviderError>),
    Dropped,
    PendingWithoutCompleter,
    /// The runtime dropped the runner without running the handler.
    NotRun,
    Panicked(PanicCause),
    Cancelled,
    /// The bridge took the outcome; later completions are protocol defects.
    Taken,
}

enum HookState {
    None,
    Waiting(Box<dyn FnOnce() + Send>),
    Ran,
}

pub(crate) struct CallState {
    pub(crate) cancelled: AtomicBool,
    hook: Mutex<HookState>,
    pub(crate) completer_taken: AtomicBool,
    pub(crate) cell: Mutex<CallCell>,
    pub(crate) ready: Condvar,
    /// Called after every change the runtime may observe.
    pub(crate) waker: Mutex<Option<Waker>>,
    /// The callback the runtime lent with the call.
    pub(crate) callback: Mutex<Option<Callback>>,
}

pub(crate) type Waker = Arc<dyn Fn() + Send + Sync>;

impl Default for CallState {
    fn default() -> Self {
        Self {
            cancelled: AtomicBool::new(false),
            hook: Mutex::new(HookState::None),
            completer_taken: AtomicBool::new(false),
            cell: Mutex::new(CallCell::default()),
            ready: Condvar::new(),
            waker: Mutex::new(None),
            callback: Mutex::new(None),
        }
    }
}

pub(crate) struct CallCell {
    pub(crate) slot: Slot,
    /// The provider delivered a completion: a result, a dropped completer,
    /// a panic, or a return without a completer. A later completion is a
    /// duplicate.
    pub(crate) settled: bool,
    /// Whether a taken completer can still complete. Supervision waits for
    /// it, since a late handle may still arrive through it.
    pub(crate) completer_live: bool,
    /// Cancellation hooks still running. Supervision waits for them too.
    pub(crate) hooks_running: usize,
    /// Whether the handler has not returned yet. Supervision waits for it.
    pub(crate) handler_running: bool,
    /// Completions after the first, each a protocol defect (spec 15.34).
    pub(crate) extra_completions: usize,
    /// Resource handles that succeeded after cancellation, which the
    /// runtime releases before discarding them (spec 15.27).
    pub(crate) late_handles: Vec<HandleToken>,
    /// Defects that arrived after cancellation won, kept as notes.
    pub(crate) late_defects: Vec<LateDefect>,
}

impl Default for CallCell {
    fn default() -> Self {
        Self {
            slot: Slot::Empty,
            settled: false,
            completer_live: false,
            hooks_running: 0,
            handler_running: true,
            extra_completions: 0,
            late_handles: Vec::new(),
            late_defects: Vec::new(),
        }
    }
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

impl CallState {
    /// Wakes waiting threads and the runtime's waker.
    pub(crate) fn wake(&self) {
        self.ready.notify_all();
        let waker = self.waker.lock().unwrap().clone();
        if let Some(waker) = waker {
            waker();
        }
    }

    /// The first commit decides the terminal state; later ones are late.
    pub(crate) fn commit(&self, next: Slot) {
        self.commit_with(next, false);
    }

    /// Commits a panic the bridge caught from the handler. It wins over a
    /// completer the same unwind dropped, so the panic stays the cause.
    pub(crate) fn commit_panic(&self, cause: PanicCause) {
        self.commit_with(Slot::Panicked(cause), true);
    }

    /// The first commit decides the terminal state. A later defect does not
    /// change it but stays as a diagnostic note (spec 15.27). When a result
    /// wins, a waiting cancellation hook can never run, so it is retired and
    /// dropped outside the locks: it may own the call or its completer.
    fn commit_with(&self, next: Slot, panic_overrides_drop: bool) {
        let retired = {
            let mut hook = self.hook.lock().unwrap();
            let mut cell = self.cell.lock().unwrap();
            // A completion when the provider already finished its side is a
            // duplicate, whether the outcome was a result or cancellation.
            let duplicate = cell.settled && matches!(next, Slot::Completed(_));
            if duplicate {
                cell.extra_completions += 1;
            }
            if matches!(
                next,
                Slot::Completed(_)
                    | Slot::Dropped
                    | Slot::Panicked(_)
                    | Slot::PendingWithoutCompleter
                    | Slot::NotRun
            ) {
                cell.settled = true;
            }
            let wins = matches!(cell.slot, Slot::Empty)
                || (panic_overrides_drop && matches!(cell.slot, Slot::Dropped));
            if wins {
                cell.slot = next;
            } else {
                match (&cell.slot, next) {
                    // Every handle acquired after cancellation is kept for
                    // release, a duplicate's too.
                    (
                        Slot::Cancelled,
                        Slot::Completed(Ok(Outcome::Success(Value::Handle(handle)))),
                    ) => cell.late_handles.push(handle),
                    (Slot::Cancelled, Slot::Completed(Err(error))) => {
                        cell.late_defects.push(LateDefect::Error(error))
                    }
                    (Slot::Cancelled, Slot::Dropped) => cell.late_defects.push(LateDefect::Dropped),
                    (_, Slot::Panicked(cause)) => cell.late_defects.push(LateDefect::Panic(cause)),
                    (Slot::Cancelled, _) => {}
                    (_, Slot::Completed(_)) if !duplicate => cell.extra_completions += 1,
                    _ => {}
                }
            }
            self.wake();
            let result_won = wins && !matches!(cell.slot, Slot::Cancelled);
            if result_won && matches!(*hook, HookState::Waiting(_)) {
                Some(std::mem::replace(&mut *hook, HookState::Ran))
            } else {
                None
            }
        };
        drop(retired);
    }

    /// Requests cancellation and, when it wins, calls a waiting hook once.
    /// With no hook yet, one registered later runs at once.
    pub(crate) fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        let hook = {
            let mut state = self.hook.lock().unwrap();
            let mut cell = self.cell.lock().unwrap();
            if !matches!(cell.slot, Slot::Empty) {
                return;
            }
            cell.slot = Slot::Cancelled;
            self.wake();
            match std::mem::replace(&mut *state, HookState::None) {
                HookState::Waiting(hook) => {
                    *state = HookState::Ran;
                    cell.hooks_running += 1;
                    Some(hook)
                }
                other => {
                    *state = other;
                    None
                }
            }
        };
        if let Some(hook) = hook {
            self.run_hook(hook);
        }
    }

    /// Runs a counted cancellation hook; its panic becomes a late defect
    /// note, recorded before the hook stops counting as running.
    fn run_hook(&self, hook: Box<dyn FnOnce() + Send>) {
        let result = catch_unwind(AssertUnwindSafe(hook));
        let mut cell = self.cell.lock().unwrap();
        if let Err(payload) = result {
            cell.late_defects
                .push(LateDefect::Panic(PanicCause::new(payload)));
        }
        cell.hooks_running -= 1;
        self.wake();
    }
}
