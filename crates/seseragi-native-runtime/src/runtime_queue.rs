// Queue and Semaphore keep their waiting Fibers in FIFO order inside the
// value. A waiter is active only while its task is still suspended in the
// wait that queued it, so cancelled or discarded waiters are skipped exactly
// like the TypeScript runtime's inactive entries. A cancelled waiter is not
// searched for: it leaves when it reaches the front, or when cancelled
// waiters make up half of the FIFO and the FIFO is compacted.
pub struct NativeQueue {
    capacity: i64,
    buffer: RefCell<std::collections::VecDeque<V>>,
    closed: Cell<bool>,
    takers: RefCell<std::collections::VecDeque<NativeSyncWaiter>>,
    offerers: RefCell<std::collections::VecDeque<(NativeSyncWaiter, V)>>,
    // Cancelled waiters still in `takers` and `offerers`.
    stale: Cell<usize>,
}
pub struct NativeSemaphore {
    available: Cell<i64>,
    waiters: RefCell<std::collections::VecDeque<NativeSyncWaiter>>,
    // Cancelled waiters still in `waiters`.
    stale: Cell<usize>,
}
impl NativeSemaphore {
    fn new(permits: i64) -> Self {
        Self {
            available: Cell::new(permits),
            waiters: RefCell::default(),
            stale: Cell::new(0),
        }
    }
}
// A task in one Queue or Semaphore wait. The ticket tells this wait from an
// earlier, cancelled wait of the same task on the same value.
#[derive(Clone, Copy)]
struct NativeSyncWaiter {
    task: usize,
    ticket: u64,
}
// A FIFO is compacted once its cancelled waiters reach this many and half of
// its entries, so compaction costs O(1) for each cancellation.
const NATIVE_SYNC_COMPACT_MINIMUM: usize = 32;
fn native_sync_compact(stale: usize, length: usize) -> bool {
    stale >= NATIVE_SYNC_COMPACT_MINIMUM && stale * 2 >= length
}
pub struct NativePermit {
    semaphore: V,
    released: Cell<bool>,
}
impl TraceValue for NativeQueue {
    fn edges(&self, visit: &mut dyn FnMut(&V)) -> Result<(), &'static str> {
        let buffer = self
            .buffer
            .try_borrow_mut()
            .map_err(|_| "borrowed native Queue")?;
        let offerers = self
            .offerers
            .try_borrow_mut()
            .map_err(|_| "borrowed native Queue")?;
        buffer.iter().for_each(&mut *visit);
        offerers.iter().for_each(|(_, value)| visit(value));
        Ok(())
    }
    fn sever_reference(&self) -> Option<V> {
        let mut values: Vec<V> = self.buffer.take().into_iter().collect();
        values.extend(self.offerers.take().into_iter().map(|(_, value)| value));
        (!values.is_empty()).then(|| V::Array(Shared::new(values)))
    }
}
impl TraceValue for NativeSemaphore {
    fn edges(&self, _: &mut dyn FnMut(&V)) -> Result<(), &'static str> {
        Ok(())
    }
}
impl TraceValue for NativePermit {
    fn edges(&self, visit: &mut dyn FnMut(&V)) -> Result<(), &'static str> {
        visit(&self.semaphore);
        Ok(())
    }
}
impl V {
    fn queue(&self) -> &NativeQueue {
        let Self::Queue(value) = self else {
            panic!("Rust ABI: expected Queue")
        };
        value.get()
    }
    fn semaphore(&self) -> &NativeSemaphore {
        let Self::Semaphore(value) = self else {
            panic!("Rust ABI: expected Semaphore")
        };
        value.get()
    }
    fn permit(&self) -> &NativePermit {
        let Self::Permit(value) = self else {
            panic!("Rust ABI: expected Permit")
        };
        value.get()
    }
}
fn native_queue_closed() -> NativeOutcome {
    Err(NativeExit::failure(native_queue_closed_value()))
}
fn native_queue_closed_value() -> V {
    V::adt("std/queue::QueueClosed", V::Unit)
}
fn native_new_permit(semaphore: &V) -> V {
    V::Permit(Shared::new(NativePermit {
        semaphore: semaphore.clone(),
        released: Cell::new(false),
    }))
}
// `withPermit` acquires, runs the Effect, and always releases the permit on
// success, typed failure, Defect and cancellation. It opens no scope, so a
// Fiber forked inside it still belongs to the caller, as in TypeScript.
fn native_with_permit(semaphore: V, effect: V) -> V {
    V::effect(
        Instruction::Bracket,
        vec![
            V::effect(
                Instruction::Concurrent(ConcurrentOperation::SemaphoreAcquire),
                vec![semaphore],
            ),
            V::fun(vec![effect], |c, _| c[0].clone()),
            V::fun(vec![], |_, permit| {
                V::effect(
                    Instruction::Concurrent(ConcurrentOperation::SemaphoreRelease),
                    vec![permit],
                )
            }),
        ],
    )
}
impl NativeScheduler {
    // True while the waiter's task is still suspended in the wait that queued
    // it.
    fn sync_waiting(&self, waiter: NativeSyncWaiter) -> bool {
        self.tasks.get(&waiter.task).is_some_and(|task| {
            matches!(&task.waiting, Some(NativeWait::Sync(_, ticket)) if *ticket == waiter.ticket)
        })
    }
    fn settle_sync(&mut self, id: usize, outcome: NativeOutcome) {
        let task = self.tasks.get_mut(&id).expect("suspended native waiter");
        task.waiting = None;
        if task.senders.take().is_some() {
            task.machine.context.complete_wait();
        }
        task.machine.resume(outcome);
        self.ready.push_back(id);
    }
    // Drops inactive waiters from the front of `fifo`. True when an active
    // waiter is left at the front.
    fn sync_front<T>(
        &self,
        fifo: &RefCell<std::collections::VecDeque<T>>,
        stale: &Cell<usize>,
        waiter: fn(&T) -> NativeSyncWaiter,
    ) -> bool {
        let mut fifo = fifo.borrow_mut();
        while let Some(front) = fifo.front() {
            if self.sync_waiting(waiter(front)) {
                return true;
            }
            fifo.pop_front();
            stale.set(stale.get().saturating_sub(1));
        }
        false
    }
    fn first_taker(&self, queue: &V) -> Option<usize> {
        let state = queue.queue();
        self.sync_front(&state.takers, &state.stale, |waiter| *waiter)
            .then(|| state.takers.borrow().front().expect("active taker").task)
    }
    fn first_offerer(&self, queue: &V) -> Option<(NativeSyncWaiter, V)> {
        let state = queue.queue();
        if !self.sync_front(&state.offerers, &state.stale, |(waiter, _)| *waiter) {
            return None;
        }
        state.offerers.borrow_mut().pop_front()
    }
    fn take_taker(&mut self, queue: &V, value: V) -> bool {
        let Some(id) = self.first_taker(queue) else {
            return false;
        };
        queue.queue().takers.borrow_mut().pop_front();
        self.settle_sync(id, Ok(value));
        true
    }
    // Hands buffered values to waiting takers, admits waiting offerers while
    // there is room, and fails every waiter once the Queue is closed.
    fn drain_queue(&mut self, queue: &V) {
        let state = queue.queue();
        loop {
            if state.buffer.borrow().is_empty() || self.first_taker(queue).is_none() {
                break;
            }
            let value = state.buffer.borrow_mut().pop_front().unwrap();
            self.take_taker(queue, value);
        }
        if state.closed.get() {
            while let Some((waiter, _)) = self.first_offerer(queue) {
                self.settle_sync(waiter.task, native_queue_closed());
            }
            if state.buffer.borrow().is_empty() {
                while let Some(id) = self.first_taker(queue) {
                    state.takers.borrow_mut().pop_front();
                    self.settle_sync(id, native_queue_closed());
                }
            }
            return;
        }
        while let Some((waiter, value)) = self.first_offerer(queue) {
            if state.buffer.borrow().is_empty() && self.first_taker(queue).is_some() {
                self.take_taker(queue, value);
                self.settle_sync(waiter.task, Ok(V::Unit));
                continue;
            }
            if (state.buffer.borrow().len() as i64) < state.capacity {
                state.buffer.borrow_mut().push_back(value);
                self.settle_sync(waiter.task, Ok(V::Unit));
                continue;
            }
            state.offerers.borrow_mut().push_front((waiter, value));
            return;
        }
    }
    // A cancelled waiter becomes inactive in the value's FIFO; a Queue then
    // admits the next offerer exactly as the TypeScript runtime's drain does.
    fn detach_sync(&mut self, value: &V) {
        match value {
            V::Queue(state) => {
                let state = state.get();
                state.stale.set(state.stale.get() + 1);
                let length = state.takers.borrow().len() + state.offerers.borrow().len();
                if native_sync_compact(state.stale.get(), length) {
                    state
                        .takers
                        .borrow_mut()
                        .retain(|waiter| self.sync_waiting(*waiter));
                    state
                        .offerers
                        .borrow_mut()
                        .retain(|(waiter, _)| self.sync_waiting(*waiter));
                    state.stale.set(0);
                }
                self.drain_queue(value);
            }
            V::Semaphore(state) => {
                let state = state.get();
                state.stale.set(state.stale.get() + 1);
                if native_sync_compact(state.stale.get(), state.waiters.borrow().len()) {
                    state
                        .waiters
                        .borrow_mut()
                        .retain(|waiter| self.sync_waiting(*waiter));
                    state.stale.set(0);
                }
            }
            _ => unreachable!("native synchronization wait"),
        }
    }
    fn suspend_sync(&mut self, id: usize, task: &mut NativeTask, value: V) -> NativeSyncWaiter {
        self.sync_tickets += 1;
        task.waiting = Some(NativeWait::Sync(value, self.sync_tickets));
        NativeSyncWaiter {
            task: id,
            ticket: self.sync_tickets,
        }
    }
    fn release_permit(&mut self, permit: &V) {
        let permit = permit.permit();
        if permit.released.replace(true) {
            return;
        }
        let semaphore = permit.semaphore.clone();
        let state = semaphore.semaphore();
        if self.sync_front(&state.waiters, &state.stale, |waiter| *waiter) {
            let waiter = state.waiters.borrow_mut().pop_front().unwrap();
            self.settle_sync(waiter.task, Ok(native_new_permit(&semaphore)));
        } else {
            state.available.set(state.available.get() + 1);
        }
    }
    // Returns None when the task suspended on the value.
    fn sync_operation(
        &mut self,
        id: usize,
        task: &mut NativeTask,
        operation: ConcurrentOperation,
        c: &[V],
    ) -> Option<NativeOutcome> {
        Some(match operation {
            ConcurrentOperation::QueueBounded | ConcurrentOperation::QueueUnbounded => {
                let capacity = match operation {
                    ConcurrentOperation::QueueBounded => {
                        let V::Int(capacity) = c[0] else {
                            panic!("Rust ABI: Queue capacity")
                        };
                        if capacity <= 0 {
                            return Some(Err(NativeExit::failure(V::adt(
                                "std/queue::NonPositiveCapacity",
                                V::Int(capacity),
                            ))));
                        }
                        capacity
                    }
                    _ => i64::MAX,
                };
                Ok(V::Queue(Shared::new(NativeQueue {
                    capacity,
                    buffer: RefCell::default(),
                    closed: Cell::new(false),
                    takers: RefCell::default(),
                    offerers: RefCell::default(),
                    stale: Cell::new(0),
                })))
            }
            ConcurrentOperation::QueueOffer | ConcurrentOperation::QueueTryOffer => {
                let (value, queue) = (c[0].clone(), &c[1]);
                let attempt = matches!(operation, ConcurrentOperation::QueueTryOffer);
                let state = queue.queue();
                if state.closed.get() {
                    return Some(if attempt {
                        Ok(native_left(native_queue_closed_value()))
                    } else {
                        native_queue_closed()
                    });
                }
                let accepted = |accepted: bool| {
                    if attempt {
                        native_right(V::Bool(accepted))
                    } else {
                        V::Unit
                    }
                };
                if state.buffer.borrow().is_empty() && self.first_taker(queue).is_some() {
                    self.take_taker(queue, value);
                    return Some(Ok(accepted(true)));
                }
                if (state.buffer.borrow().len() as i64) < state.capacity {
                    state.buffer.borrow_mut().push_back(value);
                    return Some(Ok(accepted(true)));
                }
                if attempt {
                    return Some(Ok(accepted(false)));
                }
                let waiter = self.suspend_sync(id, task, queue.clone());
                state.offerers.borrow_mut().push_back((waiter, value));
                return None;
            }
            ConcurrentOperation::QueueTake
            | ConcurrentOperation::QueueTakeOwned
            | ConcurrentOperation::QueueTryTake => {
                let queue = &c[0];
                let attempt = matches!(operation, ConcurrentOperation::QueueTryTake);
                let state = queue.queue();
                let found = |value: V| {
                    if attempt {
                        native_right(native_maybe(Some(value)))
                    } else {
                        value
                    }
                };
                let buffered = state.buffer.borrow_mut().pop_front();
                if let Some(value) = buffered {
                    self.drain_queue(queue);
                    return Some(Ok(found(value)));
                }
                if state.closed.get() {
                    return Some(if attempt {
                        Ok(native_left(native_queue_closed_value()))
                    } else {
                        native_queue_closed()
                    });
                }
                if let Some((offerer, value)) = self.first_offerer(queue) {
                    self.settle_sync(offerer.task, Ok(V::Unit));
                    return Some(Ok(found(value)));
                }
                if attempt {
                    return Some(Ok(native_right(native_maybe(None))));
                }
                if matches!(operation, ConcurrentOperation::QueueTakeOwned) {
                    task.senders = Some(c[1].clone());
                }
                let waiter = self.suspend_sync(id, task, queue.clone());
                state.takers.borrow_mut().push_back(waiter);
                return None;
            }
            ConcurrentOperation::QueueSize => Ok(V::Int(c[0].queue().buffer.borrow().len() as i64)),
            // `(value, queue, mode, capacity)`: checks for space, drops and
            // stores in one step, so no consumer runs between them. Mode 1
            // drops the oldest waiting value, 2 the new one, and 3 discards
            // every waiting value, as the stream fails. Returns whether the
            // buffer was full.
            ConcurrentOperation::QueueOfferBounded => {
                let (value, queue) = (c[0].clone(), &c[1]);
                let (V::Int(mode), V::Int(capacity)) = (&c[2], &c[3]) else {
                    panic!("Rust ABI: bounded offer")
                };
                let state = queue.queue();
                if state.buffer.borrow().is_empty() && self.first_taker(queue).is_some() {
                    self.take_taker(queue, value);
                    return Some(Ok(V::Bool(false)));
                }
                let full = buffered_values(&state.buffer.borrow()) >= *capacity;
                if full && *mode == 1 {
                    let mut buffer = state.buffer.borrow_mut();
                    let oldest = branch_notices(&buffer);
                    buffer.remove(oldest);
                }
                if full && *mode == 3 {
                    let mut buffer = state.buffer.borrow_mut();
                    let notices = branch_notices(&buffer);
                    buffer.truncate(notices);
                }
                if !full || *mode == 1 {
                    state.buffer.borrow_mut().push_back(value);
                }
                Ok(V::Bool(full))
            }
            ConcurrentOperation::QueueFull => {
                let V::Int(capacity) = &c[1] else {
                    panic!("Rust ABI: buffer capacity")
                };
                let waiting = buffered_values(&c[0].queue().buffer.borrow());
                Ok(V::Bool(waiting >= *capacity))
            }
            ConcurrentOperation::QueueClose => {
                if !c[0].queue().closed.replace(true) {
                    self.drain_queue(&c[0]);
                }
                Ok(V::Unit)
            }
            ConcurrentOperation::SemaphoreMake => {
                let V::Int(permits) = c[0] else {
                    panic!("Rust ABI: Semaphore permits")
                };
                if permits <= 0 {
                    return Some(Err(NativeExit::failure(V::adt(
                        "std/semaphore::NonPositivePermits",
                        V::Int(permits),
                    ))));
                }
                Ok(V::Semaphore(Shared::new(NativeSemaphore::new(permits))))
            }
            ConcurrentOperation::SemaphoreAcquire => {
                let semaphore = &c[0];
                let state = semaphore.semaphore();
                let waiting = self.sync_front(&state.waiters, &state.stale, |waiter| *waiter);
                if state.available.get() > 0 && !waiting {
                    state.available.set(state.available.get() - 1);
                    return Some(Ok(native_new_permit(semaphore)));
                }
                let waiter = self.suspend_sync(id, task, semaphore.clone());
                state.waiters.borrow_mut().push_back(waiter);
                return None;
            }
            ConcurrentOperation::SemaphoreRelease => {
                self.release_permit(&c[0]);
                Ok(V::Unit)
            }
            ConcurrentOperation::SemaphoreAvailable => Ok(V::Int(c[0].semaphore().available.get())),
            ConcurrentOperation::Settle => unreachable!("Settle suspends in the turn"),
            _ => unreachable!("native synchronization operation"),
        })
    }
}

// A branch's notice that it opened its source is the first message of the
// buffer's Queue. It takes no space and is never dropped. Returns how many
// messages at the front are such a notice.
fn branch_notices(buffer: &std::collections::VecDeque<V>) -> usize {
    let opened = matches!(
        buffer.front(),
        Some(V::Tuple(message))
            if message.get().len() == 3 && message.get()[1].tagged(BRANCH_OPENED)
    );
    usize::from(opened)
}
fn buffered_values(buffer: &std::collections::VecDeque<V>) -> i64 {
    (buffer.len() - branch_notices(buffer)) as i64
}

#[cfg(test)]
mod queue_tests {
    use super::*;

    fn op(name: &str, args: Vec<V>) -> V {
        native_operation(name, args)
    }
    fn then(first: V, second: V) -> V {
        V::bind(first, V::fun(vec![second], |c, _| c[0].clone()))
    }
    fn append(log: &V, text: &str) -> V {
        V::leaf(vec![log.clone(), V::text(text)], |c, _| {
            let text = c[0].read_reference().render() + &c[1].render();
            c[0].write_reference(V::text(&text));
            Ok(V::Unit)
        })
    }
    fn run(plan: V) -> NativeOutcome {
        NativeContext {
            gc_every: 1,
            ..NativeContext::default()
        }
        .root(plan)
    }
    fn with_queue(capacity: i64, body: fn(&[V], V) -> V, captures: Vec<V>) -> V {
        V::bind(
            op("std/queue::bounded", vec![V::Int(capacity)]),
            V::fun(captures, body),
        )
    }

    #[test]
    fn blocked_offer_resumes_in_fifo_order_when_space_opens() {
        enable_cycle_collection();
        let log = V::reference(V::text(""));
        let plan = with_queue(
            1,
            |c, queue| {
                let offer = |value: i64| op("std/queue::offer", vec![V::Int(value), queue.clone()]);
                let take = || {
                    V::bind(
                        op("std/queue::take", vec![queue.clone()]),
                        V::fun(vec![c[0].clone()], |c, value| {
                            let text = c[0].read_reference().render() + &value.render();
                            c[0].write_reference(V::text(&text));
                            native_operation("effect.succeed", vec![V::Unit])
                        }),
                    )
                };
                then(
                    offer(1),
                    then(
                        op("std/effect::fork", vec![offer(2)]),
                        then(
                            op("std/effect::fork", vec![offer(3)]),
                            then(
                                op("std/effect::yieldNow", vec![V::Unit]),
                                then(take(), then(take(), take())),
                            ),
                        ),
                    ),
                )
            },
            vec![log.clone()],
        );
        assert!(run(plan).is_ok());
        assert_eq!(log.read_reference().render(), "123");
        drop(log);
        collect_cycles().unwrap();
        assert_eq!(LIVE.with(Cell::get), 0);
    }

    #[test]
    fn close_fails_waiting_takers_and_later_offers_but_drains_the_buffer() {
        enable_cycle_collection();
        let plan = with_queue(
            2,
            |_, queue| {
                let waiter = op("std/queue::take", vec![queue.clone()]);
                V::bind(
                    op("std/effect::fork", vec![waiter]),
                    V::fun(vec![queue], |c, fiber| {
                        let queue = c[0].clone();
                        then(
                            op("std/effect::yieldNow", vec![V::Unit]),
                            then(
                                op("std/queue::close", vec![queue.clone()]),
                                V::bind(
                                    op("std/effect::await", vec![fiber]),
                                    V::fun(vec![queue], |c, exit| {
                                        assert!(exit.tagged("std/effect::FiberFailed"));
                                        assert!(exit.payload().tagged("std/queue::QueueClosed"));
                                        op("std/queue::tryOffer", vec![V::Int(1), c[0].clone()])
                                    }),
                                ),
                            ),
                        )
                    }),
                )
            },
            vec![],
        );
        let result = run(plan).ok().unwrap();
        assert!(result.tagged("std/prelude::Left"));
        drop(result);
        collect_cycles().unwrap();
        assert_eq!(LIVE.with(Cell::get), 0);
    }

    #[test]
    fn cancelled_taker_leaves_the_queue_without_losing_a_value() {
        enable_cycle_collection();
        let plan = with_queue(
            1,
            |_, queue| {
                let waiter = op("std/queue::take", vec![queue.clone()]);
                V::bind(
                    op("std/effect::fork", vec![waiter]),
                    V::fun(vec![queue], |c, fiber| {
                        let queue = c[0].clone();
                        then(
                            op("std/effect::yieldNow", vec![V::Unit]),
                            then(
                                op("std/effect::interrupt", vec![fiber]),
                                then(
                                    op("std/queue::offer", vec![V::Int(5), queue.clone()]),
                                    op("std/queue::take", vec![queue]),
                                ),
                            ),
                        )
                    }),
                )
            },
            vec![],
        );
        assert_eq!(run(plan).ok().unwrap().render(), "5");
        collect_cycles().unwrap();
        assert_eq!(LIVE.with(Cell::get), 0);
    }

    #[test]
    fn with_permit_releases_after_failure_defect_and_cancellation() {
        enable_cycle_collection();
        let log = V::reference(V::text(""));
        let semaphore = V::Semaphore(Shared::new(NativeSemaphore::new(1)));
        let failing = op("effect.fail", vec![V::Int(1)]);
        let defect = V::leaf(vec![], |_, _| {
            Err(NativeExit::defects(vec!["permit defect".into()]))
        });
        for body in [failing, defect] {
            let plan = native_with_permit(semaphore.clone(), body);
            assert!(run(plan).is_err());
            assert_eq!(semaphore.semaphore().available.get(), 1);
        }
        // A Fiber blocked inside withPermit is cancelled and must release.
        let blocked = native_with_permit(
            semaphore.clone(),
            then(
                append(&log, "in"),
                op(
                    "std/deferred::await",
                    vec![V::Deferred(Shared::new(NativeDeferred::default()))],
                ),
            ),
        );
        let plan = V::bind(
            op("std/effect::fork", vec![blocked]),
            V::fun(vec![semaphore.clone()], |c, fiber| {
                then(
                    op("std/effect::yieldNow", vec![V::Unit]),
                    then(
                        op("std/effect::interrupt", vec![fiber]),
                        op("std/semaphore::available", vec![c[0].clone()]),
                    ),
                )
            }),
        );
        assert_eq!(run(plan).ok().unwrap().render(), "1");
        assert_eq!(log.read_reference().render(), "in");
        drop((log, semaphore));
        collect_cycles().unwrap();
        assert_eq!(LIVE.with(Cell::get), 0);
    }

    #[test]
    fn released_permit_goes_to_the_oldest_waiter_and_double_release_is_ignored() {
        enable_cycle_collection();
        let log = V::reference(V::text(""));
        let semaphore = V::Semaphore(Shared::new(NativeSemaphore::new(1)));
        let worker = |name: &str| native_with_permit(semaphore.clone(), append(&log, name));
        let plan = V::bind(
            op("std/semaphore::acquire", vec![semaphore.clone()]),
            V::fun(
                vec![worker("1"), worker("2"), semaphore.clone()],
                |c, permit| {
                    then(
                        op("std/effect::fork", vec![c[0].clone()]),
                        then(
                            op("std/effect::fork", vec![c[1].clone()]),
                            then(
                                op("std/effect::yieldNow", vec![V::Unit]),
                                then(
                                    op("std/semaphore::release", vec![permit.clone()]),
                                    then(
                                        op("std/semaphore::release", vec![permit]),
                                        then(
                                            op("std/effect::yieldNow", vec![V::Unit]),
                                            then(
                                                op("std/effect::yieldNow", vec![V::Unit]),
                                                op("std/semaphore::available", vec![c[2].clone()]),
                                            ),
                                        ),
                                    ),
                                ),
                            ),
                        ),
                    )
                },
            ),
        );
        assert_eq!(run(plan).ok().unwrap().render(), "1");
        assert_eq!(log.read_reference().render(), "12");
        drop((log, semaphore));
        collect_cycles().unwrap();
        assert_eq!(LIVE.with(Cell::get), 0);
    }

    // A cancelled offerer that offers again from its finalizer must queue
    // its new value, not the one it was waiting with. Another offerer ahead
    // of it keeps the cancelled entry inside the FIFO.
    #[test]
    fn cancelled_offerer_waits_again_with_its_new_value() {
        enable_cycle_collection();
        let log = V::reference(V::text(""));
        let plan = with_queue(
            1,
            |c, queue| {
                let log = c[0].clone();
                let offer = |value: i64| op("std/queue::offer", vec![V::Int(value), queue.clone()]);
                let take = || {
                    V::bind(
                        op("std/queue::take", vec![queue.clone()]),
                        V::fun(vec![log.clone()], |c, value| {
                            let text = c[0].read_reference().render() + &value.render();
                            c[0].write_reference(V::text(&text));
                            op("effect.succeed", vec![V::Unit])
                        }),
                    )
                };
                let cancelled = V::effect(
                    Instruction::Bracket,
                    vec![
                        op("effect.succeed", vec![V::Unit]),
                        V::fun(vec![offer(1)], |c, _| c[0].clone()),
                        V::fun(vec![offer(2)], |c, _| c[0].clone()),
                    ],
                );
                then(
                    offer(0),
                    then(
                        op("std/effect::fork", vec![offer(9)]),
                        V::bind(
                            op("std/effect::fork", vec![cancelled]),
                            V::fun(vec![then(take(), then(take(), take()))], |c, fiber| {
                                then(
                                    op("std/effect::yieldNow", vec![V::Unit]),
                                    V::bind(
                                        op(
                                            "std/effect::fork",
                                            vec![op("std/effect::interrupt", vec![fiber])],
                                        ),
                                        V::fun(vec![c[0].clone()], |c, interrupter| {
                                            then(
                                                op("std/effect::yieldNow", vec![V::Unit]),
                                                then(
                                                    c[0].clone(),
                                                    op("std/effect::await", vec![interrupter]),
                                                ),
                                            )
                                        }),
                                    ),
                                )
                            }),
                        ),
                    ),
                )
            },
            vec![log.clone()],
        );
        assert!(run(plan).is_ok());
        assert_eq!(log.read_reference().render(), "092");
        drop(log);
        collect_cycles().unwrap();
        assert_eq!(LIVE.with(Cell::get), 0);
    }

    // Forks `count` workers that wait for the permit; each worker whose index
    // is not a multiple of 4 is cancelled while it waits.
    fn permit_waiters(c: &[V], _: V) -> V {
        let (semaphore, log) = (c[0].clone(), c[1].clone());
        let (V::Int(index), V::Int(count)) = (&c[2], &c[3]) else {
            panic!("waiter index")
        };
        let (index, count) = (*index, *count);
        if index == count {
            return op("effect.succeed", vec![V::Unit]);
        }
        let worker = native_with_permit(
            semaphore.clone(),
            V::leaf(vec![log.clone(), V::Int(index)], |c, _| {
                let text = c[0].read_reference().render() + &c[1].render() + ",";
                c[0].write_reference(V::text(&text));
                Ok(V::Unit)
            }),
        );
        let next = V::fun(
            vec![semaphore, log, V::Int(index + 1), V::Int(count)],
            permit_waiters,
        );
        V::bind(
            op("std/effect::fork", vec![worker]),
            V::fun(vec![next, V::Int(index)], |c, fiber| {
                let next = V::bind(op("effect.succeed", vec![V::Unit]), c[0].clone());
                if matches!(c[1], V::Int(index) if index % 4 == 0) {
                    return next;
                }
                then(
                    op("std/effect::yieldNow", vec![V::Unit]),
                    then(op("std/effect::interrupt", vec![fiber]), next),
                )
            }),
        )
    }

    #[test]
    fn cancelled_permit_waiters_are_compacted_and_the_rest_keep_fifo_order() {
        enable_cycle_collection();
        let log = V::reference(V::text(""));
        let semaphore = V::Semaphore(Shared::new(NativeSemaphore::new(1)));
        let plan = V::bind(
            op("std/semaphore::acquire", vec![semaphore.clone()]),
            V::fun(vec![semaphore.clone(), log.clone()], |c, permit| {
                let (semaphore, log) = (c[0].clone(), c[1].clone());
                let fork_all = V::fun(
                    vec![semaphore.clone(), log, V::Int(0), V::Int(64)],
                    permit_waiters,
                );
                then(
                    V::bind(op("effect.succeed", vec![V::Unit]), fork_all),
                    V::bind(
                        V::leaf(vec![semaphore.clone()], |c, _| {
                            Ok(V::Int(c[0].semaphore().waiters.borrow().len() as i64))
                        }),
                        V::fun(vec![semaphore, permit], |c, queued| {
                            then(
                                op("std/semaphore::release", vec![c[1].clone()]),
                                then(
                                    native_with_permit(
                                        c[0].clone(),
                                        op("effect.succeed", vec![V::Unit]),
                                    ),
                                    op("effect.succeed", vec![queued]),
                                ),
                            )
                        }),
                    ),
                )
            }),
        );
        let queued = run(plan).ok().unwrap();
        // 48 of the 64 waiters were cancelled; compaction left at most the
        // 16 active waiters and fewer than 32 cancelled ones.
        let V::Int(queued) = queued else {
            panic!("waiter count")
        };
        assert!(queued < 16 + NATIVE_SYNC_COMPACT_MINIMUM as i64, "{queued}");
        let expected: String = (0..64)
            .step_by(4)
            .map(|index| format!("{index},"))
            .collect();
        assert_eq!(log.read_reference().render(), expected);
        assert_eq!(semaphore.semaphore().available.get(), 1);
        drop((log, semaphore));
        collect_cycles().unwrap();
        assert_eq!(LIVE.with(Cell::get), 0);
    }
}
