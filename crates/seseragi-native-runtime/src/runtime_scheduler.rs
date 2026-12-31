// The scheduler owns suspended machines. Managed values never cross a thread;
// continuations and scope finalizers remain collector roots while waiting.
#[derive(Clone, Copy)]
enum ConcurrentOperation {
    Fork,
    // Forks every plan of an Array in one turn, as TS starts a parallel
    // traversal's first Fibers synchronously. Not a source operation.
    ForkAll,
    Supervise,
    AwaitFiber,
    PollFiber,
    Join,
    Interrupt,
    Yield,
    MakeDeferred,
    AwaitDeferred,
    PollDeferred,
    CompleteDeferred,
    SucceedDeferred,
    FailDeferred,
    // Emitted only after the explicit finite native Clock binding is proved.
    ClockSleep,
    QueueBounded,
    QueueUnbounded,
    QueueOffer,
    QueueTake,
    QueueTryOffer,
    QueueTryTake,
    // Takes what the Fibers in the second capture send, as part of the
    // caller's own work: the wait is no checkpoint. Not a source operation.
    QueueTakeOwned,
    QueueSize,
    QueueClose,
    // Offers to a buffer that does not wait for space; see `offer_bounded`.
    QueueOfferBounded,
    // Whether such a buffer has no space for another value.
    QueueFull,
    SemaphoreMake,
    SemaphoreAcquire,
    SemaphoreRelease,
    SemaphoreAvailable,
    // Waits until every other runnable Fiber has blocked or yielded.
    Settle,
    // Waits on a Deferred that one of the caller's own Fibers completes, the
    // second capture, so the caller stays in its turn while they are in it.
    AwaitOwned,
    // Whether a Fiber ends in the turn another one ended in, or an earlier
    // one. Waits while the Fiber is still in that turn.
    EndsInTurn,
    // Whether the Queue in the first capture holds a value before the Fiber in
    // the second one leaves the turn in the third.
    ArrivesInTurn,
    // Enters the turn in the first capture, unless it is Unit, and returns the
    // turn the Fiber is in.
    Turn,
    // Removes a finished Fiber from the caller's scopes, so a long-lived
    // stream that forks a timer per value does not keep every one. Not a
    // source operation.
    Retire,
}
impl ConcurrentOperation {
    fn named(name: &str) -> Option<Self> {
        Some(match name {
            "std/effect::fork" => Self::Fork,
            "std/effect::await" => Self::AwaitFiber,
            "std/effect::poll" => Self::PollFiber,
            "std/effect::join" => Self::Join,
            "std/effect::interrupt" => Self::Interrupt,
            "std/effect::yieldNow" => Self::Yield,
            "std/deferred::make" => Self::MakeDeferred,
            "std/deferred::await" => Self::AwaitDeferred,
            "std/deferred::poll" => Self::PollDeferred,
            "std/deferred::complete" => Self::CompleteDeferred,
            "std/deferred::succeed" => Self::SucceedDeferred,
            "std/deferred::fail" => Self::FailDeferred,
            "std/queue::bounded" => Self::QueueBounded,
            "std/queue::unbounded" => Self::QueueUnbounded,
            "std/queue::offer" => Self::QueueOffer,
            "std/queue::take" => Self::QueueTake,
            "std/queue::tryOffer" => Self::QueueTryOffer,
            "std/queue::tryTake" => Self::QueueTryTake,
            "std/queue::size" => Self::QueueSize,
            "std/queue::close" => Self::QueueClose,
            "std/semaphore::make" => Self::SemaphoreMake,
            "std/semaphore::acquire" => Self::SemaphoreAcquire,
            "std/semaphore::release" => Self::SemaphoreRelease,
            "std/semaphore::available" => Self::SemaphoreAvailable,
            _ => return None,
        })
    }
}
pub struct NativeFiber {
    task: usize,
    outcome: RefCell<Option<NativeOutcome>>,
    // The turn the Fiber is in, or the one it ended in.
    turn: Cell<u64>,
}
impl NativeFiber {
    fn enter_turn(&self, turn: u64) {
        self.turn.set(self.turn.get().max(turn));
    }
}
#[derive(Default)]
pub struct NativeDeferred {
    result: RefCell<Option<Result<V, V>>>,
}
impl TraceValue for NativeFiber {
    fn edges(&self, visit: &mut dyn FnMut(&V)) -> Result<(), &'static str> {
        let outcome = self
            .outcome
            .try_borrow_mut()
            .map_err(|_| "borrowed native Fiber")?;
        match outcome.as_ref() {
            Some(Ok(value)) => visit(value),
            Some(Err(NativeExit::Failure(error))) => visit(&error.value),
            _ => {}
        }
        Ok(())
    }
    fn sever_reference(&self) -> Option<V> {
        match self.outcome.replace(None) {
            Some(Ok(value)) => Some(value),
            Some(Err(NativeExit::Failure(error))) => Some(error.value),
            _ => None,
        }
    }
}
impl TraceValue for NativeDeferred {
    fn edges(&self, visit: &mut dyn FnMut(&V)) -> Result<(), &'static str> {
        let result = self
            .result
            .try_borrow_mut()
            .map_err(|_| "borrowed native Deferred")?;
        if let Some(Ok(value) | Err(value)) = result.as_ref() {
            visit(value);
        }
        Ok(())
    }
    fn sever_reference(&self) -> Option<V> {
        self.result.replace(None).map(|result| match result {
            Ok(value) | Err(value) => value,
        })
    }
}
impl V {
    pub fn fiber(&self) -> &NativeFiber {
        let Self::Fiber(value) = self else {
            panic!("Rust ABI: expected Fiber")
        };
        value.get()
    }
    pub fn deferred(&self) -> &NativeDeferred {
        let Self::Deferred(value) = self else {
            panic!("Rust ABI: expected Deferred")
        };
        value.get()
    }
}
fn native_either(value: Result<V, V>) -> V {
    match value {
        Ok(value) => V::adt("std/prelude::Right", value),
        Err(value) => V::adt("std/prelude::Left", value),
    }
}
fn native_fiber_exit(outcome: NativeOutcome) -> NativeOutcome {
    match outcome {
        Ok(value) => Ok(V::adt("std/effect::FiberSucceeded", value)),
        Err(NativeExit::Failure(value)) => Ok(V::adt("std/effect::FiberFailed", value.value)),
        Err(NativeExit::Cancelled) => Ok(V::adt("std/effect::FiberCancelled", V::Unit)),
        Err(defect) => Err(defect),
    }
}
#[derive(Clone, Copy)]
enum FiberWait {
    Await,
    Join,
    // The turn the Fiber was in when it was interrupted.
    Interrupt(u64),
}
impl FiberWait {
    // The waiting task enters the turn the Fiber ended in. The turn of an
    // interrupted Fiber counts only when its cleanup passed a checkpoint.
    fn enter_turn(self, waiting: &V, ended: &V) {
        let turn = ended.fiber().turn.get();
        if !matches!(self, Self::Interrupt(interrupted_in) if turn == interrupted_in) {
            waiting.fiber().enter_turn(turn);
        }
    }

    fn outcome(self, result: NativeOutcome) -> NativeOutcome {
        match self {
            Self::Await => native_fiber_exit(result),
            Self::Join => result,
            Self::Interrupt(_) => match result {
                Err(NativeExit::Defect(errors)) => Err(NativeExit::Defect(errors)),
                _ => Ok(V::Unit),
            },
        }
    }
}
enum NativeWait {
    Fiber(V, FiberWait),
    Deferred(V),
    // A Queue or Semaphore keeps its own FIFO of waiting tasks. The ticket
    // tells this wait from an earlier, cancelled wait of the same task.
    Sync(V, u64),
    Settle,
    // A Deferred and the Fibers that complete it: an Array of Fibers, or of
    // references that hold one while it runs.
    Owned(V, V),
    // The Fiber, the turn to end in, and how often it was found still in it.
    // With a Queue, a value in it counts as the end.
    EndsInTurn(V, u64, usize, Option<V>),
}
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum WaitKey {
    Fiber(usize),
    Deferred(usize),
    Sync(usize),
    Settle,
    EndsInTurn,
}
impl NativeWait {
    fn key(&self) -> WaitKey {
        match self {
            Self::Fiber(value, _) => WaitKey::Fiber(value.fiber().task),
            Self::Deferred(value) | Self::Owned(value, _) => {
                WaitKey::Deferred(value.node_id().expect("Deferred node"))
            }
            Self::Sync(value, _) => WaitKey::Sync(value.node_id().expect("synchronization node")),
            Self::Settle => WaitKey::Settle,
            Self::EndsInTurn(..) => WaitKey::EndsInTurn,
        }
    }
    fn ready(&self) -> Option<NativeOutcome> {
        match self {
            Self::Fiber(value, mode) => value
                .fiber()
                .outcome
                .borrow()
                .clone()
                .map(|v| mode.outcome(v)),
            Self::Deferred(value) | Self::Owned(value, _) => value
                .deferred()
                .result
                .borrow()
                .clone()
                .map(|v| v.map_err(NativeExit::failure)),
            Self::Sync(..) | Self::Settle | Self::EndsInTurn(..) => None,
        }
    }
}
struct NativeTask {
    machine: NativeMachine,
    handle: V,
    waiting: Option<NativeWait>,
    file: Option<NativeFileTask>,
    stdin: Option<NativeStdinTask>,
    child: Option<NativeChildTask>,
    external: Option<NativeExternalRun>,
    http_server: Option<NativeHttpServerWait>,
    websocket: Option<NativeWebSocketWait>,
    timer: Option<NativeTimer>,
    // The deadline of a sleep on the test clock, and its place among sleeps.
    test_sleep: Option<(u128, u64)>,
    process_signal: Option<usize>,
    // The task reached a checkpoint, so it resumes in a new turn.
    checkpoint: bool,
    // The Fibers that send what the task takes from a Queue, while that wait
    // is no checkpoint.
    senders: Option<V>,
    // The task called `yieldNow` and has not resumed.
    yielding: bool,
}
impl NativeTask {
    // The task sleeps on the host clock or waits for a host operation.
    fn has_host_wait(&self) -> bool {
        self.timer.is_some() || self.has_polled_wait()
    }
    // The task waits for a host operation that the scheduler polls.
    fn has_polled_wait(&self) -> bool {
        self.file.is_some()
            || self.external.is_some()
            || self.http_server.is_some()
            || self.websocket.is_some()
            || self.stdin.is_some()
            || self.child.is_some()
            || self.process_signal.is_some()
    }
}
/// The longest time until the scheduler looks again at a host wait that wakes
/// nobody.
const NATIVE_HOST_POLL_LIMIT: std::time::Duration = std::time::Duration::from_millis(10);

// How long to rest before the next look at a host wait that has lasted for
// `waited`. A short wait then ends soon after its result is there, and a long
// one costs little.
fn native_host_poll_rest(waited: std::time::Duration) -> std::time::Duration {
    (waited / 8).clamp(
        std::time::Duration::from_micros(100),
        NATIVE_HOST_POLL_LIMIT,
    )
}

#[derive(Default)]
struct NativeScheduler {
    // Boxed, so a turn that takes a task out and puts it back moves only a
    // pointer.
    tasks: BTreeMap<usize, Box<NativeTask>>,
    // Every task with a host wait other than a sleep, and possibly tasks whose
    // wait has ended. The polls visit only these, in task order, so a turn
    // does not cost time for each Fiber that sleeps or is blocked on a Queue,
    // Semaphore, Deferred or Fiber.
    hosted: std::collections::BTreeSet<usize>,
    // The tasks that sleep on the host clock, by deadline and then by task.
    // A turn looks only at the first ones.
    sleepers: std::collections::BTreeSet<(std::time::Instant, usize)>,
    // The tasks that sleep on a test clock.
    test_sleepers: std::collections::BTreeSet<usize>,
    // A stdin or child wait began and no poll has seen it. Its input may be
    // here already, and nothing would wake the scheduler for it.
    unpolled: bool,
    // When the scheduler first rested since a stdin or child wait began or
    // ended.
    resting: Cell<Option<std::time::Instant>>,
    test_sleeps: u64,
    sync_tickets: u64,
    roots: BTreeMap<usize, Rc<RefCell<NativeProcess>>>,
    ready: std::collections::VecDeque<usize>,
    // Fibers that called `yieldNow`. Like the TS runtime, where a yield waits
    // for a later macrotask, they resume only after every other runnable Fiber
    // has reached a wait. A budget keeps a Fiber that never waits from
    // starving them.
    yielded: std::collections::VecDeque<usize>,
    yield_wait: usize,
    waiters: BTreeMap<WaitKey, Vec<usize>>,
    // Tasks waiting until every other runnable Fiber has blocked or yielded.
    // The yield budget also bounds this wait, so a Fiber that never waits
    // cannot keep them suspended.
    settling: Vec<usize>,
    settle_wait: usize,
    // The latest turn. Every Fiber that resumes from a checkpoint enters a new
    // one.
    turn: u64,
    // Tasks waiting to learn whether a Fiber ends in a turn.
    deciding: Vec<usize>,
    // A program WASM run has no host: no clock, file, process, stdin or
    // signal. Those turns end as Defects instead of starting a host task.
    hostless: bool,
    // Test roots that have not had a turn yet. On the TS target a test body
    // starts as soon as its case starts, before any timer can fire.
    unstarted: std::collections::BTreeSet<usize>,
}
// The Defect for a turn a hostless run cannot perform, or the turn itself.
fn native_hostless_turn(machine: &mut NativeMachine, turn: NativeTurn) -> NativeTurn {
    let message = match &turn {
        NativeTurn::ProcessSignalPull(_) => "program ABI: process signals are unavailable in WASM",
        NativeTurn::ChildProcess(..) => "program ABI: child processes are unavailable in WASM",
        NativeTurn::FileSystem(..)
        | NativeTurn::External(..)
        | NativeTurn::HttpServerWait(..)
        | NativeTurn::WebSocket(..)
        | NativeTurn::Stdin(..)
        | NativeTurn::Operation(ConcurrentOperation::ClockSleep, _) => {
            "program ABI: unadmitted host operation"
        }
        _ => return turn,
    };
    machine.resume(Err(NativeExit::defects(vec![message.into()])));
    NativeTurn::Runnable
}
// How many turns of other Fibers a yielded Fiber waits at most.
const NATIVE_YIELD_BUDGET: usize = 10_000;
thread_local! {
    // Handles retained across independent root executions cannot address a
    // later task through a recycled scheduler-local index.
    static NEXT_NATIVE_TASK: Cell<usize> = const { Cell::new(0) };
}
impl NativeScheduler {
    fn spawn(&mut self, context: NativeContext, plan: V) -> V {
        let id = NEXT_NATIVE_TASK.with(|next| {
            let id = next.get();
            next.set(id.checked_add(1).expect("native task identity exhausted"));
            id
        });
        // Fibers share their root's process; independent test roots do not.
        if !self
            .roots
            .values()
            .any(|process| Rc::ptr_eq(process, &context.process))
        {
            self.roots.insert(id, context.process.clone());
        }
        let handle = V::Fiber(Shared::new(NativeFiber {
            task: id,
            outcome: RefCell::new(None),
            turn: Cell::new(self.turn),
        }));
        self.tasks.insert(
            id,
            Box::new(NativeTask {
                machine: NativeMachine::new(context, plan),
                handle: handle.clone(),
                waiting: None,
                file: None,
                stdin: None,
                child: None,
                external: None,
                http_server: None,
                websocket: None,
                timer: None,
                test_sleep: None,
                process_signal: None,
                checkpoint: false,
                senders: None,
                yielding: false,
            }),
        );
        self.ready.push_back(id);
        handle
    }
    fn run(context: &mut NativeContext, plan: V) -> NativeOutcome {
        let mut scheduler = Self::default();
        let root = scheduler.spawn(std::mem::take(context), plan);
        let root_id = root.fiber().task;
        loop {
            if let Some((id, completed_context, outcome)) = scheduler.tick(5_000) {
                if id == root_id {
                    *context = completed_context;
                    debug_assert!(scheduler.tasks.is_empty(), "root scope awaits all children");
                    return outcome;
                }
            }
            if scheduler.idle() {
                scheduler.park_until_ready(None);
            }
        }
    }
    // No Fiber can take a turn until a wait, timer or host task completes.
    fn idle(&self) -> bool {
        self.ready.is_empty()
            && self.yielded.is_empty()
            && self.settling.is_empty()
            && self.deciding.is_empty()
            && self.next_test_sleeper().is_none()
    }
    fn next_runnable(&mut self) -> Option<usize> {
        if !self.yielded.is_empty() {
            if self.ready.is_empty() || self.yield_wait >= NATIVE_YIELD_BUDGET {
                self.yield_wait = 0;
                return self.yielded.pop_front();
            }
            self.yield_wait += 1;
        }
        self.ready.pop_front()
    }
    fn park_until_ready(&self, maximum: Option<std::time::Duration>) {
        for process in self.roots.values() {
            process.borrow().force_if_expired(true);
        }
        if self.unpolled {
            return;
        }
        let mut timeout = self.next_timer_wait();
        if self.roots.values().any(|process| process.borrow().active()) {
            timeout = Some(timeout.map_or(NATIVE_HOST_POLL_LIMIT, |timeout| {
                timeout.min(NATIVE_HOST_POLL_LIMIT)
            }));
        }
        if self.hosted_tasks().any(|(_, task)| {
            task.child.is_some()
                || task
                    .stdin
                    .as_ref()
                    .is_some_and(|stdin| !(stdin.cursor.borrow().hosted && native_wake_on_stdin()))
        }) {
            let now = std::time::Instant::now();
            let since = self.resting.get().unwrap_or(now);
            self.resting.set(Some(since));
            let rest = native_host_poll_rest(now - since);
            timeout = Some(timeout.map_or(rest, |timeout| timeout.min(rest)));
        }
        if let Some(maximum) = maximum {
            timeout = Some(timeout.unwrap_or(std::time::Duration::MAX).min(maximum));
        }
        if let Some(timeout) = timeout {
            std::thread::park_timeout(timeout);
        } else {
            std::thread::park();
        }
    }
    fn tick(&mut self, cleanup_ms: u64) -> Option<(usize, NativeContext, NativeOutcome)> {
        let processes = self
            .roots
            .iter()
            .map(|(root, process)| (*root, process.clone()))
            .collect::<Vec<_>>();
        for (root, process) in processes {
            let cancel = process.borrow_mut().poll();
            if cancel {
                self.cancel(root);
            }
        }
        let tasks = &self.tasks;
        self.hosted
            .retain(|id| tasks.get(id).is_some_and(|task| task.has_polled_wait()));
        self.poll_process_signals();
        self.poll_files();
        native_run_host_service();
        self.poll_external();
        self.poll_http_server();
        self.poll_websocket();
        for handler in native_ws_server_tasks_to_cancel() {
            self.cancel(handler);
        }
        for request in native_http_server_tasks_to_cancel() {
            self.cancel(request);
        }
        self.unpolled = false;
        self.poll_stdin();
        self.poll_children();
        self.poll_timers();
        self.resume_settled();
        self.resume_decided();
        self.wake_test_sleeper();
        let Some(id) = self.next_runnable() else {
            for process in self.roots.values() {
                process.borrow().force_if_expired(true);
            }
            return None;
        };
        let mut task = self.tasks.remove(&id).expect("runnable native task");
        if !self.unstarted.is_empty() {
            self.unstarted.remove(&id);
        }
        if std::mem::take(&mut task.checkpoint) {
            self.turn += 1;
            task.handle.fiber().enter_turn(self.turn);
            task.machine.context.complete_wait();
        }
        task.yielding = false;
        let process = task.machine.context.process.clone();
        let turn = task.machine.turn();
        let turn = if self.hostless {
            native_hostless_turn(&mut task.machine, turn)
        } else {
            turn
        };
        let yielded = matches!(&turn, NativeTurn::Operation(ConcurrentOperation::Yield, _));
        let asynchronous = matches!(
            &turn,
            NativeTurn::Runnable
                | NativeTurn::Checkpoint
                | NativeTurn::Operation(..)
                | NativeTurn::FileSystem(..)
                | NativeTurn::External(..)
                | NativeTurn::HttpServerWait(..)
                | NativeTurn::WebSocket(..)
                | NativeTurn::Stdin(..)
                | NativeTurn::ProcessSignalPull(..)
                | NativeTurn::ChildProcess(..)
        );
        match turn {
            NativeTurn::Runnable => self.ready.push_back(id),
            NativeTurn::Checkpoint => {
                task.checkpoint = true;
                self.ready.push_back(id);
            }
            NativeTurn::Operation(ConcurrentOperation::Settle, _) => {
                task.waiting = Some(NativeWait::Settle);
                self.settling.push(id);
            }
            NativeTurn::Operation(operation, captures) => {
                self.operation(id, &mut task, operation, captures)
            }
            NativeTurn::FileSystem(operation, captures) => {
                match NativeFileTask::start(operation, captures) {
                    Ok(file) => task.file = Some(file),
                    Err(exit) => {
                        task.machine.resume(Err(exit));
                        self.ready.push_back(id);
                    }
                }
            }
            NativeTurn::WebSocket(operation, captures) => {
                match NativeWebSocketWait::start(operation, captures) {
                    Ok(wait) => task.websocket = Some(wait),
                    Err(outcome) => {
                        task.machine.resume(outcome);
                        self.ready.push_back(id);
                    }
                }
            }
            NativeTurn::HttpServerWait(captures) => {
                task.http_server = Some(NativeHttpServerWait::new(&captures));
                if let Some(outcome) = self.http_server_ready(&mut task) {
                    task.http_server = None;
                    task.machine.resume(outcome);
                    self.ready.push_back(id);
                }
            }
            NativeTurn::External(start, captures) => {
                match NativeExternalRun::start(start, &captures) {
                    // A task can be ready as it starts, without a wake, so
                    // it is polled once before the scheduler may park.
                    Ok(mut external) => match external.poll() {
                        Some(outcome) => {
                            task.machine.resume(outcome);
                            self.ready.push_back(id);
                        }
                        None => task.external = Some(external),
                    },
                    Err(exit) => {
                        task.machine.resume(Err(exit));
                        self.ready.push_back(id);
                    }
                }
            }
            NativeTurn::ChildProcess(operation, captures) => {
                match NativeChildTask::start(operation, captures) {
                    Ok(child) => {
                        task.child = Some(child);
                        self.unpolled = true;
                        self.resting.set(None);
                    }
                    Err(exit) => {
                        task.machine.resume(Err(exit));
                        self.ready.push_back(id);
                    }
                }
            }
            NativeTurn::Stdin(operation, captures) => {
                match NativeStdinTask::start(
                    task.machine.context.stdin.clone(),
                    operation,
                    &captures[0],
                ) {
                    Ok(stdin) => {
                        task.stdin = Some(stdin);
                        self.unpolled = true;
                        self.resting.set(None);
                    }
                    Err(exit) => {
                        task.machine.resume(Err(exit));
                        self.ready.push_back(id);
                    }
                }
            }
            NativeTurn::ProcessSignalPull(subscription) => {
                if let Some(value) = process.borrow_mut().pull(subscription) {
                    task.machine.resume(Ok(value));
                    self.ready.push_back(id);
                } else {
                    task.process_signal = Some(subscription);
                }
            }
            NativeTurn::CloseScope(original, previous_mask) => {
                if task.machine.context.scopes.len() == 1 {
                    if let Some(environment) = &task.machine.context.test {
                        let mut environment = environment.borrow_mut();
                        if environment.root == id && environment.cleanup.is_none() {
                            let cancelling = matches!(original, Err(NativeExit::Defect(_)));
                            let reason = if cancelling {
                                "after defect"
                            } else {
                                "during cleanup"
                            };
                            environment.cleanup = Some((
                                std::time::Instant::now()
                                    + native_test_cleanup_delay(cleanup_ms, cancelling),
                                reason,
                            ));
                        }
                    }
                }
                let scope = task
                    .machine
                    .context
                    .scopes
                    .last_mut()
                    .expect("closing scope");
                // Completed children have already left their scope; their
                // stored failure is observed only through await/join.
                scope.finalizers.retain(|plan| {
                    let (instruction, captures) = plan.plan();
                    !matches!(
                        instruction,
                        Instruction::Concurrent(ConcurrentOperation::Supervise)
                    ) || captures[0].fiber().outcome.borrow().is_none()
                });
                // Every child ends before the scope releases what it owns, no
                // matter which was registered first. Finalizers are taken
                // from the end, and each group keeps its own order.
                let (children, resources): (Vec<_>, Vec<_>) = std::mem::take(&mut scope.finalizers)
                    .into_iter()
                    .partition(native_is_supervision);
                scope.finalizers = resources;
                scope.finalizers.extend(children);
                let children = &task
                    .machine
                    .context
                    .scopes
                    .last()
                    .expect("closing scope")
                    .children;
                for child in children {
                    self.cancel(child.fiber().task);
                }
                task.machine.state = Some(task.machine.context.cleanup(
                    &mut task.machine.stack,
                    original,
                    Vec::new(),
                    previous_mask,
                ));
                self.ready.push_back(id);
            }
            NativeTurn::Complete(outcome) => {
                let outcome = if native_http_server_task_ended(id, &outcome) {
                    Ok(V::Unit)
                } else {
                    outcome
                };
                native_ws_server_task_ended(id, &outcome);
                task.handle.fiber().outcome.replace(Some(outcome.clone()));
                self.wake(WaitKey::Fiber(id));
                self.roots.remove(&id);
                return Some((id, task.machine.context, outcome));
            }
        }
        let suspended = yielded || task.waiting.is_some() || task.has_host_wait();
        // Waiting for a Fiber is no checkpoint of its own: the waiting task
        // enters the turn that Fiber ended in.
        if yielded
            || task.has_host_wait()
            || matches!(task.waiting, Some(NativeWait::Deferred(_)))
            || matches!(task.waiting, Some(NativeWait::Sync(..))) && task.senders.is_none()
        {
            task.checkpoint = true;
        }
        task.yielding = yielded;
        // A wait of the scheduler itself is no checkpoint of the program.
        let observes = (suspended || task.test_sleep.is_some())
            && !matches!(
                task.waiting,
                Some(NativeWait::Settle | NativeWait::EndsInTurn(..))
            );
        if observes {
            task.machine.context.reach_checkpoint();
        }
        let cancelled = observes && task.machine.context.check_cancelled().is_err();
        self.restore(id, task);
        if cancelled {
            self.cancel(id);
        }
        if asynchronous {
            process.borrow().force_if_expired(suspended);
        }
        None
    }
    // The next turn is one the TS target runs as a microtask, so no timer
    // can fire before it. A Fiber resuming from `yieldNow` is a macrotask
    // there, and a due timer may fire before it.
    fn spawn_test(&mut self, context: NativeContext, plan: V) -> usize {
        let root = self.spawn(context, plan).fiber().task;
        self.unstarted.insert(root);
        root
    }
    fn started(&self, root: usize) -> bool {
        !self.unstarted.contains(&root)
    }
    fn microtask_pending(&self) -> bool {
        // A decision between Fibers takes only microtasks on TS.
        !self.deciding.is_empty()
            || !self.ready.is_empty()
                && (self.yielded.is_empty() || self.yield_wait < NATIVE_YIELD_BUDGET)
    }
    fn discard_test(&mut self, environment: &Rc<RefCell<NativeTestEnvironment>>) {
        let removed = self
            .tasks
            .iter()
            .filter_map(|(id, task)| {
                task.machine
                    .context
                    .test
                    .as_ref()
                    .is_some_and(|test| Rc::ptr_eq(test, environment))
                    .then_some(*id)
            })
            .collect::<std::collections::BTreeSet<_>>();
        self.hosted.retain(|id| !removed.contains(id));
        self.sleepers.retain(|(_, id)| !removed.contains(id));
        self.test_sleepers.retain(|id| !removed.contains(id));
        self.deciding.retain(|id| !removed.contains(id));
        // A parent of the case may wait for its child, and both go away here.
        self.waiters.retain(|_, waiters| {
            waiters.retain(|id| !removed.contains(id));
            !waiters.is_empty()
        });
        for id in &removed {
            let task = self.tasks.remove(id).unwrap();
            task.handle
                .fiber()
                .outcome
                .replace(Some(Err(NativeExit::Cancelled)));
            self.wake(WaitKey::Fiber(*id));
        }
        self.ready.retain(|id| !removed.contains(id));
        self.yielded.retain(|id| !removed.contains(id));
        self.roots.retain(|id, _| !removed.contains(id));
    }
    fn cancel(&mut self, id: usize) {
        let Some(task) = self.tasks.get_mut(&id) else {
            return;
        };
        task.machine.context.cancelled = true;
        if task.machine.context.masked {
            return;
        }
        // Its wait completed before the cancellation came, so it goes on to
        // the next checkpoint.
        let runnable = !task.yielding && !task.has_host_wait() && task.test_sleep.is_none();
        if runnable && task.waiting.is_none() && task.checkpoint {
            task.machine.context.complete_wait();
            return;
        }
        // The cancellation ends the wait, so the task stays in its turn.
        task.checkpoint = false;
        task.senders = None;
        if task.yielding {
            task.yielding = false;
            task.machine.resume(Err(NativeExit::Cancelled));
            self.yielded.retain(|queued| *queued != id);
            self.ready.push_back(id);
        }
        if let Some(timer) = task.timer.take() {
            self.sleepers.remove(&(timer.deadline, id));
            task.machine.resume(Err(NativeExit::Cancelled));
            self.ready.push_back(id);
        }
        if task.test_sleep.take().is_some() {
            self.test_sleepers.remove(&id);
            task.machine.resume(Err(NativeExit::Cancelled));
            self.ready.push_back(id);
        }
        if task.stdin.take().is_some() {
            task.machine.resume(Err(NativeExit::Cancelled));
            self.ready.push_back(id);
        }
        if task.process_signal.take().is_some() {
            task.machine.resume(Err(NativeExit::Cancelled));
            self.ready.push_back(id);
        }
        if let Some(child) = &mut task.child {
            child.cancelled = true;
        }
        if let Some(external) = &mut task.external {
            // The task returns its outcome once the work it started settled.
            // Cancellation can settle it at once, without a wake, so it is
            // polled before the scheduler may park.
            external.cancel();
            if let Some(outcome) = external.poll() {
                task.external = None;
                task.machine.resume(outcome);
                self.ready.push_back(id);
            }
        }
        if task.http_server.take().is_some() {
            task.machine.resume(Err(NativeExit::Cancelled));
            self.ready.push_back(id);
        }
        if let Some(wait) = task.websocket.take() {
            wait.cancel();
            task.machine.resume(Err(NativeExit::Cancelled));
            self.ready.push_back(id);
        }
        if let Some(file) = &task.file {
            // A blocking OS call has no invented abort. Observe it and join
            // its worker after close, before running language finalizers.
            file.cancel();
        }
        if let Some(wait) = task.waiting.take() {
            if let Some(waiters) = self.waiters.get_mut(&wait.key()) {
                waiters.retain(|other| *other != id);
                if waiters.is_empty() {
                    self.waiters.remove(&wait.key());
                }
            }
            task.machine.resume(Err(NativeExit::Cancelled));
            self.ready.push_back(id);
            if let NativeWait::Sync(value, _) = wait {
                self.detach_sync(&value);
            } else if matches!(wait, NativeWait::Settle) {
                self.settling.retain(|other| *other != id);
            } else if matches!(wait, NativeWait::EndsInTurn(..)) {
                self.deciding.retain(|other| *other != id);
            }
        }
    }
    // Puts back a task taken out for a turn and notes a host wait it started.
    fn restore(&mut self, id: usize, task: Box<NativeTask>) {
        if let Some(timer) = &task.timer {
            self.sleepers.insert((timer.deadline, id));
        }
        if task.has_polled_wait() {
            self.hosted.insert(id);
        }
        self.tasks.insert(id, task);
    }
    // The tasks with a host wait other than a sleep, in task order.
    fn hosted_tasks(&self) -> impl Iterator<Item = (usize, &NativeTask)> {
        self.hosted
            .iter()
            .filter_map(|id| self.tasks.get(id).map(|task| (*id, &**task)))
    }
    // The tasks that sleep on the host clock or wait for a host operation.
    fn host_waits(&self) -> impl Iterator<Item = &NativeTask> {
        self.sleepers
            .iter()
            .filter_map(|(_, id)| self.tasks.get(id).map(|task| &**task))
            .chain(self.hosted_tasks().map(|(_, task)| task))
            .filter(|task| task.has_host_wait())
    }
    fn poll_websocket(&mut self) {
        // A WebSocket delivers what it received only once no Fiber can run,
        // as a host socket delivers events between event loop turns.
        if self.ready.is_empty() {
            native_ws_deliver_all();
        }
        let accepting: Vec<usize> = self
            .hosted_tasks()
            .filter(|(_, task)| {
                task.websocket
                    .as_ref()
                    .is_some_and(|wait| wait.accept_target().is_some())
            })
            .map(|(id, _)| id)
            .collect();
        for id in accepting {
            let mut task = self.tasks.remove(&id).expect("waiting native task");
            if let Some(outcome) = self.websocket_accept(&mut task) {
                task.websocket = None;
                task.machine.resume(outcome);
                self.ready.push_back(id);
            }
            self.restore(id, task);
        }
        for id in &self.hosted {
            let Some(task) = self.tasks.get_mut(id) else {
                continue;
            };
            if let Some(outcome) = task.websocket.as_mut().and_then(NativeWebSocketWait::poll) {
                task.websocket = None;
                task.machine.resume(outcome);
                self.ready.push_back(*id);
            }
        }
    }
    // A dispatcher takes the next connection by starting its handler Fiber,
    // in the same turn, so no connection is taken without a handler.
    fn websocket_accept(&mut self, task: &mut NativeTask) -> Option<NativeOutcome> {
        let (server, handler) = task.websocket.as_ref()?.accept_target()?;
        let Some(accepted) = native_ws_server_take(server)? else {
            return Some(Ok(V::Bool(false)));
        };
        // A handler belongs to the server, not to the dispatcher's scope:
        // closing the server waits for it, as on TS.
        let (connection, handler_record) = native_ws_server_accepted(accepted);
        let child = self.spawn(
            NativeContext {
                gc_every: task.machine.context.gc_every,
                stdin: task.machine.context.stdin.clone(),
                random: task.machine.context.random.clone(),
                test: task.machine.context.test.clone(),
                temporaries: task.machine.context.temporaries.clone(),
                process: task.machine.context.process.clone(),
                environment: task.machine.context.environment.clone(),
                ..NativeContext::default()
            },
            native_ws_server_handler_plan(handler, connection.clone()),
        );
        native_ws_server_attach(server, handler_record, child.fiber().task);
        Some(Ok(V::Bool(true)))
    }
    fn poll_http_server(&mut self) {
        let waiting: Vec<usize> = self
            .hosted_tasks()
            .filter(|(_, task)| task.http_server.is_some())
            .map(|(id, _)| id)
            .collect();
        for id in waiting {
            let mut task = self.tasks.remove(&id).expect("waiting native task");
            if let Some(outcome) = self.http_server_ready(&mut task) {
                task.http_server = None;
                task.machine.resume(outcome);
                self.ready.push_back(id);
            }
            self.restore(id, task);
        }
    }
    // A dispatcher takes the next request by starting its Fiber, in the same
    // turn, so no request is taken without a Fiber to answer it.
    fn http_server_ready(&mut self, task: &mut NativeTask) -> Option<NativeOutcome> {
        match task.http_server.as_ref()? {
            NativeHttpServerWait::Accept(server, handler) => {
                let handler = handler.clone();
                match native_http_server_take(*server)? {
                    NativeHttpServerTaken::Closed => Some(Ok(V::Bool(false))),
                    NativeHttpServerTaken::Request(rid, request) => {
                        // Requests that ended have left the dispatcher's scope.
                        let scope = task
                            .machine
                            .context
                            .scopes
                            .last_mut()
                            .expect("dispatcher scope");
                        scope
                            .children
                            .retain(|child| child.fiber().outcome.borrow().is_none());
                        scope.finalizers.retain(|plan| {
                            let (instruction, captures) = plan.plan();
                            !matches!(
                                instruction,
                                Instruction::Concurrent(ConcurrentOperation::Supervise)
                            ) || captures[0].fiber().outcome.borrow().is_none()
                        });
                        let child = self.fork_child(
                            task,
                            native_http_server_request_plan(rid, request, handler),
                        );
                        native_http_server_attach(rid, child.fiber().task);
                        Some(Ok(V::Bool(true)))
                    }
                }
            }
            NativeHttpServerWait::Acknowledge(rid) => native_http_server_acknowledged(*rid),
            NativeHttpServerWait::Drained(server) => {
                native_http_server_drained(*server).then_some(Ok(V::Unit))
            }
            NativeHttpServerWait::Claimed(server) => {
                native_http_server_claimed(*server).then_some(Ok(V::Unit))
            }
        }
    }
    fn poll_external(&mut self) {
        for id in &self.hosted {
            let Some(task) = self.tasks.get_mut(id) else {
                continue;
            };
            let Some(external) = &mut task.external else {
                continue;
            };
            if let Some(outcome) = external.poll() {
                task.external = None;
                task.machine.resume(outcome);
                self.ready.push_back(*id);
            }
        }
    }
    fn poll_files(&mut self) {
        for id in &self.hosted {
            let Some(task) = self.tasks.get_mut(id) else {
                continue;
            };
            let Some(file) = &mut task.file else {
                continue;
            };
            if let Some((outcome, notes)) = file.poll() {
                for note in notes {
                    eprintln!("native filesystem: {note}");
                }
                task.file = None;
                task.machine.resume(outcome);
                self.ready.push_back(*id);
            }
        }
    }
    fn poll_children(&mut self) {
        for id in &self.hosted {
            let Some(task) = self.tasks.get_mut(id) else {
                continue;
            };
            if let Some(outcome) = task.child.as_mut().and_then(NativeChildTask::poll) {
                task.child = None;
                task.machine.resume(outcome);
                self.resting.set(None);
                self.ready.push_back(*id);
            }
        }
    }
    fn poll_stdin(&mut self) {
        for id in &self.hosted {
            let Some(task) = self.tasks.get_mut(id) else {
                continue;
            };
            if let Some(outcome) = task.stdin.as_mut().and_then(NativeStdinTask::poll) {
                task.stdin = None;
                task.machine.resume(outcome);
                self.resting.set(None);
                self.ready.push_back(*id);
            }
        }
    }
    fn poll_process_signals(&mut self) {
        for id in &self.hosted {
            let Some(task) = self.tasks.get_mut(id) else {
                continue;
            };
            let Some(subscription) = task.process_signal else {
                continue;
            };
            let value = task.machine.context.process.borrow_mut().pull(subscription);
            if let Some(value) = value {
                task.process_signal = None;
                task.machine.resume(Ok(value));
                self.ready.push_back(*id);
            }
        }
    }
    // Settled tasks resume ahead of every Fiber that only yielded, as a
    // TypeScript continuation runs before a `yieldNow` timer.
    fn resume_settled(&mut self) {
        if self.settling.is_empty() {
            return;
        }
        if !self.ready.is_empty() && self.settle_wait < NATIVE_YIELD_BUDGET {
            self.settle_wait += 1;
            return;
        }
        self.settle_wait = 0;
        for id in std::mem::take(&mut self.settling).into_iter().rev() {
            if let Some(task) = self.tasks.get_mut(&id) {
                if matches!(task.waiting, Some(NativeWait::Settle)) {
                    task.waiting = None;
                    task.machine.resume(Ok(V::Unit));
                    self.ready.push_front(id);
                }
            }
        }
    }
    // Answers the tasks that ask whether a Fiber ends in a turn, once it
    // ended, reached a checkpoint or used up the budget, which keeps a Fiber
    // that never waits from suspending them.
    fn resume_decided(&mut self) {
        if self.deciding.is_empty() {
            return;
        }
        let mut waiting = Vec::new();
        for id in std::mem::take(&mut self.deciding) {
            let Some(task) = self.tasks.get(&id) else {
                continue;
            };
            let Some(NativeWait::EndsInTurn(fiber, limit, waited, queue)) = &task.waiting else {
                continue;
            };
            let within = fiber.fiber().turn.get() <= *limit;
            let ended = fiber.fiber().outcome.borrow().is_some()
                || queue
                    .as_ref()
                    .is_some_and(|queue| !queue.queue().buffer.borrow().is_empty());
            let wait = !ended
                && within
                && *waited < NATIVE_YIELD_BUDGET
                && self.in_turn(fiber.fiber().task);
            let task = self.tasks.get_mut(&id).expect("deciding native task");
            if wait {
                if let Some(NativeWait::EndsInTurn(_, _, waited, _)) = &mut task.waiting {
                    *waited += 1;
                }
                waiting.push(id);
            } else {
                task.waiting = None;
                task.machine.resume(Ok(V::Bool(ended && within)));
                self.ready.push_front(id);
            }
        }
        self.deciding = waiting;
    }
    // Whether a task can go on without passing a checkpoint. One that waits
    // for Fibers can while one of them can.
    fn in_turn(&self, id: usize) -> bool {
        let Some(task) = self.tasks.get(&id) else {
            return false;
        };
        if task.checkpoint || task.has_host_wait() {
            return false;
        }
        match &task.waiting {
            None | Some(NativeWait::Settle | NativeWait::EndsInTurn(..)) => true,
            Some(NativeWait::Sync(..)) => match &task.senders {
                Some(V::Array(fibers)) => fibers
                    .get()
                    .iter()
                    .any(|fiber| self.in_turn(fiber.fiber().task)),
                _ => false,
            },
            Some(NativeWait::Deferred(_)) => false,
            Some(NativeWait::Fiber(fiber, _)) => self.in_turn(fiber.fiber().task),
            Some(NativeWait::Owned(_, fibers)) => {
                let V::Array(fibers) = fibers else {
                    panic!("Rust ABI: owned Fibers")
                };
                fibers.get().iter().any(|slot| match slot {
                    V::Fiber(fiber) => self.in_turn(fiber.get().task),
                    slot => matches!(
                        slot.read_reference(),
                        V::Fiber(fiber) if self.in_turn(fiber.get().task)
                    ),
                })
            }
        }
    }
    fn wait(&mut self, id: usize, task: &mut NativeTask, wait: NativeWait) {
        if let Some(result) = wait.ready() {
            if let NativeWait::Fiber(fiber, mode) = &wait {
                mode.enter_turn(&task.handle, fiber);
            }
            task.machine.resume(result);
            self.ready.push_back(id);
        } else {
            self.waiters.entry(wait.key()).or_default().push(id);
            task.waiting = Some(wait);
        }
    }
    fn wake(&mut self, key: WaitKey) {
        for id in self.waiters.remove(&key).unwrap_or_default() {
            let task = self.tasks.get_mut(&id).expect("registered native waiter");
            let wait = task.waiting.take().expect("suspended native waiter");
            if let NativeWait::Fiber(fiber, mode) = &wait {
                mode.enter_turn(&task.handle, fiber);
            }
            task.machine.context.complete_wait();
            task.machine
                .resume(wait.ready().expect("completed native wait"));
            self.ready.push_back(id);
        }
    }
    // Starts `plan` as a Fiber owned by the current scope of `task`.
    fn fork_child(&mut self, task: &mut NativeTask, plan: V) -> V {
        let child = self.spawn(
            NativeContext {
                gc_every: task.machine.context.gc_every,
                stdin: task.machine.context.stdin.clone(),
                random: task.machine.context.random.clone(),
                test: task.machine.context.test.clone(),
                temporaries: task.machine.context.temporaries.clone(),
                process: task.machine.context.process.clone(),
                environment: task.machine.context.environment.clone(),
                // A Fiber that starts runs to its first checkpoint.
                resumed: true,
                ..NativeContext::default()
            },
            plan,
        );
        // A Fiber starts in the turn of the one that starts it.
        let turn = task.handle.fiber().turn.get();
        child.fiber().turn.set(turn);
        let scope = task
            .machine
            .context
            .scopes
            .last_mut()
            .expect("owning Fiber scope");
        scope.forget_finished_children();
        scope.children.push(child.clone());
        scope.finalizers.push(V::effect(
            Instruction::Concurrent(ConcurrentOperation::Supervise),
            vec![child.clone()],
        ));
        child
    }
    fn operation(
        &mut self,
        id: usize,
        task: &mut NativeTask,
        operation: ConcurrentOperation,
        c: Vec<V>,
    ) {
        let result = match operation {
            ConcurrentOperation::QueueBounded
            | ConcurrentOperation::QueueUnbounded
            | ConcurrentOperation::QueueOffer
            | ConcurrentOperation::QueueTake
            | ConcurrentOperation::QueueTryOffer
            | ConcurrentOperation::QueueTryTake
            | ConcurrentOperation::QueueTakeOwned
            | ConcurrentOperation::QueueSize
            | ConcurrentOperation::QueueClose
            | ConcurrentOperation::QueueOfferBounded
            | ConcurrentOperation::QueueFull
            | ConcurrentOperation::SemaphoreMake
            | ConcurrentOperation::SemaphoreAcquire
            | ConcurrentOperation::SemaphoreRelease
            | ConcurrentOperation::SemaphoreAvailable
            | ConcurrentOperation::Settle => match self.sync_operation(id, task, operation, &c) {
                Some(result) => result,
                None => return,
            },
            ConcurrentOperation::ClockSleep => {
                if let Some(environment) = &task.machine.context.test {
                    let duration =
                        native_duration_nanoseconds(&c[0]).expect("canonical test Duration");
                    let deadline = environment.borrow().instant + u128::from(duration);
                    self.test_sleeps += 1;
                    task.test_sleep = Some((deadline, self.test_sleeps));
                    self.test_sleepers.insert(id);
                    return;
                }

                match NativeTimer::start(&c[0]) {
                    Ok(timer) => task.timer = Some(timer),
                    Err(exit) => {
                        task.machine.resume(Err(exit));
                        self.ready.push_back(id);
                    }
                }
                return;
            }
            ConcurrentOperation::Fork => Ok(self.fork_child(task, c[0].clone())),
            ConcurrentOperation::Retire => {
                let retired = c[0].fiber().task;
                for scope in &mut task.machine.context.scopes {
                    scope.children.retain(
                        |child| !matches!(child, V::Fiber(fiber) if fiber.get().task == retired),
                    );
                    scope
                        .finalizers
                        .retain(|finalizer| !native_supervises(finalizer, retired));
                }
                Ok(V::Unit)
            }
            ConcurrentOperation::ForkAll => {
                let V::Array(plans) = &c[0] else {
                    panic!("Rust ABI: ForkAll requires an Array")
                };
                let children = plans
                    .get()
                    .iter()
                    .map(|plan| self.fork_child(task, plan.clone()))
                    .collect();
                Ok(V::Array(Shared::new(children)))
            }
            ConcurrentOperation::AwaitFiber
            | ConcurrentOperation::Join
            | ConcurrentOperation::Interrupt
            | ConcurrentOperation::Supervise => {
                let mode = match operation {
                    ConcurrentOperation::AwaitFiber => FiberWait::Await,
                    ConcurrentOperation::Join => FiberWait::Join,
                    _ => {
                        if c[0].fiber().task == id && !task.machine.context.masked {
                            task.machine.context.cancelled = true;
                            task.machine.resume(Err(NativeExit::Cancelled));
                            self.ready.push_back(id);
                            return;
                        }
                        let turn = c[0].fiber().turn.get();
                        self.cancel(c[0].fiber().task);
                        FiberWait::Interrupt(turn)
                    }
                };
                self.wait(id, task, NativeWait::Fiber(c[0].clone(), mode));
                return;
            }
            ConcurrentOperation::PollFiber => {
                let exit = c[0]
                    .fiber()
                    .outcome
                    .borrow()
                    .clone()
                    .and_then(|v| native_fiber_exit(v).ok());
                Ok(native_maybe(exit))
            }
            ConcurrentOperation::Yield => {
                task.machine.resume(Ok(V::Unit));
                self.yielded.push_back(id);
                return;
            }
            ConcurrentOperation::MakeDeferred => {
                Ok(V::Deferred(Shared::new(NativeDeferred::default())))
            }
            ConcurrentOperation::AwaitDeferred => {
                self.wait(id, task, NativeWait::Deferred(c[0].clone()));
                return;
            }
            ConcurrentOperation::AwaitOwned => {
                self.wait(id, task, NativeWait::Owned(c[0].clone(), c[1].clone()));
                return;
            }
            ConcurrentOperation::EndsInTurn => {
                let limit = c[1].fiber().turn.get();
                task.waiting = Some(NativeWait::EndsInTurn(c[0].clone(), limit, 0, None));
                self.deciding.push(id);
                return;
            }
            ConcurrentOperation::ArrivesInTurn => {
                let V::Int(limit) = c[2] else {
                    panic!("Rust ABI: turn")
                };
                let queue = Some(c[0].clone());
                task.waiting = Some(NativeWait::EndsInTurn(c[1].clone(), limit as u64, 0, queue));
                self.deciding.push(id);
                return;
            }
            ConcurrentOperation::Turn => {
                let fiber = task.handle.fiber();
                if let V::Int(turn) = c[0] {
                    fiber.enter_turn(turn as u64);
                }
                Ok(V::Int(fiber.turn.get() as i64))
            }
            ConcurrentOperation::PollDeferred => Ok(native_maybe(
                c[0].deferred().result.borrow().clone().map(native_either),
            )),
            ConcurrentOperation::CompleteDeferred
            | ConcurrentOperation::SucceedDeferred
            | ConcurrentOperation::FailDeferred => {
                let result = match operation {
                    ConcurrentOperation::SucceedDeferred => Ok(c[0].clone()),
                    ConcurrentOperation::FailDeferred => Err(c[0].clone()),
                    _ => {
                        if c[0].tagged("std/prelude::Right") {
                            Ok(c[0].payload())
                        } else if c[0].tagged("std/prelude::Left") {
                            Err(c[0].payload())
                        } else {
                            panic!("Rust ABI: expected Either")
                        }
                    }
                };
                let first = {
                    let mut slot = c[1].deferred().result.borrow_mut();
                    if slot.is_some() {
                        false
                    } else {
                        *slot = Some(result);
                        true
                    }
                };
                if first {
                    self.wake(WaitKey::Deferred(c[1].node_id().expect("Deferred node")));
                }
                Ok(V::Bool(first))
            }
        };
        task.machine.resume(result);
        self.ready.push_back(id);
    }
}

#[cfg(test)]
mod scheduler_tests {
    use super::*;
    #[test]
    fn a_test_root_counts_as_started_only_after_its_first_turn() {
        enable_cycle_collection();
        let mut scheduler = NativeScheduler::default();
        let root = scheduler.spawn_test(
            NativeContext::default(),
            native_operation("effect.succeed", vec![V::Unit]),
        );
        assert!(!scheduler.started(root));
        let finished = scheduler.tick(0);
        assert!(scheduler.started(root));
        let finished = finished
            .or_else(|| (0..8).find_map(|_| scheduler.tick(0)))
            .expect("finished test root");
        assert_eq!(finished.0, root);
        assert!(finished.2.is_ok());
    }
    #[test]
    fn a_timer_may_fire_only_when_no_microtask_is_pending() {
        let mut scheduler = NativeScheduler::default();
        assert!(!scheduler.microtask_pending());
        scheduler.ready.push_back(1);
        assert!(scheduler.microtask_pending());
        // A yielded Fiber waits while others run, until its budget runs out.
        scheduler.yielded.push_back(2);
        scheduler.yield_wait = NATIVE_YIELD_BUDGET - 1;
        assert!(scheduler.microtask_pending());
        scheduler.yield_wait = NATIVE_YIELD_BUDGET;
        assert!(!scheduler.microtask_pending());
        scheduler.ready.clear();
        scheduler.yield_wait = 0;
        assert!(!scheduler.microtask_pending());
    }
    #[test]
    fn tick_resumes_signal_waiters_in_their_own_root_process() {
        let _access = native_process_signal_host::TEST_ACCESS.lock().unwrap();
        enable_cycle_collection();
        let mut scheduler = NativeScheduler::default();
        let mut roots = Vec::new();
        for _ in 0..2 {
            let context = NativeContext::default();
            let process = context.process.clone();
            process.borrow_mut().cursors.insert(
                0,
                NativeProcessSignalCursor {
                    handlers: vec![],
                    queue: Default::default(),
                },
            );
            let handle = scheduler.spawn(
                context,
                V::effect(Instruction::ProcessSignalPull, vec![V::Int(0)]),
            );
            roots.push((handle, process));
        }
        for _ in 0..64 {
            if scheduler
                .tasks
                .values()
                .all(|task| task.process_signal == Some(0))
            {
                break;
            }
            assert!(scheduler.tick(5_000).is_none());
        }
        assert_eq!(scheduler.roots.len(), 2);
        assert!(scheduler
            .tasks
            .values()
            .all(|task| task.process_signal == Some(0)));
        for (position, signal) in [(1, 5), (0, 4)] {
            let (handle, process) = &roots[position];
            process
                .borrow_mut()
                .cursors
                .get_mut(&0)
                .unwrap()
                .queue
                .push_back(signal);
            let mut complete = false;
            for _ in 0..64 {
                if let Some((id, _context, outcome)) = scheduler.tick(5_000) {
                    assert_eq!(id, handle.fiber().task);
                    let value = outcome.ok().expect("signal pull succeeded");
                    assert!(value.payload().tagged(NATIVE_PROCESS_SIGNALS[signal]));
                    complete = true;
                    break;
                }
            }
            assert!(complete, "tick must poll suspended signal pulls");
            assert!(!scheduler.roots.contains_key(&handle.fiber().task));
        }
        assert!(scheduler.tasks.is_empty());
        assert!(scheduler.roots.is_empty());
        drop((roots, scheduler));
        collect_cycles().unwrap();
        assert_eq!(LIVE.with(Cell::get), 0);
    }

    fn op(name: &str, args: Vec<V>) -> V {
        native_operation(name, args)
    }
    fn done(value: V) -> V {
        op("effect.succeed", vec![value])
    }
    fn then(first: V, second: V) -> V {
        V::bind(first, V::fun(vec![second], |c, _| c[0].clone()))
    }
    fn deferred() -> V {
        V::Deferred(Shared::new(NativeDeferred::default()))
    }
    fn append(log: &V, text: &str) -> V {
        V::leaf(vec![log.clone(), V::text(text)], |c, _| {
            let text = c[0].read_reference().render() + &c[1].render();
            c[0].write_reference(V::text(&text));
            Ok(V::Unit)
        })
    }
    fn acquired(log: &V, body: V) -> V {
        let release = V::fun(vec![append(log, "R")], |c, _| c[0].clone());
        then(
            op(
                "std/effect::acquireRelease",
                vec![append(log, "A"), release],
            ),
            body,
        )
    }
    fn run(plan: V) -> NativeOutcome {
        NativeContext {
            gc_every: 1,
            ..NativeContext::default()
        }
        .root(plan)
    }
    #[test]
    fn interrupt_waits_for_one_release_and_detaches_the_deferred_waiter() {
        enable_cycle_collection();
        let log = V::reference(V::text(""));
        let gate = deferred();
        let ready = deferred();
        let child = acquired(
            &log,
            then(
                op("std/deferred::succeed", vec![V::Unit, ready.clone()]),
                op("std/deferred::await", vec![gate.clone()]),
            ),
        );
        let plan = V::bind(
            op("std/effect::fork", vec![child]),
            V::fun(vec![ready], |c, fiber| {
                then(
                    op("std/deferred::await", vec![c[0].clone()]),
                    then(
                        op("std/effect::interrupt", vec![fiber.clone()]),
                        then(
                            op("std/effect::interrupt", vec![fiber.clone()]),
                            op("std/effect::await", vec![fiber]),
                        ),
                    ),
                )
            }),
        );
        let exit = run(plan).ok().unwrap();
        assert!(exit.tagged("std/effect::FiberCancelled"));
        assert_eq!(log.read_reference().render(), "AR");
        assert!(gate.deferred().result.borrow().is_none());
        drop((exit, gate, log));
        collect_cycles().unwrap();
        assert_eq!(LIVE.with(Cell::get), 0);
    }
    #[test]
    fn scope_cancels_unjoined_children_on_success_failure_and_defect() {
        enable_cycle_collection();
        for ending in 0..3 {
            let log = V::reference(V::text(""));
            let ready = deferred();
            let child = acquired(
                &log,
                then(
                    op("std/deferred::succeed", vec![V::Unit, ready.clone()]),
                    op("std/deferred::await", vec![deferred()]),
                ),
            );
            let end = V::leaf(vec![V::Int(ending)], |c, _| match c[0] {
                V::Int(0) => Ok(V::Unit),
                V::Int(1) => Err(NativeExit::failure(V::Int(7))),
                _ => Err(NativeExit::defects(vec!["body".into()])),
            });
            let plan = then(
                op("std/effect::fork", vec![child]),
                then(op("std/deferred::await", vec![ready]), end),
            );
            let result = run(plan);
            assert!(match ending {
                0 => result.is_ok(),
                1 => matches!(result, Err(NativeExit::Failure(_))),
                _ => matches!(result, Err(NativeExit::Defect(_))),
            });
            assert_eq!(log.read_reference().render(), "AR");
            drop((result, log));
            collect_cycles().unwrap();
            assert_eq!(LIVE.with(Cell::get), 0);
        }
    }
    #[test]
    fn cancelling_a_join_waiter_does_not_cancel_the_target() {
        enable_cycle_collection();
        let gate = deferred();
        let plan = V::bind(
            op(
                "std/effect::fork",
                vec![op("std/deferred::await", vec![gate.clone()])],
            ),
            V::fun(vec![gate], |c, target| {
                let waiter = op(
                    "std/effect::fork",
                    vec![op("std/effect::join", vec![target.clone()])],
                );
                V::bind(
                    waiter,
                    V::fun(vec![target, c[0].clone()], |c, waiter| {
                        then(
                            op("std/effect::yieldNow", vec![V::Unit]),
                            then(
                                op("std/effect::interrupt", vec![waiter]),
                                then(
                                    op("std/deferred::succeed", vec![V::Int(42), c[1].clone()]),
                                    op("std/effect::join", vec![c[0].clone()]),
                                ),
                            ),
                        )
                    }),
                )
            }),
        );
        assert_eq!(run(plan).ok().unwrap().render(), "42");
        assert_eq!(LIVE.with(Cell::get), 0);
    }
    #[test]
    fn deferred_first_completion_wakes_fifo_and_second_completion_is_false() {
        enable_cycle_collection();
        let log = V::reference(V::text(""));
        let gate = deferred();
        let child1 = then(
            op("std/deferred::await", vec![gate.clone()]),
            append(&log, "1"),
        );
        let child2 = then(
            op("std/deferred::await", vec![gate.clone()]),
            append(&log, "2"),
        );
        let plan = then(
            op("std/effect::fork", vec![child1]),
            then(
                op("std/effect::fork", vec![child2]),
                then(
                    op("std/effect::yieldNow", vec![V::Unit]),
                    then(
                        op(
                            "std/deferred::complete",
                            vec![native_either(Ok(V::Int(7))), gate.clone()],
                        ),
                        then(
                            op("std/effect::yieldNow", vec![V::Unit]),
                            op("std/deferred::fail", vec![V::Int(9), gate.clone()]),
                        ),
                    ),
                ),
            ),
        );
        assert!(!run(plan).ok().unwrap().boolean());
        assert_eq!(log.read_reference().render(), "12");
        assert_eq!(
            gate.deferred()
                .result
                .borrow()
                .as_ref()
                .unwrap()
                .as_ref()
                .ok()
                .unwrap()
                .render(),
            "7"
        );
        drop((log, gate));
        assert_eq!(LIVE.with(Cell::get), 0);
    }
    #[test]
    fn failure_and_defect_remain_distinct_and_completed_children_leave_the_scope() {
        enable_cycle_collection();
        let failure = op("effect.fail", vec![V::Int(7)]);
        let plan = V::bind(
            op("std/effect::fork", vec![failure]),
            V::fun(vec![], |_, fiber| op("std/effect::await", vec![fiber])),
        );
        let exit = run(plan).ok().unwrap();
        assert!(exit.tagged("std/effect::FiberFailed"));
        assert_eq!(exit.payload().render(), "7");
        drop(exit);
        let failure = op("effect.fail", vec![V::Int(8)]);
        let plan = V::bind(
            op("std/effect::fork", vec![failure]),
            V::fun(vec![], |_, fiber| op("std/effect::join", vec![fiber])),
        );
        assert!(
            matches!(run(plan), Err(NativeExit::Failure(error)) if matches!(error.value, V::Int(8)))
        );
        let defect = V::leaf(vec![], |_, _| {
            Err(NativeExit::defects(vec!["child defect".into()]))
        });
        let plan = V::bind(
            op("std/effect::fork", vec![defect]),
            V::fun(vec![], |_, fiber| op("std/effect::await", vec![fiber])),
        );
        let Err(NativeExit::Defect(errors)) = run(plan) else {
            panic!()
        };
        assert_eq!(errors, vec!["child defect"]);
        assert_eq!(LIVE.with(Cell::get), 0);
    }
    #[test]
    fn finished_children_leave_a_scope_that_stays_open() {
        enable_cycle_collection();
        let log = V::reference(V::text(""));
        let counts = V::reference(V::Int(0));
        let gate = deferred();
        // One child waits until the scope closes, while others come and go.
        let waiting = acquired(&log, op("std/deferred::await", vec![gate.clone()]));
        let mut plan = V::leaf(vec![counts.clone()], |c, context| {
            let scope = context.scopes.last().expect("caller scope");
            let running = scope
                .children
                .iter()
                .filter(|child| child.fiber().outcome.borrow().is_none())
                .count();
            assert_eq!(running, 1);
            let count = scope.children.len().max(scope.finalizers.len());
            c[0].write_reference(V::Int(count as i64));
            Ok(V::Unit)
        });
        for _ in 0..1000 {
            let child = then(
                op("std/effect::yieldNow", vec![V::Unit]),
                done(V::text("result")),
            );
            plan = then(
                V::bind(
                    op("std/effect::fork", vec![child]),
                    V::fun(vec![], |_, fiber| op("std/effect::join", vec![fiber])),
                ),
                plan,
            );
        }
        let plan = acquired(&log, then(op("std/effect::fork", vec![waiting]), plan));
        assert!(run(plan).is_ok());
        // The scope still cancels the waiting child, and then releases.
        assert_eq!(log.read_reference().render(), "AARR");
        let V::Int(count) = counts.read_reference() else {
            panic!("count of the children")
        };
        assert!(count <= 16, "{count} children are left in the scope");
        drop((log, counts, gate));
        collect_cycles().unwrap();
        assert_eq!(LIVE.with(Cell::get), 0);
    }
    #[test]
    fn cancellation_is_masked_while_a_finalizer_is_suspended() {
        enable_cycle_collection();
        let log = V::reference(V::text(""));
        let ready = deferred();
        let releasing = deferred();
        let gate = deferred();
        let release = then(
            op("std/deferred::succeed", vec![V::Unit, releasing.clone()]),
            then(
                op("std/deferred::await", vec![gate.clone()]),
                append(&log, "R"),
            ),
        );
        let acquired = op(
            "std/effect::acquireRelease",
            vec![done(V::Unit), V::fun(vec![release], |c, _| c[0].clone())],
        );
        let child = then(
            acquired,
            then(
                op("std/deferred::succeed", vec![V::Unit, ready.clone()]),
                op("std/deferred::await", vec![deferred()]),
            ),
        );
        let completer = then(
            op("std/deferred::await", vec![releasing]),
            op("std/deferred::succeed", vec![V::Unit, gate]),
        );
        let plan = then(
            op("std/effect::fork", vec![completer]),
            V::bind(
                op("std/effect::fork", vec![child]),
                V::fun(vec![ready], |c, fiber| {
                    then(
                        op("std/deferred::await", vec![c[0].clone()]),
                        op("std/effect::interrupt", vec![fiber]),
                    )
                }),
            ),
        );
        assert!(run(plan).is_ok());
        assert_eq!(log.read_reference().render(), "R");
        drop(log);
        assert_eq!(LIVE.with(Cell::get), 0);
    }
    #[test]
    fn opaque_results_are_traced_and_unreachable_completed_cycles_are_reclaimed() {
        enable_cycle_collection();
        let gate = deferred();
        let cell = V::reference(gate.clone());
        let plan = op("std/deferred::succeed", vec![cell.clone(), gate.clone()]);
        assert!(run(plan).ok().unwrap().boolean());
        assert_eq!(collect_cycles().unwrap().reclaimed, 0);
        drop((gate, cell));
        assert!(collect_cycles().unwrap().reclaimed >= 2);
        assert_eq!(LIVE.with(Cell::get), 0);
        let cell = V::reference(V::Unit);
        let plan = V::bind(
            op("std/effect::fork", vec![done(cell.clone())]),
            V::fun(vec![cell.clone()], |c, fiber| {
                c[0].write_reference(fiber.clone());
                op("std/effect::join", vec![fiber])
            }),
        );
        let result = run(plan).ok().unwrap();
        assert_eq!(collect_cycles().unwrap().reclaimed, 0);
        drop((result, cell));
        assert!(collect_cycles().unwrap().reclaimed >= 2);
        assert_eq!(LIVE.with(Cell::get), 0);
    }
    #[test]
    fn checkpoint_queue_does_not_starve_another_runnable_fiber() {
        enable_cycle_collection();
        let log = V::reference(V::text(""));
        let mut long = done(V::Unit);
        for _ in 0..100 {
            long = then(
                op("std/effect::yieldNow", vec![V::Unit]),
                then(append(&log, "1"), long),
            );
        }
        let short = append(&log, "2");
        let plan = V::bind(
            op("std/effect::fork", vec![long]),
            V::fun(vec![short], |c, first| {
                V::bind(
                    op("std/effect::fork", vec![c[0].clone()]),
                    V::fun(vec![first], |c, second| {
                        then(
                            op("std/effect::join", vec![c[0].clone()]),
                            op("std/effect::join", vec![second]),
                        )
                    }),
                )
            }),
        );
        assert!(run(plan).is_ok());
        let text = log.read_reference().render();
        assert!(
            text.find('2').unwrap() < 100,
            "another Fiber must run before the long child finishes"
        );
        assert_eq!(text.chars().filter(|c| *c == '1').count(), 100);
        drop(log);
        assert_eq!(LIVE.with(Cell::get), 0);
    }
    #[test]
    fn a_host_wait_is_looked_at_often_at_first_and_rarely_later() {
        use std::time::Duration;
        let rest = |micros| native_host_poll_rest(Duration::from_micros(micros));
        assert_eq!(rest(0), Duration::from_micros(100));
        assert_eq!(rest(16_000), Duration::from_millis(2));
        assert_eq!(rest(60_000_000), NATIVE_HOST_POLL_LIMIT);
        // The looks during a wait of a minute without news.
        let (mut waited, mut looks) = (Duration::ZERO, 0);
        while waited < Duration::from_secs(60) {
            waited += native_host_poll_rest(waited);
            looks += 1;
        }
        assert!(looks < 6_100, "{looks}");
    }

    #[test]
    fn a_yield_lets_other_fibers_run_until_they_wait() {
        enable_cycle_collection();
        let log = V::reference(V::text(""));
        let gate = deferred();
        // Several Effect steps before the child reaches its wait.
        let child = then(
            done(V::Unit),
            then(
                done(V::Unit),
                then(
                    done(V::Unit),
                    then(
                        append(&log, "child;"),
                        op("std/deferred::await", vec![gate.clone()]),
                    ),
                ),
            ),
        );
        let plan = V::bind(
            op("std/effect::fork", vec![child]),
            V::fun(vec![log.clone()], |c, fiber| {
                then(
                    op("std/effect::yieldNow", vec![V::Unit]),
                    then(
                        op("std/effect::interrupt", vec![fiber]),
                        append(&c[0], "parent;"),
                    ),
                )
            }),
        );
        run(plan).ok().unwrap();
        assert_eq!(log.read_reference().render(), "child;parent;");
        drop((log, gate));
        collect_cycles().unwrap();
        assert_eq!(LIVE.with(Cell::get), 0);
    }
    fn spin(count: V) -> V {
        let step = V::leaf(vec![count.clone()], |c, _| {
            let V::Int(n) = c[0].read_reference() else {
                unreachable!()
            };
            c[0].write_reference(V::Int(n + 1));
            Ok(V::Unit)
        });
        V::bind(step, V::fun(vec![count], |c, _| spin(c[0].clone())))
    }
    #[test]
    fn a_fiber_that_never_waits_does_not_starve_a_settling_fiber() {
        enable_cycle_collection();
        let count = V::reference(V::Int(0));
        let settle = V::effect(Instruction::Concurrent(ConcurrentOperation::Settle), vec![]);
        let plan = V::bind(
            op("std/effect::fork", vec![spin(count.clone())]),
            V::fun(vec![settle], |c, fiber| {
                then(c[0].clone(), op("std/effect::interrupt", vec![fiber]))
            }),
        );
        run(plan).ok().unwrap();
        let V::Int(steps) = count.read_reference() else {
            unreachable!()
        };
        assert!(
            steps > 0 && (steps as usize) <= NATIVE_YIELD_BUDGET + 1,
            "{steps}"
        );
        drop(count);
        collect_cycles().unwrap();
        assert_eq!(LIVE.with(Cell::get), 0);
    }
    #[test]
    fn a_fiber_that_never_waits_does_not_starve_a_yielded_fiber() {
        enable_cycle_collection();
        let count = V::reference(V::Int(0));
        let plan = V::bind(
            op("std/effect::fork", vec![spin(count.clone())]),
            V::fun(vec![], |_, fiber| {
                then(
                    op("std/effect::yieldNow", vec![V::Unit]),
                    op("std/effect::interrupt", vec![fiber]),
                )
            }),
        );
        run(plan).ok().unwrap();
        let V::Int(steps) = count.read_reference() else {
            unreachable!()
        };
        // One budget until the yielded Fiber resumes, and one until the
        // cancellation stops waiting for a checkpoint.
        assert!(
            steps > 0 && (steps as usize) <= 2 * NATIVE_YIELD_BUDGET,
            "{steps}"
        );
        drop(count);
        collect_cycles().unwrap();
        assert_eq!(LIVE.with(Cell::get), 0);
    }
}

// Whether `finalizer` waits for a child that `fork_child` started.
impl NativeScope {
    /// A Fiber that ended needs nothing from its scope any more, and would
    /// keep its result alive. This looks for them only when the list of the
    /// children is full, and then leaves as much room as it had to look at, so
    /// it costs little for each Fiber.
    fn forget_finished_children(&mut self) {
        if self.children.len() < self.children.capacity() {
            return;
        }
        let running = |child: &V| child.fiber().outcome.borrow().is_none();
        self.children.retain(running);
        self.finalizers
            .retain(|plan| !native_is_supervision(plan) || running(&plan.plan().1[0]));
        self.children.reserve(self.finalizers.len() + 1);
    }
}

fn native_is_supervision(finalizer: &V) -> bool {
    matches!(finalizer, V::Effect(plan) if matches!(
        plan.get().instruction,
        Instruction::Concurrent(ConcurrentOperation::Supervise)
    ))
}

// Whether `finalizer` is the supervision `fork_child` registered for `task`.
fn native_supervises(finalizer: &V, task: usize) -> bool {
    let V::Effect(plan) = finalizer else {
        return false;
    };
    let plan = plan.get();
    matches!(
        plan.instruction,
        Instruction::Concurrent(ConcurrentOperation::Supervise)
    ) && matches!(plan.captures.first(), Some(V::Fiber(fiber)) if fiber.get().task == task)
}
