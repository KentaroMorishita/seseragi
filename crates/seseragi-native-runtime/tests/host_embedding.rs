//! A Rust host that drives embedded runtimes (spec 11.14).

use seseragi_native_runtime::*;
use std::{
    future::Future,
    pin::pin,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
    task::{Context, Poll, Wake, Waker},
    thread,
    time::{Duration, Instant},
};

fn start() -> HostRuntime {
    HostRuntime::start(true, || {}).unwrap()
}

fn int(value: V) -> i64 {
    match value {
        V::Int(value) => value,
        _ => panic!("expected Int"),
    }
}

fn text(value: V) -> String {
    native_text(&value).to_owned()
}

fn succeed(value: V) -> V {
    native_operation("effect.succeed", vec![value])
}

fn sleep(milliseconds: u64) -> V {
    let duration = native_clock_duration_from_parts(
        milliseconds / 1_000,
        (milliseconds % 1_000) as u32 * 1_000_000,
    )
    .unwrap();
    native_clock_operation("std/clock::sleep", vec![duration])
}

fn then_int(first: V, value: i64) -> V {
    V::bind(
        first,
        V::fun(vec![V::Int(value)], |c, _| succeed(c[0].clone())),
    )
}

fn add_one(runtime: &HostRuntime, value: i64) -> HostInvocation<i64, String> {
    runtime.invoke(move || succeed(V::Int(value + 1)), int, text)
}

fn forever(runtime: &HostRuntime) -> HostInvocation<i64, String> {
    runtime.invoke(|| then_int(sleep(60_000), 1), int, text)
}

struct Unpark(thread::Thread);

impl Wake for Unpark {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

fn block_on<F: Future>(future: F) -> F::Output {
    let waker = Waker::from(Arc::new(Unpark(thread::current())));
    let mut future = pin!(future);
    loop {
        match future.as_mut().poll(&mut Context::from_waker(&waker)) {
            Poll::Ready(value) => return value,
            Poll::Pending => thread::park(),
        }
    }
}

#[test]
fn an_invocation_reports_success_failure_and_defect_apart() {
    let runtime = start();
    assert_eq!(add_one(&runtime, 41).wait(), Ok(HostOutcome::Success(42)));
    let failed = runtime.invoke(
        || native_operation("effect.fail", vec![V::text("full")]),
        int,
        text,
    );
    assert_eq!(block_on(failed), Ok(HostOutcome::Failure("full".into())));
    let defects: [fn() -> V; 2] = [
        || panic!("while building"),
        || {
            V::bind(
                succeed(V::Unit),
                V::fun(vec![], |_, _| panic!("while running")),
            )
        },
    ];
    for (start, message) in defects.into_iter().zip(["while building", "while running"]) {
        let Ok(HostOutcome::Defect(defect)) = runtime.invoke(start, int, text).wait() else {
            panic!("expected a defect")
        };
        assert_eq!(defect.messages, [message]);
    }
    // A Defect ends only its own invocation, also when a result does not
    // convert.
    let Ok(HostOutcome::Defect(_)) = runtime.invoke(|| succeed(V::text("no")), int, text).wait()
    else {
        panic!("expected a defect")
    };
    assert_eq!(add_one(&runtime, 1).wait(), Ok(HostOutcome::Success(2)));
    runtime.close().wait().unwrap();
}

#[test]
fn invocations_overlap_and_cancel_one_at_a_time() {
    let runtime = start();
    let started = Instant::now();
    let slow = (0..20)
        .map(|value| runtime.invoke(move || then_int(sleep(200), value), int, text))
        .collect::<Vec<_>>();
    let cancelled = forever(&runtime);
    let canceller = cancelled.canceller();
    thread::spawn(move || canceller.cancel()).join().unwrap();
    assert_eq!(cancelled.wait(), Ok(HostOutcome::Cancelled));
    for (value, invocation) in slow.into_iter().enumerate() {
        assert_eq!(invocation.wait(), Ok(HostOutcome::Success(value as i64)));
    }
    assert!(started.elapsed() < Duration::from_secs(3));
    runtime.close().wait().unwrap();
}

static CLEANED: AtomicUsize = AtomicUsize::new(0);

#[test]
fn a_dropped_invocation_is_cancelled_and_a_detached_one_continues() {
    fn guarded(milliseconds: u64) -> V {
        native_operation(
            "std/effect::onCancel",
            vec![
                V::leaf(vec![], |_, _| {
                    CLEANED.fetch_add(1, Ordering::SeqCst);
                    Ok(V::Unit)
                }),
                then_int(sleep(milliseconds), 1),
            ],
        )
    }
    let runtime = start();
    let dropped = runtime.invoke(|| guarded(60_000), int, text);
    // The next answer shows that the first invocation has taken its turn.
    assert_eq!(add_one(&runtime, 0).wait(), Ok(HostOutcome::Success(1)));
    drop(dropped);
    let deadline = Instant::now() + Duration::from_secs(20);
    while CLEANED.load(Ordering::SeqCst) == 0 {
        assert!(
            Instant::now() < deadline,
            "the invocation was not cancelled"
        );
        thread::sleep(Duration::from_millis(5));
    }
    let (sender, receiver) = std::sync::mpsc::channel();
    runtime
        .invoke(
            || then_int(sleep(50), 7),
            move |value| sender.send(int(value)).unwrap(),
            text,
        )
        .detach();
    assert_eq!(receiver.recv_timeout(Duration::from_secs(20)), Ok(7));
    runtime.close().wait().unwrap();
}

#[test]
fn closing_cancels_the_running_invocations_and_refuses_new_ones() {
    let runtime = start();
    let running = (0..3).map(|_| forever(&runtime)).collect::<Vec<_>>();
    let first = runtime.close();
    assert_eq!(add_one(&runtime, 1).wait(), Err(HostInvokeError::Closed));
    assert_eq!(first.wait(), Ok(()));
    for invocation in running {
        assert_eq!(invocation.wait(), Ok(HostOutcome::Cancelled));
    }
    // A later call reports the same result.
    assert_eq!(block_on(runtime.close()), Ok(()));
    // Dropping the handle closes the runtime too.
    let dropped = start();
    let invocation = forever(&dropped);
    drop(dropped);
    assert_eq!(invocation.wait(), Ok(HostOutcome::Cancelled));
}

#[test]
fn a_cancellation_that_races_with_success_gives_one_outcome() {
    let runtime = start();
    let (mut finished, mut cancelled) = (0, 0);
    for round in 0..2_000 {
        let invocation = add_one(&runtime, round);
        let canceller = invocation.canceller();
        if round % 2 == 0 {
            thread::yield_now();
        }
        canceller.cancel();
        match block_on(invocation) {
            Ok(HostOutcome::Success(value)) => {
                assert_eq!(value, round + 1);
                finished += 1;
            }
            Ok(HostOutcome::Cancelled) => cancelled += 1,
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(finished + cancelled, 2_000);
    runtime.close().wait().unwrap();
}

#[test]
fn many_host_threads_never_miss_a_wake() {
    let runtime = Arc::new(start());
    let hosts = (0..8)
        .map(|host| {
            let runtime = runtime.clone();
            thread::spawn(move || {
                for call in 0..1_000 {
                    let value = host * 1_000 + call;
                    let invocation = add_one(&runtime, value);
                    let outcome = if call % 2 == 0 {
                        block_on(invocation)
                    } else {
                        invocation.wait()
                    };
                    assert_eq!(outcome, Ok(HostOutcome::Success(value + 1)));
                }
            })
        })
        .collect::<Vec<_>>();
    for host in hosts {
        host.join().unwrap();
    }
    runtime.close().wait().unwrap();
}

#[test]
fn runtimes_keep_their_own_globals_and_providers() {
    struct Ready(i64);
    impl NativeExternalTask for Ready {
        fn poll(&mut self) -> Option<NativeOutcome> {
            Some(Ok(V::Int(self.0)))
        }
        fn cancel(&mut self) {}
    }
    fn random(runtime: &HostRuntime) -> i64 {
        let invocation: HostInvocation<i64, String> = runtime.invoke(
            || native_random_operation("std/random::nextInt", vec![V::Unit]),
            int,
            text,
        );
        match invocation.wait() {
            Ok(HostOutcome::Success(value)) => value,
            other => panic!("{other:?}"),
        }
    }
    let built_in = HostRuntime::start(false, || set_global(0, V::Int(1))).unwrap();
    let external = HostRuntime::start(false, || {
        set_global(0, V::Int(2));
        native_use_external_random(|_, _| Ok(Box::new(Ready(-5))));
    })
    .unwrap();
    for (runtime, global) in [(&built_in, 1), (&external, 2)] {
        let read: HostInvocation<i64, String> =
            runtime.invoke(|| succeed(get_global(0)), int, text);
        assert_eq!(read.wait(), Ok(HostOutcome::Success(global)));
    }
    assert_eq!(random(&external), -5);
    assert!((0..100).any(|_| random(&built_in) != -5));
    external.close().wait().unwrap();
    // A closed runtime leaves nothing behind for the next one.
    let again = HostRuntime::start(false, || set_global(0, V::Int(3))).unwrap();
    let read: HostInvocation<i64, String> = again.invoke(|| succeed(get_global(0)), int, text);
    assert_eq!(read.wait(), Ok(HostOutcome::Success(3)));
}

#[test]
fn deep_recursion_is_a_defect_and_a_failed_start_reports_its_cause() {
    // Large frames reach the limit in few calls, so unwinding stays short.
    fn descend(depth: u64) -> u64 {
        native_stack_guard(None);
        let frame = std::hint::black_box([depth; 8 * 1024]);
        if frame[0] == u64::MAX {
            return 0;
        }
        descend(depth + 1) + std::hint::black_box(&frame)[1]
    }
    let runtime = start();
    let deep = runtime.invoke(|| succeed(V::Int(descend(0) as i64)), int, text);
    let Ok(HostOutcome::Defect(defect)) = deep.wait() else {
        panic!("expected a defect")
    };
    assert_eq!(defect.to_string(), "Maximum call stack size exceeded.");
    assert_eq!(add_one(&runtime, 1).wait(), Ok(HostOutcome::Success(2)));
    let refused = HostRuntime::start(false, || panic!("no global")).err();
    assert_eq!(refused.unwrap().messages, ["no global"]);
}

#[test]
fn waiting_on_the_runtime_thread_is_refused() {
    let runtime = Arc::new(start());
    let inner = runtime.clone();
    let outcome = runtime.invoke(
        move || {
            assert_eq!(
                add_one(&inner, 1).wait(),
                Err(HostInvokeError::RuntimeThread)
            );
            assert!(inner.close().wait().is_err());
            succeed(V::Int(1))
        },
        int,
        text,
    );
    // The inner call to `close` cancels this invocation or lets it end.
    assert!(matches!(
        outcome.wait(),
        Ok(HostOutcome::Success(1) | HostOutcome::Cancelled)
    ));
}

#[test]
fn a_failed_start_and_a_close_report_what_cleanup_raised() {
    fn ends() {
        native_host_on_end(|| panic!("registered first"));
        native_host_on_end(|| panic!("registered last"));
    }
    // The cause that stopped the start comes first, and the cleanup follows it
    // in the reverse order of the registrations.
    let failed = HostRuntime::start(false, || {
        ends();
        panic!("start");
    });
    assert_eq!(
        failed.err().unwrap().messages,
        ["start", "registered last", "registered first"]
    );
    let runtime = HostRuntime::start(false, ends).unwrap();
    assert_eq!(
        runtime.close().wait().unwrap_err().messages,
        ["registered last", "registered first"]
    );
}

/// Counts its drops.
struct Tracked(Arc<AtomicUsize>);

impl Drop for Tracked {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

#[test]
fn a_ref_cycle_that_an_end_lets_go_of_is_collected() {
    let drops = Arc::new(AtomicUsize::new(0));
    let tracked = Tracked(drops.clone());
    let runtime = HostRuntime::start(true, move || {
        let cell = V::reference(V::Unit);
        cell.write_reference(V::Array(Shared::new(vec![
            cell.clone(),
            V::host_object("Tracked", Box::new(tracked)),
        ])));
        native_host_on_end(move || drop(cell));
    })
    .unwrap();
    assert_eq!(drops.load(Ordering::SeqCst), 0);
    runtime.close().wait().unwrap();
    assert_eq!(drops.load(Ordering::SeqCst), 1);
}
