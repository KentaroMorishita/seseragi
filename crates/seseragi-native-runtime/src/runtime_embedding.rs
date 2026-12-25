// The runtime of a program that a Rust host embeds (spec 11.14). Each host
// runtime owns one thread, which holds its globals, providers and scheduler.
// Every invocation is an independent root of that scheduler, so a Defect or a
// cancellation ends only the invocation it belongs to. Only plain data
// crosses the thread boundary: an invocation is built and its result is
// converted on the runtime's thread.

/// How an invocation that ran has ended.
#[derive(Clone, Debug, PartialEq)]
#[must_use = "an invocation can end with a failure, a cancellation or a defect"]
pub enum HostOutcome<T, E> {
    Success(T),
    Failure(E),
    Cancelled,
    Defect(HostDefect),
}

/// The causes of a Defect. The first is the primary cause; the others were
/// raised while the invocation cleaned up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostDefect {
    pub messages: Vec<String>,
}

impl HostDefect {
    fn new(message: impl Into<String>) -> Self {
        Self {
            messages: vec![message.into()],
        }
    }

    fn from_causes(causes: Vec<NativeDiagnostic<String>>) -> Self {
        Self {
            messages: causes
                .into_iter()
                .map(|cause| match cause.source {
                    Some(source) => format!("{source}: {cause}"),
                    None => cause.to_string(),
                })
                .collect(),
        }
    }
}

impl std::fmt::Display for HostDefect {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.messages.join("; "))
    }
}

impl std::error::Error for HostDefect {}

/// Why an invocation did not run, or why its result cannot be waited for.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum HostInvokeError {
    /// The runtime is closing or closed.
    Closed,
    /// An argument does not fit the declared Seseragi type.
    InvalidArgument { path: String, message: String },
    /// `wait` was called on the thread that runs the invocation, which would
    /// never return.
    RuntimeThread,
}

impl std::fmt::Display for HostInvokeError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Closed => formatter.write_str("the runtime is closed"),
            Self::InvalidArgument { path, message } => write!(formatter, "{path}: {message}"),
            Self::RuntimeThread => {
                formatter.write_str("cannot wait on the thread that runs the invocation")
            }
        }
    }
}

impl std::error::Error for HostInvokeError {}

// One value that the runtime's thread hands to a host thread or a Future.
struct HostSlot<T> {
    state: std::sync::Mutex<HostSlotState<T>>,
    ready: std::sync::Condvar,
}

struct HostSlotState<T> {
    value: Option<T>,
    waker: Option<std::task::Waker>,
}

// Host code never runs under these locks, so a poisoned one still holds a
// consistent state.
fn host_lock<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

// A waker is host code. Its panic goes to the host's hook and stops here, so
// it never ends the runtime's thread and the other invocations with it.
fn host_wake(waker: std::task::Waker) {
    let quiet = HOST_THREAD.replace(false);
    let woken = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| waker.wake()));
    HOST_THREAD.set(quiet);
    if let Err(payload) = woken {
        // Dropping the payload could panic again.
        std::mem::forget(payload);
    }
}

impl<T> HostSlot<T> {
    fn new(value: Option<T>) -> std::sync::Arc<Self> {
        std::sync::Arc::new(Self {
            state: std::sync::Mutex::new(HostSlotState { value, waker: None }),
            ready: std::sync::Condvar::new(),
        })
    }

    fn put(&self, value: T) {
        let waker = {
            let mut state = host_lock(&self.state);
            state.value = Some(value);
            state.waker.take()
        };
        self.ready.notify_all();
        if let Some(waker) = waker {
            host_wake(waker);
        }
    }

    fn wait(&self) -> T {
        let mut state = host_lock(&self.state);
        loop {
            if let Some(value) = state.value.take() {
                return value;
            }
            state = self
                .ready
                .wait(state)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
    }

    // The waker is stored under the lock that `put` takes, so a value that
    // arrives between two polls always wakes the Future.
    fn poll(&self, context: &mut std::task::Context<'_>) -> std::task::Poll<T> {
        let mut state = host_lock(&self.state);
        match state.value.take() {
            Some(value) => std::task::Poll::Ready(value),
            None => {
                state.waker = Some(context.waker().clone());
                std::task::Poll::Pending
            }
        }
    }
}

type HostStart = Box<dyn FnOnce() -> Result<V, HostInvokeError> + Send>;
type HostFinish = Box<dyn FnOnce(Result<NativeOutcome, HostInvokeError>) + Send>;

enum HostMessage {
    Invoke {
        id: u64,
        start: HostStart,
        finish: HostFinish,
    },
    Cancel(u64),
}

#[derive(Clone, Copy, PartialEq)]
enum HostPhase {
    Open,
    Closing,
    Closed,
}

struct HostState {
    phase: HostPhase,
    next: u64,
    messages: std::collections::VecDeque<HostMessage>,
    closed: Option<Result<(), HostDefect>>,
    closers: Vec<std::sync::Arc<HostSlot<Result<(), HostDefect>>>>,
}

struct HostShared {
    state: std::sync::Mutex<HostState>,
    thread: std::sync::OnceLock<std::thread::Thread>,
}

impl HostShared {
    fn wake(&self) {
        if let Some(thread) = self.thread.get() {
            thread.unpark();
        }
    }

    fn cancel(&self, id: u64) {
        let mut state = host_lock(&self.state);
        if state.phase == HostPhase::Open {
            state.messages.push_back(HostMessage::Cancel(id));
            drop(state);
            self.wake();
        }
    }

    fn on_runtime_thread(&self) -> bool {
        self.thread
            .get()
            .is_some_and(|thread| thread.id() == std::thread::current().id())
    }

    fn begin_close(&self) {
        let mut state = host_lock(&self.state);
        if state.phase == HostPhase::Open {
            state.phase = HostPhase::Closing;
            drop(state);
            self.wake();
        }
    }

    fn finish_close(&self, result: Result<(), HostDefect>) {
        let closers = {
            let mut state = host_lock(&self.state);
            state.phase = HostPhase::Closed;
            state.closed = Some(result.clone());
            std::mem::take(&mut state.closers)
        };
        for closer in closers {
            closer.put(result.clone());
        }
    }
}

/// Requests the cancellation of one invocation from any thread. It has no
/// effect once the invocation has ended.
#[derive(Clone)]
pub struct HostCanceller {
    target: Option<(std::sync::Arc<HostShared>, u64)>,
}

impl HostCanceller {
    pub fn cancel(&self) {
        if let Some((shared, id)) = &self.target {
            shared.cancel(*id);
        }
    }
}

type HostResult<T, E> = Result<HostOutcome<T, E>, HostInvokeError>;

/// An invocation that has started. Await it, or block with
/// [`HostInvocation::wait`].
///
/// Dropping it requests cancellation. Call [`HostInvocation::detach`] to let
/// the invocation run to its end without its result.
#[must_use = "dropping an invocation cancels it; await it, or call wait() or detach()"]
pub struct HostInvocation<T, E> {
    slot: std::sync::Arc<HostSlot<HostResult<T, E>>>,
    canceller: HostCanceller,
}

impl<T, E> HostInvocation<T, E> {
    /// An invocation that was refused before it started.
    pub fn refused(error: HostInvokeError) -> Self {
        Self {
            slot: HostSlot::new(Some(Err(error))),
            canceller: HostCanceller { target: None },
        }
    }

    /// Blocks this thread until the invocation has ended.
    pub fn wait(mut self) -> HostResult<T, E> {
        if let Some((shared, _)) = &self.canceller.target {
            if shared.on_runtime_thread() {
                return Err(HostInvokeError::RuntimeThread);
            }
        }
        let result = self.slot.wait();
        self.canceller.target = None;
        result
    }

    /// A handle that cancels this invocation while something else waits.
    pub fn canceller(&self) -> HostCanceller {
        self.canceller.clone()
    }

    /// Lets the invocation run to its end and discards its result.
    pub fn detach(mut self) {
        self.canceller.target = None;
    }
}

impl<T, E> std::future::Future for HostInvocation<T, E> {
    type Output = HostResult<T, E>;

    fn poll(
        mut self: std::pin::Pin<&mut Self>,
        context: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Self::Output> {
        let result = self.slot.poll(context);
        if result.is_ready() {
            self.canceller.target = None;
        }
        result
    }
}

impl<T, E> Drop for HostInvocation<T, E> {
    fn drop(&mut self) {
        self.canceller.cancel();
    }
}

/// The end of a runtime. Await it, or block with [`HostClose::wait`].
/// Dropping it does not stop the runtime from closing.
#[must_use = "the runtime has cleaned up only when this completes; await it or call wait()"]
pub struct HostClose {
    slot: std::sync::Arc<HostSlot<Result<(), HostDefect>>>,
    shared: std::sync::Arc<HostShared>,
}

impl HostClose {
    /// Blocks this thread until every invocation has ended and cleaned up.
    pub fn wait(self) -> Result<(), HostDefect> {
        if self.shared.on_runtime_thread() {
            return Err(HostDefect::new(
                "cannot wait for a runtime to close on its own thread",
            ));
        }
        self.slot.wait()
    }
}

impl std::future::Future for HostClose {
    type Output = Result<(), HostDefect>;

    fn poll(
        self: std::pin::Pin<&mut Self>,
        context: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Self::Output> {
        self.slot.poll(context)
    }
}

// Answers an invocation. When the runtime's thread ends without an answer,
// dropping this one still releases the host that waits.
struct HostReply<T, E>(Option<std::sync::Arc<HostSlot<HostResult<T, E>>>>);

impl<T, E> HostReply<T, E> {
    fn put(mut self, result: HostResult<T, E>) {
        if let Some(slot) = self.0.take() {
            slot.put(result);
        }
    }
}

impl<T, E> Drop for HostReply<T, E> {
    fn drop(&mut self) {
        if let Some(slot) = self.0.take() {
            slot.put(Ok(HostOutcome::Defect(HostDefect::new(
                "the runtime ended before the invocation did",
            ))));
        }
    }
}

/// One embedded program: its globals, providers and running invocations.
/// Dropping it closes the runtime without waiting.
pub struct HostRuntime {
    shared: std::sync::Arc<HostShared>,
}

impl HostRuntime {
    /// Starts the runtime's thread and runs `initialize` there, which
    /// registers the providers and evaluates the globals.
    pub fn start(
        trace: bool,
        initialize: impl FnOnce() + Send + 'static,
    ) -> Result<Self, HostDefect> {
        host_quiet_hook();
        let shared = std::sync::Arc::new(HostShared {
            state: std::sync::Mutex::new(HostState {
                phase: HostPhase::Open,
                next: 0,
                messages: std::collections::VecDeque::new(),
                closed: None,
                closers: Vec::new(),
            }),
            thread: std::sync::OnceLock::new(),
        });
        let started = HostSlot::new(None);
        let (runtime, ready) = (shared.clone(), started.clone());
        native_program_thread("seseragi", move || {
            HOST_THREAD.with(|quiet| quiet.set(true));
            let _ = runtime.thread.set(std::thread::current());
            native_host_run(&runtime, trace, initialize, &ready);
        })
        .map_err(|error| HostDefect::new(format!("cannot start the runtime's thread: {error}")))?;
        started.wait()?;
        Ok(Self { shared })
    }

    /// Starts one invocation. `start` builds its Effect and `success` and
    /// `failure` convert its result; all three run on the runtime's thread.
    pub fn invoke<T: Send + 'static, E: Send + 'static>(
        &self,
        start: impl FnOnce() -> V + Send + 'static,
        success: impl FnOnce(V) -> T + Send + 'static,
        failure: impl FnOnce(V) -> E + Send + 'static,
    ) -> HostInvocation<T, E> {
        self.try_invoke(move || Ok(start()), success, failure)
    }

    /// Like `invoke`, for a `start` that can refuse its arguments. It checks
    /// them on the runtime's thread, whose stack a deep value cannot exceed
    /// unnoticed.
    pub fn try_invoke<T: Send + 'static, E: Send + 'static>(
        &self,
        start: impl FnOnce() -> Result<V, HostInvokeError> + Send + 'static,
        success: impl FnOnce(V) -> T + Send + 'static,
        failure: impl FnOnce(V) -> E + Send + 'static,
    ) -> HostInvocation<T, E> {
        let slot = HostSlot::new(None);
        let reply = HostReply(Some(slot.clone()));
        let finish: HostFinish = Box::new(move |outcome| {
            let outcome = match outcome {
                Ok(outcome) => outcome,
                Err(refused) => return reply.put(Err(refused)),
            };
            // The conversion ends before the host is told, so no managed
            // value outlives the answer.
            let converted =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match outcome {
                    Ok(value) => HostOutcome::Success(success(value)),
                    Err(NativeExit::Failure(error)) => HostOutcome::Failure(failure(error.value)),
                    Err(NativeExit::Cancelled) => HostOutcome::Cancelled,
                    Err(NativeExit::Defect(causes)) => {
                        HostOutcome::Defect(HostDefect::from_causes(causes))
                    }
                }))
                .unwrap_or_else(|payload| HostOutcome::Defect(host_panic_defect(payload)));
            reply.put(Ok(converted));
        });
        let mut state = host_lock(&self.shared.state);
        if state.phase != HostPhase::Open {
            drop(state);
            return HostInvocation::refused(HostInvokeError::Closed);
        }
        let id = state.next;
        state.next += 1;
        state.messages.push_back(HostMessage::Invoke {
            id,
            start: Box::new(start),
            finish,
        });
        drop(state);
        self.shared.wake();
        HostInvocation {
            slot,
            canceller: HostCanceller {
                target: Some((self.shared.clone(), id)),
            },
        }
    }

    /// Refuses new invocations, cancels the running ones and waits for their
    /// cleanup. Every call reports the same result.
    pub fn close(&self) -> HostClose {
        let slot = {
            let mut state = host_lock(&self.shared.state);
            let slot = HostSlot::new(state.closed.clone());
            if state.closed.is_none() {
                state.closers.push(slot.clone());
            }
            slot
        };
        self.shared.begin_close();
        HostClose {
            slot,
            shared: self.shared.clone(),
        }
    }
}

impl Drop for HostRuntime {
    fn drop(&mut self) {
        self.shared.begin_close();
    }
}

thread_local! {
    static HOST_THREAD: Cell<bool> = const { Cell::new(false) };
}

// A Defect unwinds as a panic, and the runtime reports it as an outcome. The
// panic hook belongs to the host, so one filter is added once: it silences
// only the threads of host runtimes and passes every other panic on.
fn host_quiet_hook() {
    static INSTALLED: std::sync::Once = std::sync::Once::new();
    if std::thread::panicking() {
        return;
    }
    INSTALLED.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if !HOST_THREAD.try_with(Cell::get).unwrap_or(false) {
                previous(info);
            }
        }));
    });
}

fn host_panic_defect(payload: Box<dyn std::any::Any + Send>) -> HostDefect {
    match native_panic(payload) {
        NativeExit::Defect(causes) => HostDefect::from_causes(causes),
        NativeExit::Failure(_) | NativeExit::Cancelled => HostDefect::new("native host panic"),
    }
}

thread_local! {
    static HOST_ENDS: RefCell<Vec<Box<dyn FnOnce()>>> = const { RefCell::new(Vec::new()) };
}

/// Runs `end` on this runtime's thread once its invocations have ended, or
/// when it fails to start.
pub fn native_host_on_end(end: impl FnOnce() + 'static) {
    HOST_ENDS.with(|ends| ends.borrow_mut().push(Box::new(end)));
}

// The last one registered ends first. Every one runs, and the first failure is
// the primary cause (spec 15.63).
fn host_run_ends(mut result: Result<(), HostDefect>) -> Result<(), HostDefect> {
    while let Some(end) = HOST_ENDS.with(|ends| ends.borrow_mut().pop()) {
        let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(end));
        if let Err(defect) = ended.map_err(host_panic_defect) {
            match &mut result {
                Ok(()) => result = Err(defect),
                Err(first) => first.messages.extend(defect.messages),
            }
        }
    }
    result
}

// Closes the runtime even when its thread unwinds, so nobody waits forever.
struct HostEnd<'a>(&'a HostShared, Option<Result<(), HostDefect>>);

impl Drop for HostEnd<'_> {
    fn drop(&mut self) {
        // Invocations that never started are answered as they drop.
        let messages = {
            let mut state = host_lock(&self.0.state);
            state.phase = HostPhase::Closing;
            std::mem::take(&mut state.messages)
        };
        drop(messages);
        let result = self
            .1
            .take()
            .unwrap_or_else(|| Err(HostDefect::new("the runtime's thread ended unexpectedly")));
        // Nothing is left here unless the thread unwinds.
        self.0.finish_close(host_run_ends(result));
    }
}

fn native_host_run(
    shared: &HostShared,
    trace: bool,
    initialize: impl FnOnce(),
    started: &HostSlot<Result<(), HostDefect>>,
) {
    let mut end = HostEnd(shared, None);
    if trace {
        enable_cycle_collection();
    }
    let initialized = std::panic::catch_unwind(std::panic::AssertUnwindSafe(initialize))
        .map_err(host_panic_defect);
    if initialized.is_ok() {
        started.put(Ok(()));
        native_host_serve(shared);
    }
    // Global roots outlive every invocation. Only then can Ref cycles become
    // unreachable.
    let released = std::panic::catch_unwind(|| {
        clear_globals();
        clear_dictionaries();
        collect_cycles().expect("native root released its Ref borrows");
    })
    .map_err(host_panic_defect);
    let mut released = host_run_ends(released);
    // The ends let go of values too, such as the callbacks a host kept.
    let collected = std::panic::catch_unwind(|| {
        collect_cycles().expect("the ends of a runtime released their Ref borrows");
    });
    if let Err(defect) = collected.map_err(host_panic_defect) {
        match &mut released {
            Ok(()) => released = Err(defect),
            Err(first) => first.messages.extend(defect.messages),
        }
    }
    end.1 = Some(released.clone());
    drop(end);
    // Nobody can close a runtime that did not start, so the failures of its
    // cleanup follow the one that stopped it.
    if let Err(mut defect) = initialized {
        defect
            .messages
            .extend(released.err().into_iter().flat_map(|error| error.messages));
        started.put(Err(defect));
    }
}

// One turn of the scheduler per pass. The messages are read again right
// before the thread parks: one that arrives later leaves its unpark token,
// so `park` returns at once.
fn native_host_serve(shared: &HostShared) {
    let mut scheduler = NativeScheduler::default();
    // Every invocation of one runtime shares its Random state, as calls that
    // share one provider instance do.
    let random = NativeContext::default().random;
    let mut running = BTreeMap::<usize, (u64, HostFinish)>::new();
    let mut closing = false;
    loop {
        let (messages, phase) = {
            let mut state = host_lock(&shared.state);
            (std::mem::take(&mut state.messages), state.phase)
        };
        for message in messages {
            match message {
                HostMessage::Invoke { id, start, finish } => {
                    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(start)) {
                        Ok(Err(refused)) => finish(Err(refused)),
                        Ok(Ok(plan)) => {
                            let context = NativeContext {
                                random: random.clone(),
                                ..NativeContext::default()
                            };
                            let root = scheduler.spawn(context, plan).fiber().task;
                            running.insert(root, (id, finish));
                        }
                        Err(payload) => finish(Ok(Err(native_panic(payload)))),
                    }
                }
                HostMessage::Cancel(target) => {
                    if let Some(root) = running
                        .iter()
                        .find_map(|(root, (id, _))| (*id == target).then_some(*root))
                    {
                        scheduler.cancel(root);
                    }
                }
            }
        }
        if phase != HostPhase::Open {
            if !closing {
                closing = true;
                for root in running.keys() {
                    scheduler.cancel(*root);
                }
            }
            if running.is_empty() {
                return;
            }
        }
        if let Some((root, context, outcome)) = scheduler.tick(5_000) {
            if let Some((_, finish)) = running.remove(&root) {
                let outcome = native_host_release(&context, outcome);
                drop(context);
                finish(Ok(outcome));
            }
            continue;
        }
        if scheduler.idle() {
            let quiet = {
                let state = host_lock(&shared.state);
                state.messages.is_empty() && (state.phase == HostPhase::Open || closing)
            };
            if quiet {
                scheduler.park_until_ready(None);
            }
        }
    }
}

// Removes the temporary files an invocation made before the host sees its
// result, and reports a failure to do so first, as a program does.
fn native_host_release(context: &NativeContext, outcome: NativeOutcome) -> NativeOutcome {
    match catch_native(|| native_temporary_shutdown(context)) {
        Err(NativeExit::Defect(mut cleanup)) => {
            if let Err(NativeExit::Defect(original)) = outcome {
                cleanup.extend(original);
            }
            Err(NativeExit::Defect(cleanup))
        }
        Err(exit) => Err(exit),
        Ok(_) => outcome,
    }
}

/// Where a value stands in an argument. It becomes text only for an error, as
/// every level of a deep value has one.
pub struct HostPath<'a> {
    checks: &'a HostChecks,
    parent: Option<&'a HostPath<'a>>,
    step: HostStep<'a>,
}

/// Checks the arguments of one invocation. It goes on after the first error:
/// a value may only drop on this stack once its whole depth was seen to fit.
#[derive(Default)]
pub struct HostChecks(RefCell<Option<HostInvokeError>>);

impl HostChecks {
    pub fn argument(&self, name: &str, value: &impl HostValue) {
        value.check(&HostPath {
            checks: self,
            parent: None,
            step: HostStep::Name(name),
        });
    }

    /// The first error, once every argument was checked.
    pub fn finish(self) -> Result<(), HostInvokeError> {
        self.0.into_inner().map_or(Ok(()), Err)
    }
}

enum HostStep<'a> {
    Name(&'a str),
    Index(usize),
    Position(usize),
}

impl<'a> HostPath<'a> {
    fn then<'b>(&'b self, step: HostStep<'b>) -> HostPath<'b> {
        HostPath {
            checks: self.checks,
            parent: Some(self),
            step,
        }
    }
    fn refuse(&self, message: String) {
        self.checks
            .0
            .borrow_mut()
            .get_or_insert_with(|| HostInvokeError::InvalidArgument {
                path: self.to_string(),
                message,
            });
    }
    pub fn field<'b>(&'b self, name: &'b str) -> HostPath<'b> {
        self.then(HostStep::Name(name))
    }
    fn index(&self, index: usize) -> HostPath<'_> {
        self.then(HostStep::Index(index))
    }
    fn position(&self, position: usize) -> HostPath<'_> {
        self.then(HostStep::Position(position))
    }
}

impl std::fmt::Display for HostPath<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut steps = Vec::new();
        let mut next = Some(self);
        while let Some(path) = next {
            steps.push(&path.step);
            next = path.parent;
        }
        for (index, step) in steps.into_iter().rev().enumerate() {
            match step {
                HostStep::Name(name) if index == 0 => write!(formatter, "{name}")?,
                HostStep::Name(name) => write!(formatter, ".{name}")?,
                HostStep::Index(index) => write!(formatter, "[{index}]")?,
                HostStep::Position(position) => write!(formatter, ".{position}")?,
            }
        }
        Ok(())
    }
}

// Stops a conversion that nests too deeply. Dropping what is left of the
// value would need the stack that ran out, so that part leaks.
fn host_stack_guard<T>(value: T) -> T {
    if native_stack_low() {
        std::mem::forget(value);
        native_stack_exhausted(None);
    }
    value
}

/// A Rust type that a Seseragi value of the host boundary has (spec 7.16).
/// The conversions run on the runtime's thread.
pub trait HostValue: Send + 'static {
    /// Checks an argument before the invocation starts, all of it.
    fn check(&self, path: &HostPath);
    fn into_value(self) -> V;
    fn from_value(value: V) -> Self;
}

#[doc(hidden)]
pub fn host_type_mismatch(expected: &str) -> ! {
    panic!("host embedding: a result is not {expected}")
}

macro_rules! host_value {
    ($type:ty, $name:literal, $pattern:pat => $value:expr, $self:ident => $into:expr) => {
        impl HostValue for $type {
            fn check(&self, _: &HostPath) {
            }
            fn into_value($self) -> V {
                $into
            }
            fn from_value(value: V) -> Self {
                match value {
                    $pattern => $value,
                    _ => host_type_mismatch($name),
                }
            }
        }
    };
}
host_value!((), "Unit", V::Unit => (), self => V::Unit);
host_value!(bool, "Bool", V::Bool(value) => value, self => V::Bool(self));
host_value!(f64, "Float", V::Float(value) => value, self => V::Float(self));
host_value!(Vec<u8>, "Bytes", V::Bytes(bytes) => bytes.get().clone(),
    self => V::Bytes(Shared::new(self)));
host_value!(String, "String", value @ V::Text(_) => native_text(&value).to_owned(),
    self => V::text(&self));

impl HostValue for i64 {
    fn check(&self, path: &HostPath) {
        const LIMIT: i64 = 9_007_199_254_740_991;
        if !(-LIMIT..=LIMIT).contains(self) {
            path.refuse(format!("{self} is outside the range of Int"));
        }
    }
    fn into_value(self) -> V {
        V::Int(self)
    }
    fn from_value(value: V) -> Self {
        match value {
            V::Int(value) => value,
            _ => host_type_mismatch("Int"),
        }
    }
}

/// The failure of a function that cannot fail.
impl HostValue for std::convert::Infallible {
    fn check(&self, _: &HostPath) {
        match *self {}
    }
    fn into_value(self) -> V {
        match self {}
    }
    fn from_value(_: V) -> Self {
        host_type_mismatch("possible, because its type is Never")
    }
}

impl<T: HostValue> HostValue for Vec<T> {
    fn check(&self, path: &HostPath) {
        native_stack_guard(None);
        for (index, value) in self.iter().enumerate() {
            value.check(&path.index(index));
        }
    }
    fn into_value(self) -> V {
        V::Array(Shared::new(
            host_stack_guard(self)
                .into_iter()
                .map(HostValue::into_value)
                .collect(),
        ))
    }
    fn from_value(value: V) -> Self {
        native_stack_guard(None);
        match value {
            V::Array(values) => values
                .get()
                .iter()
                .map(|value| T::from_value(value.clone()))
                .collect(),
            _ => host_type_mismatch("an Array"),
        }
    }
}

host_value!(char, "Char", V::Char(value) => value, self => V::Char(self));

// A declared type that contains itself does so through a `Box` or a `Vec`, so
// these two stop a conversion that nests too deeply.
impl<T: HostValue> HostValue for Box<T> {
    fn check(&self, path: &HostPath) {
        native_stack_guard(None);
        T::check(self, path);
    }
    fn into_value(self) -> V {
        T::into_value(*host_stack_guard(self))
    }
    fn from_value(value: V) -> Self {
        native_stack_guard(None);
        Box::new(T::from_value(value))
    }
}

/// `Maybe`.
impl<T: HostValue> HostValue for Option<T> {
    fn check(&self, path: &HostPath) {
        if let Some(value) = self {
            value.check(path);
        }
    }
    fn into_value(self) -> V {
        match self {
            Some(value) => V::adt("std/prelude::Just", value.into_value()),
            None => V::adt("std/prelude::Nothing", V::Unit),
        }
    }
    fn from_value(value: V) -> Self {
        match host_variant(&value) {
            ("std/prelude::Just", value) => Some(T::from_value(value.clone())),
            ("std/prelude::Nothing", _) => None,
            _ => host_type_mismatch("a Maybe"),
        }
    }
}

/// `Either`, whose `Right` is the success.
impl<T: HostValue, E: HostValue> HostValue for Result<T, E> {
    fn check(&self, path: &HostPath) {
        match self {
            Ok(value) => value.check(path),
            Err(value) => value.check(path),
        }
    }
    fn into_value(self) -> V {
        match self {
            Ok(value) => V::adt("std/prelude::Right", value.into_value()),
            Err(value) => V::adt("std/prelude::Left", value.into_value()),
        }
    }
    fn from_value(value: V) -> Self {
        match host_variant(&value) {
            ("std/prelude::Right", value) => Ok(T::from_value(value.clone())),
            ("std/prelude::Left", value) => Err(E::from_value(value.clone())),
            _ => host_type_mismatch("an Either"),
        }
    }
}

macro_rules! host_tuple {
    ($count:literal: $($type:ident $index:tt),+) => {
        impl<$($type: HostValue),+> HostValue for ($($type,)+) {
            fn check(&self, path: &HostPath) {
                $(self.$index.check(&path.position($index));)+
            }
            fn into_value(self) -> V {
                V::Tuple(Shared::new(vec![$(self.$index.into_value()),+]))
            }
            fn from_value(value: V) -> Self {
                match value {
                    V::Tuple(values) if values.get().len() == $count => {
                        ($($type::from_value(values.get()[$index].clone()),)+)
                    }
                    _ => host_type_mismatch("a tuple of its length"),
                }
            }
        }
    };
}
host_tuple!(2: A 0, B 1);
host_tuple!(3: A 0, B 1, C 2);
host_tuple!(4: A 0, B 1, C 2, D 3);
host_tuple!(5: A 0, B 1, C 2, D 3, E 4);
host_tuple!(6: A 0, B 1, C 2, D 3, E 4, F 5);
host_tuple!(7: A 0, B 1, C 2, D 3, E 4, F 5, G 6);
host_tuple!(8: A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7);
host_tuple!(9: A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8);
host_tuple!(10: A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8, J 9);
host_tuple!(11: A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8, J 9, K 10);
host_tuple!(12: A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8, J 9, K 10, L 11);

// The generated conversions of a declared type use the following.

/// A record or struct. An optional field without a value is left out.
pub fn host_record<const N: usize>(fields: [Option<(&'static str, V)>; N]) -> V {
    let mut record = Fields::with_capacity(N);
    for (name, value) in fields.into_iter().flatten() {
        record.insert(name.into(), value);
    }
    V::Record(Shared::new(record))
}

pub fn host_fields(value: &V) -> &Fields {
    match value {
        V::Record(fields) => fields.get(),
        _ => host_type_mismatch("a record"),
    }
}

pub fn host_field<T: HostValue>(fields: &Fields, name: &str) -> T {
    host_optional_field(fields, name)
        .unwrap_or_else(|| host_type_mismatch(&format!("a record with the field {name}")))
}

pub fn host_optional_field<T: HostValue>(fields: &Fields, name: &str) -> Option<T> {
    fields.get(name).map(|value| T::from_value(value.clone()))
}

/// The constructor and payload of a value of an ADT or newtype.
pub fn host_variant(value: &V) -> (&'static str, &V) {
    match value {
        V::Adt(value) => {
            let (tag, payload) = value.get();
            (tag, payload)
        }
        _ => host_type_mismatch("a constructor"),
    }
}
