// Operations that progress outside the scheduler, such as a call to a native
// provider through the Rust Provider Runtime ABI (spec 15.58). The runtime
// only drives them: the program supplies how to start one, and the task
// reports its outcome when it is ready. The runtime itself has no dependency
// on the ABI crate.

/// Wakes the scheduler's thread after an external task may have progressed.
#[derive(Clone)]
pub struct NativeWaker {
    runtime: std::thread::Thread,
}

impl NativeWaker {
    fn current() -> Self {
        Self {
            runtime: std::thread::current(),
        }
    }

    /// Call it from any thread after the task's outcome may be ready.
    pub fn wake(&self) {
        self.runtime.unpark();
    }
}

/// An operation in progress outside the scheduler.
///
/// The scheduler polls it after each wake until it returns an outcome. After
/// [`NativeExternalTask::cancel`], it keeps polling, and the task returns its
/// outcome once the work it started settled: cancellation when that won,
/// otherwise the result that won first (spec 15.27). A dropped task must not
/// leave work running that it owns.
pub trait NativeExternalTask {
    fn poll(&mut self) -> Option<NativeOutcome>;
    fn cancel(&mut self);
}

thread_local! {
    static HOST_SERVICE: std::cell::Cell<Option<fn()>> = const { std::cell::Cell::new(None) };
}

/// Runs `service` on this thread each time the scheduler takes a turn, for
/// work that outlives the task that started it, such as the invocations of a
/// callback the host keeps (spec 7.11). A [`NativeWaker`] wakes an idle
/// scheduler for it. `service` must not block.
pub fn native_host_service(service: fn()) {
    HOST_SERVICE.with(|slot| slot.set(Some(service)));
}

fn native_run_host_service() {
    if let Some(service) = HOST_SERVICE.with(std::cell::Cell::get) {
        service();
    }
}

/// The message of a defect that a function of the program raised, for code
/// that reports it instead of raising it again.
pub fn native_defect_message(payload: Box<dyn std::any::Any + Send>) -> String {
    match native_panic(payload) {
        NativeExit::Defect(causes) => causes
            .into_iter()
            .map(|cause| cause.value)
            .collect::<Vec<_>>()
            .join("; "),
        NativeExit::Failure(_) | NativeExit::Cancelled => "native host panic".into(),
    }
}

/// Starts an external task from the effect's captures. A start that fails
/// ends the effect with that exit instead.
pub type NativeExternalStart =
    fn(&[V], NativeWaker) -> Result<Box<dyn NativeExternalTask>, NativeExit>;

/// A cold effect that, when run, starts an external task and waits for it
/// while other Fibers keep running.
pub fn native_external_effect(start: NativeExternalStart, captures: Vec<V>) -> V {
    V::effect(Instruction::External(start), captures)
}

struct NativeExternalRun {
    task: Box<dyn NativeExternalTask>,
    cancelled: bool,
}

impl NativeExternalRun {
    fn start(start: NativeExternalStart, captures: &[V]) -> Result<Self, NativeExit> {
        let task = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            start(captures, NativeWaker::current())
        }))
        .map_err(native_panic)??;
        Ok(Self {
            task,
            cancelled: false,
        })
    }

    fn cancel(&mut self) {
        if !self.cancelled {
            self.cancelled = true;
            let task = &mut self.task;
            if let Err(payload) =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| task.cancel()))
            {
                eprintln!(
                    "native external operation: cancellation panicked: {}",
                    native_panic_message(payload)
                );
            }
        }
    }

    fn poll(&mut self) -> Option<NativeOutcome> {
        let task = &mut self.task;
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| task.poll())) {
            Ok(outcome) => outcome,
            Err(payload) => Some(Err(native_panic(payload))),
        }
    }
}

#[cfg(test)]
mod external_tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct State {
        result: Option<NativeOutcome>,
        cancelled: bool,
        waker: Option<NativeWaker>,
    }

    struct Task(Arc<Mutex<State>>);

    impl NativeExternalTask for Task {
        fn poll(&mut self) -> Option<NativeOutcome> {
            self.0.lock().unwrap().result.take()
        }
        fn cancel(&mut self) {
            let mut shared = self.0.lock().unwrap();
            shared.cancelled = true;
            shared.result = Some(Err(NativeExit::Cancelled));
        }
    }

    thread_local! {
        static SHARED: std::cell::RefCell<Option<Arc<Mutex<State>>>> =
            const { std::cell::RefCell::new(None) };
    }

    fn start(
        captures: &[V],
        waker: NativeWaker,
    ) -> Result<Box<dyn NativeExternalTask>, NativeExit> {
        let shared = Arc::new(Mutex::new(State {
            waker: Some(waker),
            ..State::default()
        }));
        if let [V::Int(value)] = captures {
            shared.lock().unwrap().result = Some(Ok(V::Int(value + 1)));
        }
        SHARED.with(|slot| *slot.borrow_mut() = Some(shared.clone()));
        Ok(Box::new(Task(shared)))
    }

    fn refuse(_: &[V], _: NativeWaker) -> Result<Box<dyn NativeExternalTask>, NativeExit> {
        Err(NativeExit::defects(vec!["refused".into()]))
    }

    fn explode(_: &[V], _: NativeWaker) -> Result<Box<dyn NativeExternalTask>, NativeExit> {
        panic!("start exploded")
    }

    #[test]
    fn a_ready_task_returns_its_outcome() {
        let mut run = NativeExternalRun::start(start, &[V::Int(41)]).ok().unwrap();
        assert!(matches!(run.poll(), Some(Ok(V::Int(42)))));
        assert!(run.poll().is_none());
    }

    #[test]
    fn cancellation_reaches_the_task_once() {
        let mut run = NativeExternalRun::start(start, &[]).ok().unwrap();
        assert!(run.poll().is_none());
        run.cancel();
        run.cancel();
        assert!(matches!(run.poll(), Some(Err(NativeExit::Cancelled))));
        let shared = SHARED.with(|slot| slot.borrow().clone()).unwrap();
        assert!(shared.lock().unwrap().cancelled);
        shared.lock().unwrap().waker.as_ref().unwrap().wake();
    }

    #[test]
    fn a_refused_or_panicking_start_ends_with_a_defect() {
        assert!(matches!(
            NativeExternalRun::start(refuse, &[]).err(),
            Some(NativeExit::Defect(_))
        ));
        assert!(matches!(
            NativeExternalRun::start(explode, &[]).err(),
            Some(NativeExit::Defect(_))
        ));
    }

    // A task whose worker thread produces plain data; `poll` turns it into a
    // value on the scheduler's thread, as a provider bridge does.
    struct Worker {
        result: Arc<Mutex<Option<Result<i64, &'static str>>>>,
        cancel: Arc<std::sync::atomic::AtomicBool>,
        worker: Option<std::thread::JoinHandle<()>>,
    }

    impl NativeExternalTask for Worker {
        fn poll(&mut self) -> Option<NativeOutcome> {
            let result = self.result.lock().unwrap().take()?;
            if let Some(worker) = self.worker.take() {
                worker.join().unwrap();
            }
            Some(match result {
                Ok(value) => Ok(V::Int(value)),
                Err("cancelled") => Err(NativeExit::Cancelled),
                Err(message) => Err(NativeExit::defects(vec![message.into()])),
            })
        }
        fn cancel(&mut self) {
            self.cancel.store(true, std::sync::atomic::Ordering::SeqCst);
        }
    }

    impl Drop for Worker {
        fn drop(&mut self) {
            self.cancel();
            if let Some(worker) = self.worker.take() {
                let _ = worker.join();
            }
        }
    }

    // Captures: Int milliseconds before the worker answers 42, or a
    // negative Int to wait until cancelled.
    fn worker(
        captures: &[V],
        waker: NativeWaker,
    ) -> Result<Box<dyn NativeExternalTask>, NativeExit> {
        let [V::Int(delay)] = captures else {
            panic!("worker delay")
        };
        let delay = *delay;
        let result = Arc::new(Mutex::new(None));
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (slot, flag) = (result.clone(), cancel.clone());
        let worker = std::thread::spawn(move || {
            let answer = if delay >= 0 {
                std::thread::sleep(std::time::Duration::from_millis(delay as u64));
                Ok(42)
            } else {
                while !flag.load(std::sync::atomic::Ordering::SeqCst) {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                Err("cancelled")
            };
            *slot.lock().unwrap() = Some(answer);
            waker.wake();
        });
        Ok(Box::new(Worker {
            result,
            cancel,
            worker: Some(worker),
        }))
    }

    #[test]
    fn the_scheduler_waits_for_a_worker_and_resumes_with_its_value() {
        let plan = native_external_effect(worker, vec![V::Int(20)]);
        let mut context = NativeContext::default();
        assert!(matches!(context.root(plan.clone()), Ok(V::Int(42))));
        // The effect is cold: running it again starts another task.
        assert!(matches!(
            NativeContext::default().root(plan),
            Ok(V::Int(42))
        ));
    }

    #[test]
    fn losing_a_race_cancels_the_task_and_waits_for_it_to_settle() {
        let plan = native_race(
            native_external_effect(worker, vec![V::Int(-1)]),
            V::leaf(vec![], |_, _| Ok(V::Int(7))),
        );
        assert!(matches!(NativeContext::default().root(plan), Ok(V::Int(7))));
    }

    #[test]
    fn a_cancelled_context_does_not_start_the_task() {
        let mut cancelled = NativeContext {
            cancelled: true,
            ..NativeContext::default()
        };
        assert!(matches!(
            cancelled.root(native_external_effect(refuse, vec![])),
            Err(NativeExit::Cancelled)
        ));
    }

    #[test]
    fn a_refused_start_ends_the_effect_with_its_defect() {
        assert!(matches!(
            NativeContext::default().root(native_external_effect(refuse, vec![])),
            Err(NativeExit::Defect(_))
        ));
    }

    #[test]
    fn a_task_ready_at_start_needs_no_wake() {
        // `start` returns a ready task and never wakes the scheduler.
        let plan = native_external_effect(start, vec![V::Int(41)]);
        assert!(matches!(
            NativeContext::default().root(plan),
            Ok(V::Int(42))
        ));
    }

    #[test]
    fn a_task_cancelled_at_once_needs_no_wake() {
        // Fork a task that never wakes the scheduler and interrupt it at
        // once: its cancel makes it ready, and nothing else is runnable.
        let plan = V::bind(
            native_operation(
                "std/effect::fork",
                vec![native_external_effect(start, vec![])],
            ),
            V::fun(vec![], |_, fiber| {
                native_operation("std/effect::interrupt", vec![fiber])
            }),
        );
        assert!(matches!(NativeContext::default().root(plan), Ok(V::Unit)));
    }
}
