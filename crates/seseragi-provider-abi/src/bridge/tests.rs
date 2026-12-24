use super::*;
use crate::{Completer, Outcome, Provider, ProviderError, Registration, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

fn outcome(provider: &Provider, operation: &str) -> CallOutcome {
    start_call(provider, operation, Value::Unit).unwrap().wait()
}

#[test]
fn returned_results_become_success_failure_or_defect() {
    let provider = Provider::new()
        .one_shot("ok", |_, _| Ok(Outcome::Success(Value::Bool(true))).into())
        .one_shot("fail", |_, _| {
            Ok(Outcome::Failure(Value::String("busy".into()))).into()
        })
        .one_shot("error", |_, _| {
            Err(ProviderError::with_source(
                "host failed",
                std::io::Error::other("disk"),
            ))
            .into()
        })
        .one_shot("panic", |_, _| panic!("boom"));
    assert!(matches!(
        outcome(&provider, "ok"),
        CallOutcome::Success(Value::Bool(true))
    ));
    assert!(matches!(
        outcome(&provider, "fail"),
        CallOutcome::Failure(_)
    ));
    let CallOutcome::Defect(defect) = outcome(&provider, "error") else {
        panic!()
    };
    assert_eq!(defect.stage, Stage::Call);
    assert_eq!(defect.message, "host failed");
    let cause = defect.cause.unwrap();
    assert_eq!(cause.source().unwrap().to_string(), "disk");
    let CallOutcome::Defect(defect) = outcome(&provider, "panic") else {
        panic!()
    };
    assert_eq!(defect.cause.unwrap().to_string(), "boom");
    assert_eq!(
        start_call(&provider, "missing", Value::Unit).err(),
        Some(StartError::NoHandler("missing".into()))
    );
}

#[test]
fn a_completer_finishes_the_call_from_another_thread_exactly_once() {
    let provider = Provider::new().one_shot("later", |input, call| {
        let completer = call.completer().unwrap();
        assert!(call.completer().is_none());
        std::thread::spawn(move || completer.complete(Ok(Outcome::Success(input))));
        Completion::Pending
    });
    let call = start_call(&provider, "later", Value::Int(7)).unwrap();
    assert!(matches!(call.wait(), CallOutcome::Success(Value::Int(7))));

    let kept: Arc<Mutex<Option<Completer>>> = Arc::default();
    let slot = Arc::clone(&kept);
    let provider = Provider::new().one_shot("twice", move |_, call| {
        *slot.lock().unwrap() = call.completer();
        Ok(Outcome::Success(Value::Unit)).into()
    });
    let call = start_call(&provider, "twice", Value::Unit).unwrap();
    kept.lock()
        .unwrap()
        .take()
        .unwrap()
        .complete(Ok(Outcome::Success(Value::Bool(false))));
    assert_eq!(call.protocol_violations(), 1);
    assert!(matches!(call.wait(), CallOutcome::Success(Value::Unit)));
}

#[test]
fn a_dropped_completer_or_a_pending_handler_without_one_is_a_defect() {
    let provider = Provider::new()
        .one_shot("dropped", |_, call| {
            drop(call.completer());
            Completion::Pending
        })
        .one_shot("pending", |_, _| Completion::Pending);
    for operation in ["dropped", "pending"] {
        let CallOutcome::Defect(defect) = outcome(&provider, operation) else {
            panic!("{operation}")
        };
        assert_eq!(defect.stage, Stage::Call, "{operation}");
    }
}

#[test]
fn cancellation_wins_once_and_late_results_are_discarded() {
    let hooks = Arc::new(AtomicUsize::new(0));
    let kept: Arc<Mutex<Option<Completer>>> = Arc::default();
    let (count, slot) = (Arc::clone(&hooks), Arc::clone(&kept));
    let provider = Provider::new().resource("open", move |_, call| {
        let count = Arc::clone(&count);
        call.on_cancel(move || {
            count.fetch_add(1, Ordering::SeqCst);
        });
        *slot.lock().unwrap() = call.completer();
        Completion::Pending
    });
    let call = start_call(&provider, "open", Value::Unit).unwrap();
    call.cancel();
    call.cancel();
    assert_eq!(hooks.load(Ordering::SeqCst), 1);
    assert!(matches!(call.try_outcome(), Some(CallOutcome::Cancelled)));
    kept.lock()
        .unwrap()
        .take()
        .unwrap()
        .complete(Ok(Outcome::Success(Value::Handle(HandleToken::new(3_u8)))));
    let late = call.take_late_handles();
    assert_eq!(late.len(), 1);
    assert_eq!(late[0].get::<u8>(), Some(&3));
    assert_eq!(call.protocol_violations(), 0);
}

#[test]
fn cancellation_after_the_result_changes_nothing() {
    let hooks = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&hooks);
    let provider = Provider::new().one_shot("now", move |_, call| {
        let count = Arc::clone(&count);
        call.on_cancel(move || {
            count.fetch_add(1, Ordering::SeqCst);
        });
        Ok(Outcome::Success(Value::Unit)).into()
    });
    let call = start_call(&provider, "now", Value::Unit).unwrap();
    call.cancel();
    assert_eq!(hooks.load(Ordering::SeqCst), 0);
    assert!(matches!(call.wait(), CallOutcome::Success(Value::Unit)));
}

#[test]
fn subscriptions_queue_registration_events_and_end_once() {
    let demanded = Arc::new(AtomicUsize::new(0));
    let detached = Arc::new(AtomicUsize::new(0));
    let (demand, detach) = (Arc::clone(&demanded), Arc::clone(&detached));
    let kept: Arc<Mutex<Option<crate::Sink>>> = Arc::default();
    let slot = Arc::clone(&kept);
    let provider = Provider::new().subscription("events", move |_, sink| {
        assert!(sink.next(Value::Int(1)));
        *slot.lock().unwrap() = Some(sink);
        let (demand, detach) = (Arc::clone(&demand), Arc::clone(&detach));
        Ok(Registration::new(
            move |count| {
                demand.fetch_add(count as usize, Ordering::SeqCst);
            },
            move || {
                detach.fetch_add(1, Ordering::SeqCst);
            },
        ))
    });
    let subscription = start_subscription(&provider, "events", Value::Unit, 1)
        .unwrap()
        .unwrap();
    subscription.demand(2);
    assert_eq!(demanded.load(Ordering::SeqCst), 2);
    let sink = kept.lock().unwrap().take().unwrap();
    assert!(sink.next(Value::Int(2)));
    assert!(sink.complete());
    assert!(!sink.next(Value::Int(3)));
    assert!(!sink.failure(Value::Unit));
    assert!(matches!(
        subscription.next(),
        Some(Event::Next(Value::Int(1)))
    ));
    assert!(matches!(
        subscription.next(),
        Some(Event::Next(Value::Int(2)))
    ));
    assert!(matches!(subscription.next(), Some(Event::Complete)));
    assert!(subscription.next().is_none());
    assert_eq!(subscription.late_events(), 2);
    subscription.unsubscribe().unwrap();
    subscription.unsubscribe().unwrap();
    assert_eq!(detached.load(Ordering::SeqCst), 1);
}

#[test]
fn a_failed_registration_is_a_defect() {
    let provider = Provider::new()
        .subscription("refused", |_, sink| {
            sink.next(Value::Unit);
            Err(ProviderError::new("host refused"))
        })
        .subscription("panicked", |_, _| panic!("no host"));
    for operation in ["refused", "panicked"] {
        let defect = start_subscription(&provider, operation, Value::Unit, 1)
            .unwrap()
            .err()
            .unwrap();
        assert_eq!(defect.stage, Stage::Call, "{operation}");
    }
}

#[test]
fn handles_go_back_only_to_their_owner() {
    let handle = OwnedHandle::new(
        HandleToken::new(9_u32),
        "acme/fs#filesystem",
        "std/fs::FileSystem",
        "std/fs::FileHandle",
    );
    let Value::Handle(token) = handle
        .pass_to(
            "acme/fs#filesystem",
            "std/fs::FileSystem",
            "std/fs::FileHandle",
        )
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(token.get::<u32>(), Some(&9));
    for (provider, service, handle_type) in [
        (
            "other#filesystem",
            "std/fs::FileSystem",
            "std/fs::FileHandle",
        ),
        (
            "acme/fs#filesystem",
            "std/http::HttpClient",
            "std/fs::FileHandle",
        ),
        (
            "acme/fs#filesystem",
            "std/fs::FileSystem",
            "std/fs::DirectoryHandle",
        ),
    ] {
        assert_eq!(
            handle.pass_to(provider, service, handle_type).err(),
            Some(HandleError::WrongOwner)
        );
    }
}

#[test]
fn unsubscribing_after_the_producer_ended_keeps_its_terminal() {
    let kept: Arc<Mutex<Option<crate::Sink>>> = Arc::default();
    let slot = Arc::clone(&kept);
    let provider = Provider::new().subscription("events", move |_, sink| {
        *slot.lock().unwrap() = Some(sink);
        Ok(Registration::new(|_| {}, || {}))
    });
    let subscription = start_subscription(&provider, "events", Value::Unit, 1)
        .unwrap()
        .unwrap();
    let sink = kept.lock().unwrap().take().unwrap();
    sink.next(Value::Int(1));
    sink.complete();
    subscription.unsubscribe().unwrap();
    assert!(matches!(
        subscription.next(),
        Some(Event::Next(Value::Int(1)))
    ));
    assert!(matches!(subscription.next(), Some(Event::Complete)));
    assert!(subscription.next().is_none());

    // Before the producer ends, unsubscribing discards what was queued.
    let kept: Arc<Mutex<Option<crate::Sink>>> = Arc::default();
    let slot = Arc::clone(&kept);
    let provider = Provider::new().subscription("events", move |_, sink| {
        *slot.lock().unwrap() = Some(sink);
        Ok(Registration::new(|_| {}, || {}))
    });
    let subscription = start_subscription(&provider, "events", Value::Unit, 1)
        .unwrap()
        .unwrap();
    let sink = kept.lock().unwrap().take().unwrap();
    sink.next(Value::Int(1));
    subscription.unsubscribe().unwrap();
    assert!(subscription.next().is_none());
    assert!(!sink.complete());
    assert_eq!(subscription.late_events(), 1);
}

#[test]
fn a_sink_kept_by_a_failed_registration_is_closed() {
    let kept: Arc<Mutex<Option<crate::Sink>>> = Arc::default();
    let slot = Arc::clone(&kept);
    let provider = Provider::new().subscription("partial", move |_, sink| {
        sink.next(Value::Unit);
        *slot.lock().unwrap() = Some(sink);
        Err(ProviderError::new("host refused"))
    });
    assert!(start_subscription(&provider, "partial", Value::Unit, 1)
        .unwrap()
        .is_err());
    let sink = kept.lock().unwrap().take().unwrap();
    assert!(!sink.next(Value::Unit));
    assert!(!sink.complete());
}

#[test]
fn a_panic_wins_over_the_completer_its_unwind_drops() {
    let provider = Provider::new().one_shot("held", |_, call| {
        let _completer = call.completer().unwrap();
        panic!("held a completer")
    });
    let CallOutcome::Defect(defect) = outcome(&provider, "held") else {
        panic!()
    };
    assert_eq!(defect.message, "the provider panicked");
    assert_eq!(defect.cause.unwrap().to_string(), "held a completer");
}

#[test]
fn a_panic_keeps_its_payload_as_the_cause() {
    let provider = Provider::new().one_shot("typed", |_, _| std::panic::panic_any(42_u16));
    let CallOutcome::Defect(defect) = outcome(&provider, "typed") else {
        panic!()
    };
    let cause = defect.cause.unwrap();
    let cause = cause.downcast_ref::<PanicCause>().unwrap();
    assert_eq!(
        cause.take_payload().unwrap().downcast_ref::<u16>(),
        Some(&42)
    );
}

#[test]
fn a_late_defect_after_cancellation_stays_as_a_note() {
    let kept: Arc<Mutex<Option<Completer>>> = Arc::default();
    let slot = Arc::clone(&kept);
    let provider = Provider::new().one_shot("slow", move |_, call| {
        *slot.lock().unwrap() = call.completer();
        Completion::Pending
    });
    let call = start_call(&provider, "slow", Value::Unit).unwrap();
    call.cancel();
    kept.lock()
        .unwrap()
        .take()
        .unwrap()
        .complete(Err(ProviderError::new("host failed late")));
    assert!(matches!(call.try_outcome(), Some(CallOutcome::Cancelled)));
    let late = call.take_late_defects();
    assert_eq!(late.len(), 1);
    assert_eq!(late[0].message, "host failed late");
    assert!(call.take_late_defects().is_empty());
}

#[test]
fn a_hook_registered_after_a_result_won_never_runs() {
    let ran = Arc::new(AtomicUsize::new(0));
    let kept: Arc<Mutex<Option<(crate::Call, Completer)>>> = Arc::default();
    let slot = Arc::clone(&kept);
    let provider = Provider::new().one_shot("late-hook", move |_, call| {
        let completer = call.completer().unwrap();
        *slot.lock().unwrap() = Some((call, completer));
        Completion::Pending
    });
    let pending = start_call(&provider, "late-hook", Value::Unit).unwrap();
    let (call, completer) = kept.lock().unwrap().take().unwrap();
    completer.complete(Ok(Outcome::Success(Value::Unit)));
    pending.cancel();
    let count = Arc::clone(&ran);
    call.on_cancel(move || {
        count.fetch_add(1, Ordering::SeqCst);
    });
    assert_eq!(ran.load(Ordering::SeqCst), 0);
    assert!(matches!(pending.wait(), CallOutcome::Success(Value::Unit)));
}

#[test]
fn a_completer_dropped_after_cancellation_is_a_late_note() {
    let kept: Arc<Mutex<Option<Completer>>> = Arc::default();
    let slot = Arc::clone(&kept);
    let provider = Provider::new().one_shot("abandon", move |_, call| {
        *slot.lock().unwrap() = call.completer();
        Completion::Pending
    });
    let call = start_call(&provider, "abandon", Value::Unit).unwrap();
    call.cancel();
    drop(kept.lock().unwrap().take());
    assert!(matches!(call.try_outcome(), Some(CallOutcome::Cancelled)));
    assert_eq!(call.take_late_defects().len(), 1);
}

#[test]
fn dropping_a_live_subscription_detaches_and_closes_the_sink() {
    let detached = Arc::new(AtomicUsize::new(0));
    let kept: Arc<Mutex<Option<crate::Sink>>> = Arc::default();
    let (detach, slot) = (Arc::clone(&detached), Arc::clone(&kept));
    let provider = Provider::new().subscription("events", move |_, sink| {
        *slot.lock().unwrap() = Some(sink);
        let detach = Arc::clone(&detach);
        Ok(Registration::new(
            |_| {},
            move || {
                detach.fetch_add(1, Ordering::SeqCst);
            },
        ))
    });
    let subscription = start_subscription(&provider, "events", Value::Unit, 1)
        .unwrap()
        .unwrap();
    drop(subscription);
    assert_eq!(detached.load(Ordering::SeqCst), 1);
    assert!(!kept.lock().unwrap().take().unwrap().next(Value::Unit));
}

#[test]
fn demand_stops_once_the_subscription_closes() {
    let demanded = Arc::new(AtomicUsize::new(0));
    let kept: Arc<Mutex<Option<crate::Sink>>> = Arc::default();
    let (demand, slot) = (Arc::clone(&demanded), Arc::clone(&kept));
    let provider = Provider::new().subscription("events", move |_, sink| {
        *slot.lock().unwrap() = Some(sink);
        let demand = Arc::clone(&demand);
        Ok(Registration::new(
            move |count| {
                demand.fetch_add(count as usize, Ordering::SeqCst);
            },
            || {},
        ))
    });
    let subscription = start_subscription(&provider, "events", Value::Unit, 0)
        .unwrap()
        .unwrap();
    subscription.demand(0);
    subscription.demand(1);
    kept.lock().unwrap().take().unwrap().complete();
    subscription.demand(1);
    assert_eq!(demanded.load(Ordering::SeqCst), 1);

    let open = start_subscription(&provider, "events", Value::Unit, 0)
        .unwrap()
        .unwrap();
    open.unsubscribe().unwrap();
    open.demand(1);
    assert_eq!(demanded.load(Ordering::SeqCst), 1);
    subscription.unsubscribe().unwrap();
}

#[test]
fn values_beyond_demand_end_the_subscription_with_a_protocol_defect() {
    let kept: Arc<Mutex<Option<crate::Sink>>> = Arc::default();
    let slot = Arc::clone(&kept);
    let provider = Provider::new().subscription("fast", move |_, sink| {
        *slot.lock().unwrap() = Some(sink);
        Ok(Registration::new(|_| {}, || {}))
    });
    let subscription = start_subscription(&provider, "fast", Value::Unit, 1)
        .unwrap()
        .unwrap();
    let sink = kept.lock().unwrap().take().unwrap();
    assert!(sink.next(Value::Int(1)));
    assert!(!sink.next(Value::Int(2)));
    assert_eq!(subscription.protocol_violations(), 1);
    assert!(matches!(subscription.next(), Some(Event::Defect(_))));
    assert!(subscription.next().is_none());
    assert!(!sink.next(Value::Int(3)));
}

#[test]
fn a_failure_takes_priority_over_undelivered_values() {
    let kept: Arc<Mutex<Option<crate::Sink>>> = Arc::default();
    let slot = Arc::clone(&kept);
    let provider = Provider::new().subscription("events", move |_, sink| {
        *slot.lock().unwrap() = Some(sink);
        Ok(Registration::new(|_| {}, || {}))
    });
    let subscription = start_subscription(&provider, "events", Value::Unit, 4)
        .unwrap()
        .unwrap();
    let sink = kept.lock().unwrap().take().unwrap();
    sink.next(Value::Int(1));
    sink.failure(Value::String("reset".into()));
    assert!(matches!(subscription.next(), Some(Event::Failure(_))));
    assert!(subscription.next().is_none());
}

#[test]
fn panicking_demand_and_unsubscribe_callbacks_are_contained() {
    let provider = Provider::new().subscription("fragile", |_, _| {
        Ok(Registration::new(
            |_| panic!("demand failed"),
            || panic!("detach failed"),
        ))
    });
    let subscription = start_subscription(&provider, "fragile", Value::Unit, 0)
        .unwrap()
        .unwrap();
    subscription.demand(1);
    let Some(Event::Defect(error)) = subscription.next() else {
        panic!()
    };
    assert_eq!(error.message(), "the provider's demand callback panicked");
    let defect = subscription.unsubscribe().unwrap_err();
    assert_eq!(defect.message, "the provider panicked");
    assert_eq!(defect.cause.unwrap().to_string(), "detach failed");
}

#[test]
fn a_hook_registered_after_cancellation_still_runs_once() {
    let ran = Arc::new(AtomicUsize::new(0));
    let kept: Arc<Mutex<Option<(crate::Call, Completer)>>> = Arc::default();
    let slot = Arc::clone(&kept);
    let provider = Provider::new().one_shot("async-hook", move |_, call| {
        let completer = call.completer().unwrap();
        *slot.lock().unwrap() = Some((call, completer));
        Completion::Pending
    });
    let pending = start_call(&provider, "async-hook", Value::Unit).unwrap();
    pending.cancel();
    let (call, completer) = kept.lock().unwrap().take().unwrap();
    for _ in 0..2 {
        let count = Arc::clone(&ran);
        call.on_cancel(move || {
            count.fetch_add(1, Ordering::SeqCst);
        });
    }
    assert_eq!(ran.load(Ordering::SeqCst), 1);
    drop(completer);
    assert!(matches!(pending.wait(), CallOutcome::Cancelled));
}

#[test]
fn a_blocked_handler_can_be_cancelled_through_its_prepared_call() {
    let (unblock, blocked) = std::sync::mpsc::channel::<()>();
    let blocked = Mutex::new(blocked);
    let provider = Provider::new().one_shot("block", move |_, call| {
        let unblock = unblock.clone();
        call.on_cancel(move || {
            let _ = unblock.send(());
        });
        blocked.lock().unwrap().recv().unwrap();
        Ok(Outcome::Failure(Value::String("aborted".into()))).into()
    });
    let (pending, runner) = prepare_call(&provider, "block").unwrap();
    let worker = std::thread::spawn(move || runner.run(Value::Unit));
    while !pending.is_settled() {
        pending.cancel();
        if matches!(pending.try_outcome(), Some(CallOutcome::Cancelled)) {
            break;
        }
    }
    pending.wait_settled();
    worker.join().unwrap();
    assert!(matches!(pending.wait(), CallOutcome::Cancelled));
}

#[test]
fn a_late_resource_success_stays_observable_after_the_outcome() {
    let kept: Arc<Mutex<Option<Completer>>> = Arc::default();
    let slot = Arc::clone(&kept);
    let provider = Provider::new().resource("open", move |_, call| {
        *slot.lock().unwrap() = call.completer();
        Completion::Pending
    });
    let pending = start_call(&provider, "open", Value::Unit).unwrap();
    pending.cancel();
    assert!(matches!(pending.wait(), CallOutcome::Cancelled));
    assert!(!pending.is_settled());
    let completer = kept.lock().unwrap().take().unwrap();
    let worker = std::thread::spawn(move || {
        completer.complete(Ok(Outcome::Success(Value::Handle(HandleToken::new(
            "file",
        )))))
    });
    pending.wait_settled();
    worker.join().unwrap();
    assert_eq!(pending.take_late_handles()[0].get::<&str>(), Some(&"file"));
}

#[test]
fn the_unused_initial_demand_reaches_a_pull_source() {
    let demanded: Arc<Mutex<Vec<u64>>> = Arc::default();
    let record = Arc::clone(&demanded);
    let provider = Provider::new().subscription("pull", move |_, sink| {
        sink.next(Value::Int(0));
        let record = Arc::clone(&record);
        Ok(Registration::new(
            move |count| record.lock().unwrap().push(count),
            || {},
        ))
    });
    let subscription = start_subscription(&provider, "pull", Value::Unit, 3)
        .unwrap()
        .unwrap();
    assert_eq!(*demanded.lock().unwrap(), [2]);
    subscription.demand(1);
    assert_eq!(*demanded.lock().unwrap(), [2, 1]);
}

#[test]
fn settlement_waits_for_a_running_cancellation_hook() {
    let (release, released) = std::sync::mpsc::channel::<()>();
    let released = Mutex::new(Some(released));
    let provider = Provider::new().one_shot("slow-hook", move |_, call| {
        let completer = Mutex::new(call.completer());
        let released = released.lock().unwrap().take().unwrap();
        call.on_cancel(move || {
            drop(completer.lock().unwrap().take());
            released.recv().unwrap();
            panic!("cleanup failed");
        });
        Completion::Pending
    });
    let pending = Arc::new(start_call(&provider, "slow-hook", Value::Unit).unwrap());
    let canceller = {
        let pending = Arc::clone(&pending);
        std::thread::spawn(move || pending.cancel())
    };
    while !matches!(pending.try_outcome(), Some(CallOutcome::Cancelled)) {
        std::thread::yield_now();
    }
    // The completer was dropped, but the hook still runs.
    assert!(!pending.is_settled());
    release.send(()).unwrap();
    pending.wait_settled();
    canceller.join().unwrap();
    let late = pending.take_late_defects();
    assert_eq!(late.len(), 2, "{late:?}");
}

#[test]
fn settlement_waits_for_the_handler_to_return() {
    let (release, released) = std::sync::mpsc::channel::<()>();
    let released = Mutex::new(Some(released));
    let provider = Provider::new().one_shot("linger", move |_, call| {
        call.completer()
            .unwrap()
            .complete(Ok(Outcome::Success(Value::Unit)));
        released.lock().unwrap().take().unwrap().recv().unwrap();
        panic!("after completing");
    });
    let (pending, runner) = prepare_call(&provider, "linger").unwrap();
    let worker = std::thread::spawn(move || runner.run(Value::Unit));
    assert!(matches!(pending.wait(), CallOutcome::Success(Value::Unit)));
    assert!(!pending.is_settled());
    release.send(()).unwrap();
    pending.wait_settled();
    worker.join().unwrap();
    assert!(pending.is_settled());
    let late = pending.take_late_defects();
    assert_eq!(late.len(), 1);
    assert_eq!(
        late[0].cause.as_ref().unwrap().to_string(),
        "after completing"
    );
}

#[test]
fn a_runner_dropped_without_running_is_a_defect() {
    let provider = Provider::new().one_shot("never", |_, _| Completion::Pending);
    let (pending, runner) = prepare_call(&provider, "never").unwrap();
    drop(runner);
    assert!(pending.is_settled());
    assert!(matches!(pending.wait(), CallOutcome::Defect(_)));
}

#[test]
fn replacing_a_hook_that_owns_the_completer_does_not_deadlock() {
    let provider = Provider::new().one_shot("replace", |_, call| {
        let completer = call.completer().unwrap();
        call.on_cancel(move || drop(completer));
        call.on_cancel(|| {});
        Completion::Pending
    });
    let CallOutcome::Defect(defect) = outcome(&provider, "replace") else {
        panic!()
    };
    assert_eq!(defect.message, DROPPED_COMPLETER);
}

#[test]
fn a_result_retires_the_waiting_hook() {
    let call_slot: Arc<Mutex<Option<Arc<crate::Call>>>> = Arc::default();
    let slot = Arc::clone(&call_slot);
    let provider = Provider::new().one_shot("cycle", move |_, call| {
        let call = Arc::new(call);
        let completer = call.completer().unwrap();
        let held = Arc::clone(&call);
        call.on_cancel(move || {
            let _ = held.is_cancelled();
        });
        *slot.lock().unwrap() = Some(Arc::clone(&call));
        completer.complete(Ok(Outcome::Success(Value::Unit)));
        Completion::Pending
    });
    let pending = start_call(&provider, "cycle", Value::Unit).unwrap();
    assert!(matches!(pending.wait(), CallOutcome::Success(Value::Unit)));
    let call = call_slot.lock().unwrap().take().unwrap();
    // Only this test's reference remains: the hook and its clone are gone.
    assert_eq!(Arc::strong_count(&call), 1);
}

#[test]
fn every_late_handle_is_kept_and_duplicates_are_counted() {
    let kept: Arc<Mutex<Option<Completer>>> = Arc::default();
    let (go, wait) = std::sync::mpsc::channel::<()>();
    let wait = Mutex::new(wait);
    let slot = Arc::clone(&kept);
    let provider = Provider::new().resource("twice", move |_, call| {
        *slot.lock().unwrap() = call.completer();
        wait.lock().unwrap().recv().unwrap();
        Ok(Outcome::Success(Value::Handle(HandleToken::new(1_u8)))).into()
    });
    let (pending, runner) = prepare_call(&provider, "twice").unwrap();
    pending.cancel();
    let worker = std::thread::spawn(move || runner.run(Value::Unit));
    while kept.lock().unwrap().is_none() {
        std::thread::yield_now();
    }
    kept.lock()
        .unwrap()
        .take()
        .unwrap()
        .complete(Ok(Outcome::Success(Value::Handle(HandleToken::new(2_u8)))));
    go.send(()).unwrap();
    worker.join().unwrap();
    pending.wait_settled();
    assert!(matches!(pending.wait(), CallOutcome::Cancelled));
    assert_eq!(pending.protocol_violations(), 1);
    let handles = pending.take_late_handles();
    assert_eq!(
        handles
            .iter()
            .map(|handle| *handle.get::<u8>().unwrap())
            .collect::<Vec<_>>(),
        [2, 1]
    );
}

#[test]
fn settlement_waits_for_a_completer_the_handler_left_behind() {
    let (go, wait) = std::sync::mpsc::channel::<()>();
    let wait = Mutex::new(Some(wait));
    let acquirer: Arc<Mutex<Option<std::thread::JoinHandle<()>>>> = Arc::default();
    let thread = Arc::clone(&acquirer);
    let provider = Provider::new().resource("acquire", move |_, call| {
        let completer = call.completer().unwrap();
        let wait = wait.lock().unwrap().take().unwrap();
        *thread.lock().unwrap() = Some(std::thread::spawn(move || {
            wait.recv().unwrap();
            completer.complete(Ok(Outcome::Success(Value::Handle(HandleToken::new(7_u8)))));
        }));
        panic!("after handing off the completer");
    });
    let (pending, runner) = prepare_call(&provider, "acquire").unwrap();
    pending.cancel();
    runner.run(Value::Unit);
    assert!(matches!(pending.wait(), CallOutcome::Cancelled));
    assert!(!pending.is_settled());
    go.send(()).unwrap();
    pending.wait_settled();
    acquirer.lock().unwrap().take().unwrap().join().unwrap();
    assert_eq!(pending.take_late_handles().len(), 1);
    assert_eq!(pending.take_late_defects().len(), 1);
}

#[test]
fn the_waker_hears_a_completion_from_another_thread() {
    let woken = Arc::new(AtomicUsize::new(0));
    let provider = Provider::new().one_shot("later", |input, call| {
        let completer = call.completer().unwrap();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(10));
            completer.complete(Ok(Outcome::Success(input)));
        });
        Completion::Pending
    });
    let (pending, runner) = prepare_call(&provider, "later").unwrap();
    let count = Arc::clone(&woken);
    pending.set_waker(move || {
        count.fetch_add(1, Ordering::SeqCst);
    });
    let before = woken.load(Ordering::SeqCst);
    runner.run(Value::Int(3));
    pending.wait_settled();
    assert!(woken.load(Ordering::SeqCst) > before);
    assert!(matches!(
        pending.wait(),
        CallOutcome::Success(Value::Int(3))
    ));
}

#[test]
fn a_lent_handle_reaches_the_provider_as_the_same_token() {
    struct File(u32);
    let provider = Provider::new()
        .resource("open", |_, _| {
            Completion::Done(Ok(Outcome::Success(Value::Handle(HandleToken::new(File(
                7,
            ))))))
        })
        .one_shot("read", |input, _| match input {
            Value::Handle(token) => match token.get::<File>() {
                Some(File(id)) => Completion::Done(Ok(Outcome::Success(Value::Int(*id as i64)))),
                None => Completion::Done(Err(ProviderError::new("not a file"))),
            },
            _ => Completion::Done(Err(ProviderError::new("expected a handle"))),
        });
    let CallOutcome::Success(Value::Handle(token)) = outcome(&provider, "open") else {
        panic!("expected a handle")
    };
    let (pending, runner) = prepare_call(&provider, "read").unwrap();
    let lent = lend(&token);
    assert!(lent.same(&token));
    runner.run(Value::Handle(lent));
    assert!(matches!(
        pending.wait(),
        CallOutcome::Success(Value::Int(7))
    ));
}

#[test]
fn the_waker_runs_for_queued_events_new_events_and_the_end() {
    let kept: Arc<Mutex<Option<crate::Sink>>> = Arc::default();
    let slot = Arc::clone(&kept);
    let provider = Provider::new().subscription("events", move |_, sink| {
        assert!(sink.next(Value::Int(1)));
        *slot.lock().unwrap() = Some(sink);
        Ok(Registration::new(|_| {}, || {}))
    });
    let subscription = start_subscription(&provider, "events", Value::Unit, 2)
        .unwrap()
        .unwrap();
    let woken = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&woken);
    subscription.set_waker(move || {
        count.fetch_add(1, Ordering::SeqCst);
    });
    // The value sent while registering is already queued.
    assert_eq!(woken.load(Ordering::SeqCst), 1);
    let sink = kept.lock().unwrap().take().unwrap();
    let sender = std::thread::spawn(move || {
        assert!(sink.next(Value::Int(2)));
        assert!(sink.complete());
    });
    sender.join().unwrap();
    assert_eq!(woken.load(Ordering::SeqCst), 3);
    assert!(matches!(
        subscription.try_next(),
        Some(Event::Next(Value::Int(1)))
    ));
    assert!(matches!(
        subscription.try_next(),
        Some(Event::Next(Value::Int(2)))
    ));
    assert!(matches!(subscription.try_next(), Some(Event::Complete)));
    assert!(subscription.try_next().is_none());
}

#[test]
fn a_subscription_can_be_shared_with_the_thread_that_calls_the_provider() {
    fn shared<T: Send + Sync>() {}
    shared::<Subscription>();
    let detached = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&detached);
    let provider = Provider::new().subscription("events", move |_, _| {
        let count = Arc::clone(&count);
        Ok(Registration::new(
            |_| {},
            move || {
                count.fetch_add(1, Ordering::SeqCst);
            },
        ))
    });
    let subscription = Arc::new(
        start_subscription(&provider, "events", Value::Unit, 1)
            .unwrap()
            .unwrap(),
    );
    let other = Arc::clone(&subscription);
    std::thread::spawn(move || other.unsubscribe().unwrap())
        .join()
        .unwrap();
    subscription.unsubscribe().unwrap();
    assert_eq!(detached.load(Ordering::SeqCst), 1);
}

/// A runtime side that answers each invocation with its input, followed by
/// `chunks` values, and records what the bridge told it.
struct EchoTarget {
    chunks: usize,
    log: Arc<Mutex<Vec<String>>>,
}

struct EchoInvocation {
    input: Mutex<Option<Value>>,
    left: AtomicUsize,
    log: Arc<Mutex<Vec<String>>>,
}

impl CallbackTarget for EchoTarget {
    fn invoke(&self, input: Value) -> Box<dyn InvocationTarget> {
        self.log.lock().unwrap().push("invoke".into());
        Box::new(EchoInvocation {
            input: Mutex::new(Some(input)),
            left: AtomicUsize::new(self.chunks),
            log: Arc::clone(&self.log),
        })
    }
}

impl InvocationTarget for EchoInvocation {
    fn reply(&self) -> crate::Reply {
        match self.input.lock().unwrap().take() {
            Some(Value::String(text)) if text == "abort" => crate::Reply::Aborted,
            Some(value) => crate::Reply::Value(value),
            None => crate::Reply::Aborted,
        }
    }

    fn pull(&self) -> crate::Pull {
        self.log.lock().unwrap().push("ack".into());
        match self
            .left
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |left| {
                left.checked_sub(1)
            }) {
            Ok(left) => crate::Pull::Next(Value::Int(left as i64)),
            Err(_) => crate::Pull::End,
        }
    }

    fn finish(&self) {
        self.log.lock().unwrap().push("finish".into());
    }

    fn cancel(&self) {
        self.log.lock().unwrap().push("cancel".into());
    }
}

fn echo(chunks: usize) -> (crate::Callback, CallbackLease, Arc<Mutex<Vec<String>>>) {
    let log = Arc::new(Mutex::new(Vec::new()));
    let (callback, lease) = lend_callback(EchoTarget {
        chunks,
        log: Arc::clone(&log),
    });
    (callback, lease, log)
}

#[test]
fn a_resource_handler_gets_the_lent_callback_and_invokes_it_from_another_thread() {
    let provider = Provider::new()
        .resource("listen", |_, call| {
            let callback = call.callback().unwrap();
            let completer = call.completer().unwrap();
            std::thread::spawn(move || {
                let invocation = callback.invoke(Value::String("request".into()));
                let crate::Reply::Value(Value::String(text)) = invocation.reply() else {
                    panic!()
                };
                assert!(matches!(invocation.reply(), crate::Reply::Aborted));
                let mut values = Vec::new();
                while let crate::Pull::Next(Value::Int(value)) = invocation.pull() {
                    values.push(value);
                }
                assert_eq!(values, [2, 1]);
                assert!(matches!(invocation.pull(), crate::Pull::Aborted));
                // Its drop reports the end before the call completes.
                drop(invocation);
                completer.complete(Ok(Outcome::Success(Value::String(text))));
            });
            Completion::Pending
        })
        .one_shot("plain", |_, call| {
            assert!(call.callback().is_none());
            Ok(Outcome::Success(Value::Unit)).into()
        });
    let (callback, _lease, log) = echo(2);
    let (pending, runner) = prepare_call(&provider, "listen").unwrap();
    runner.with_callback(callback).run(Value::Unit);
    assert!(matches!(
        pending.wait(),
        CallOutcome::Success(Value::String(text)) if text == "request"
    ));
    pending.wait_settled();
    assert_eq!(
        *log.lock().unwrap(),
        ["invoke", "ack", "ack", "ack", "finish"]
    );
    assert!(matches!(
        outcome(&provider, "plain"),
        CallOutcome::Success(Value::Unit)
    ));
}

#[test]
fn dropping_or_cancelling_an_unfinished_invocation_cancels_the_work_once() {
    let (callback, _lease, log) = echo(1);
    drop(callback.invoke(Value::Unit));
    let invocation = callback.invoke(Value::Unit);
    assert!(matches!(
        invocation.reply(),
        crate::Reply::Value(Value::Unit)
    ));
    invocation.cancel();
    invocation.cancel();
    assert!(matches!(invocation.pull(), crate::Pull::Aborted));
    drop(invocation);
    // An aborted reply already ended the work: nothing to cancel.
    let aborted = callback.invoke(Value::String("abort".into()));
    assert!(matches!(aborted.reply(), crate::Reply::Aborted));
    aborted.cancel();
    drop(aborted);
    // Cancelling after the end does nothing; the end is still finished.
    let ended = callback.invoke(Value::Unit);
    assert!(matches!(ended.reply(), crate::Reply::Value(_)));
    assert!(matches!(ended.pull(), crate::Pull::Next(_)));
    assert!(matches!(ended.pull(), crate::Pull::End));
    ended.cancel();
    drop(ended);
    assert_eq!(
        *log.lock().unwrap(),
        ["invoke", "cancel", "invoke", "cancel", "invoke", "invoke", "ack", "ack", "finish"]
    );
}

#[test]
fn a_revoked_callback_aborts_without_reaching_the_runtime() {
    let (callback, lease, log) = echo(0);
    let early = callback.invoke(Value::Unit);
    lease.revoke();
    assert!(lease.is_revoked());
    // An invocation started before the revocation still ends normally.
    assert!(matches!(early.reply(), crate::Reply::Value(Value::Unit)));
    assert!(matches!(early.pull(), crate::Pull::End));
    drop(early);
    let late = callback.clone().invoke(Value::Unit);
    assert!(matches!(late.reply(), crate::Reply::Aborted));
    assert!(matches!(late.pull(), crate::Pull::Aborted));
    late.cancel();
    drop(late);
    assert_eq!(*log.lock().unwrap(), ["invoke", "ack", "finish"]);
}

/// A runtime side whose reply waits until the test releases it, and says
/// when it started waiting.
struct GatedTarget {
    entered: Arc<std::sync::atomic::AtomicBool>,
    gate: Arc<(Mutex<bool>, std::sync::Condvar)>,
    log: Arc<Mutex<Vec<String>>>,
}

impl CallbackTarget for GatedTarget {
    fn invoke(&self, _: Value) -> Box<dyn InvocationTarget> {
        Box::new(GatedTarget {
            entered: Arc::clone(&self.entered),
            gate: Arc::clone(&self.gate),
            log: Arc::clone(&self.log),
        })
    }
}

impl InvocationTarget for GatedTarget {
    fn reply(&self) -> crate::Reply {
        self.entered.store(true, Ordering::SeqCst);
        let (open, ready) = &*self.gate;
        let mut open = open.lock().unwrap();
        while !*open {
            open = ready.wait(open).unwrap();
        }
        crate::Reply::Aborted
    }

    fn pull(&self) -> crate::Pull {
        self.log.lock().unwrap().push("pull".into());
        crate::Pull::End
    }

    fn finish(&self) {
        self.log.lock().unwrap().push("finish".into());
    }

    fn cancel(&self) {
        self.log.lock().unwrap().push("cancel".into());
    }
}

#[test]
fn a_pull_while_the_reply_is_pending_never_reaches_the_runtime() {
    let entered = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let gate = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
    let log = Arc::new(Mutex::new(Vec::new()));
    let (callback, _lease) = lend_callback(GatedTarget {
        entered: Arc::clone(&entered),
        gate: Arc::clone(&gate),
        log: Arc::clone(&log),
    });
    let invocation = Arc::new(callback.invoke(Value::Unit));
    let replying = Arc::clone(&invocation);
    let waiting = std::thread::spawn(move || replying.reply());
    while !entered.load(Ordering::SeqCst) {
        std::thread::yield_now();
    }
    // The reply is pending: a pull from another thread is aborted at once.
    assert!(matches!(invocation.pull(), crate::Pull::Aborted));
    {
        let (open, ready) = &*gate;
        *open.lock().unwrap() = true;
        ready.notify_all();
    }
    // The reply was aborted, so no pull follows it either.
    assert!(matches!(waiting.join().unwrap(), crate::Reply::Aborted));
    assert!(matches!(invocation.pull(), crate::Pull::Aborted));
    drop(invocation);
    assert!(log.lock().unwrap().is_empty());
}

/// A runtime side whose pull waits until the test releases it.
struct GatedPull {
    entered: Arc<std::sync::atomic::AtomicBool>,
    gate: Arc<(Mutex<bool>, std::sync::Condvar)>,
    log: Arc<Mutex<Vec<String>>>,
}

impl CallbackTarget for GatedPull {
    fn invoke(&self, _: Value) -> Box<dyn InvocationTarget> {
        Box::new(GatedPull {
            entered: Arc::clone(&self.entered),
            gate: Arc::clone(&self.gate),
            log: Arc::clone(&self.log),
        })
    }
}

impl InvocationTarget for GatedPull {
    fn reply(&self) -> crate::Reply {
        crate::Reply::Value(Value::Unit)
    }

    fn pull(&self) -> crate::Pull {
        self.log.lock().unwrap().push("pull".into());
        self.entered.store(true, Ordering::SeqCst);
        let (open, ready) = &*self.gate;
        let mut open = open.lock().unwrap();
        while !*open {
            open = ready.wait(open).unwrap();
        }
        crate::Pull::Next(Value::Int(1))
    }

    fn finish(&self) {
        self.log.lock().unwrap().push("finish".into());
    }

    fn cancel(&self) {
        self.log.lock().unwrap().push("cancel".into());
    }
}

#[test]
fn a_pull_while_another_waits_never_reaches_the_runtime() {
    let entered = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let gate = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
    let log = Arc::new(Mutex::new(Vec::new()));
    let (callback, _lease) = lend_callback(GatedPull {
        entered: Arc::clone(&entered),
        gate: Arc::clone(&gate),
        log: Arc::clone(&log),
    });
    let invocation = Arc::new(callback.invoke(Value::Unit));
    assert!(matches!(
        invocation.reply(),
        crate::Reply::Value(Value::Unit)
    ));
    let pulling = Arc::clone(&invocation);
    let waiting = std::thread::spawn(move || pulling.pull());
    while !entered.load(Ordering::SeqCst) {
        std::thread::yield_now();
    }
    // The first pull waits: an overlapping one is aborted at once.
    assert!(matches!(invocation.pull(), crate::Pull::Aborted));
    {
        let (open, ready) = &*gate;
        *open.lock().unwrap() = true;
        ready.notify_all();
    }
    assert!(matches!(
        waiting.join().unwrap(),
        crate::Pull::Next(Value::Int(1))
    ));
    drop(invocation);
    // Only the first pull reached the runtime; the unfinished invocation is
    // cancelled when it is dropped.
    assert_eq!(*log.lock().unwrap(), ["pull", "cancel"]);
}

struct VecAttachment {
    items: std::collections::VecDeque<crate::AttachmentItem>,
    closed: Arc<AtomicUsize>,
}

impl crate::AttachmentSource for VecAttachment {
    fn next(&mut self) -> crate::AttachmentItem {
        self.items.pop_front().unwrap_or(crate::AttachmentItem::End)
    }

    fn close(&mut self) {
        self.closed.fetch_add(1, Ordering::SeqCst);
    }
}

#[test]
fn subscription_with_attachment_pulls_values_and_forwards_input_failure() {
    let closed = Arc::new(AtomicUsize::new(0));
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    let worker_done = Arc::new(Mutex::new(Some(done_tx)));
    let provider =
        Provider::new().subscription_with_attachment("pipe", move |_, attachment, sink| {
            let done_tx = worker_done.lock().unwrap().take().unwrap();
            std::thread::spawn(move || {
                loop {
                    match attachment.next() {
                        crate::AttachmentItem::Value(value) => {
                            let _ = sink.next(value);
                        }
                        crate::AttachmentItem::Failure(failure) => {
                            let _ = sink.failure(failure);
                            break;
                        }
                        crate::AttachmentItem::End => {
                            let _ = sink.complete();
                            break;
                        }
                    }
                }
                assert!(matches!(attachment.next(), crate::AttachmentItem::End));
                attachment.close();
                attachment.close();
                let _ = done_tx.send(());
            });
            Ok(Registration::new(|_| {}, || {}))
        });
    assert!(provider
        .check(&[("pipe", crate::OperationKind::Subscription)], &["pipe"])
        .is_ok());

    let attachment = crate::Attachment::from_source(VecAttachment {
        items: std::collections::VecDeque::from([
            crate::AttachmentItem::Value(Value::Int(10)),
            crate::AttachmentItem::Failure(Value::String("input broke".to_owned())),
        ]),
        closed: Arc::clone(&closed),
    });
    let subscription =
        start_subscription_with_attachment(&provider, "pipe", Value::Unit, attachment, 2)
            .unwrap()
            .unwrap();
    // Wait until the producer has sent the failure and closed the attachment so
    // we deterministically verify undelivered queued values are discarded.
    done_rx.recv().unwrap();
    assert!(matches!(
        subscription.next(),
        Some(Event::Failure(Value::String(message))) if message == "input broke"
    ));
    assert!(subscription.next().is_none());
    assert_eq!(closed.load(Ordering::SeqCst), 1);
}

#[test]
fn subscription_with_attachment_delivers_value_before_input_failure() {
    let closed = Arc::new(AtomicUsize::new(0));
    let (continue_tx, continue_rx) = std::sync::mpsc::channel();
    let continue_rx = Arc::new(Mutex::new(Some(continue_rx)));
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    let done_tx = Arc::new(Mutex::new(Some(done_tx)));
    let provider =
        Provider::new().subscription_with_attachment("pipe", move |_, attachment, sink| {
            let continue_rx = continue_rx.lock().unwrap().take().unwrap();
            let done_tx = done_tx.lock().unwrap().take().unwrap();
            std::thread::spawn(move || {
                let crate::AttachmentItem::Value(first) = attachment.next() else {
                    panic!("expected first value");
                };
                assert!(sink.next(first));
                continue_rx.recv().unwrap();
                let crate::AttachmentItem::Failure(failure) = attachment.next() else {
                    panic!("expected input failure");
                };
                assert!(sink.failure(failure));
                attachment.close();
                let _ = done_tx.send(());
            });
            Ok(Registration::new(|_| {}, || {}))
        });
    let attachment = crate::Attachment::from_source(VecAttachment {
        items: std::collections::VecDeque::from([
            crate::AttachmentItem::Value(Value::Int(10)),
            crate::AttachmentItem::Failure(Value::String("input broke".to_owned())),
        ]),
        closed: Arc::clone(&closed),
    });
    let subscription =
        start_subscription_with_attachment(&provider, "pipe", Value::Unit, attachment, 2)
            .unwrap()
            .unwrap();
    assert!(matches!(
        subscription.next(),
        Some(Event::Next(Value::Int(10)))
    ));
    continue_tx.send(()).unwrap();
    done_rx.recv().unwrap();
    assert!(matches!(
        subscription.next(),
        Some(Event::Failure(Value::String(message))) if message == "input broke"
    ));
    assert!(subscription.next().is_none());
    assert_eq!(closed.load(Ordering::SeqCst), 1);
}

#[test]
fn failed_subscription_registration_closes_attachment() {
    let closed = Arc::new(AtomicUsize::new(0));
    let provider = Provider::new()
        .subscription_with_attachment("pipe", |_, _, _| Err(ProviderError::new("cannot register")));
    let attachment = crate::Attachment::from_source(VecAttachment {
        items: std::collections::VecDeque::from([crate::AttachmentItem::Value(Value::Int(1))]),
        closed: Arc::clone(&closed),
    });
    let result =
        start_subscription_with_attachment(&provider, "pipe", Value::Unit, attachment, 1).unwrap();
    assert!(result.is_err());
    assert_eq!(closed.load(Ordering::SeqCst), 1);
}

#[test]
fn attachment_close_is_idempotent_and_stops_further_pulls() {
    let closed = Arc::new(AtomicUsize::new(0));
    let attachment = crate::Attachment::from_source(VecAttachment {
        items: std::collections::VecDeque::from([crate::AttachmentItem::Value(Value::Int(42))]),
        closed: Arc::clone(&closed),
    });
    assert!(!attachment.is_closed());
    attachment.close();
    attachment.close();
    assert!(attachment.is_closed());
    assert_eq!(closed.load(Ordering::SeqCst), 1);
    assert!(matches!(attachment.next(), crate::AttachmentItem::End));
}

struct BlockingAttachment {
    entered: Arc<std::sync::mpsc::Sender<()>>,
    release: std::sync::mpsc::Receiver<()>,
    closed: Arc<AtomicUsize>,
}

impl crate::AttachmentSource for BlockingAttachment {
    fn next(&mut self) -> crate::AttachmentItem {
        let _ = self.entered.send(());
        let _ = self.release.recv();
        crate::AttachmentItem::Value(Value::Int(1))
    }

    fn close(&mut self) {
        self.closed.fetch_add(1, Ordering::SeqCst);
    }
}

#[test]
fn unsubscribe_while_attachment_next_blocks_wakes_stop_and_closes_once() {
    let (entered_tx, entered_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let release_tx = Arc::new(Mutex::new(Some(release_tx)));
    let stop_tx = Arc::clone(&release_tx);
    let stopped = Arc::new(AtomicUsize::new(0));
    let stopped_flag = Arc::clone(&stopped);
    let closed = Arc::new(AtomicUsize::new(0));

    let attachment = crate::Attachment::from_source_with_stop(
        BlockingAttachment {
            entered: Arc::new(entered_tx),
            release: release_rx,
            closed: Arc::clone(&closed),
        },
        move || {
            stopped_flag.fetch_add(1, Ordering::SeqCst);
            if let Some(tx) = stop_tx.lock().unwrap().take() {
                let _ = tx.send(());
            }
        },
    );

    let worker: Arc<Mutex<Option<std::thread::JoinHandle<crate::AttachmentItem>>>> = Arc::default();
    let worker_slot = Arc::clone(&worker);
    let provider =
        Provider::new().subscription_with_attachment("pipe", move |_, attachment, _sink| {
            *worker_slot.lock().unwrap() = Some(std::thread::spawn(move || attachment.next()));
            Ok(Registration::new(|_| {}, || {}))
        });
    let subscription =
        start_subscription_with_attachment(&provider, "pipe", Value::Unit, attachment, 1)
            .unwrap()
            .unwrap();
    entered_rx.recv().unwrap();
    subscription.unsubscribe().unwrap();
    let item = worker.lock().unwrap().take().unwrap().join().unwrap();
    assert!(matches!(item, crate::AttachmentItem::End));
    assert_eq!(stopped.load(Ordering::SeqCst), 1);
    assert_eq!(closed.load(Ordering::SeqCst), 1);
}

#[test]
fn plain_subscription_is_rejected_for_attachment_operation() {
    let provider = Provider::new()
        .subscription("plain", |_, _| Ok(Registration::new(|_| {}, || {})))
        .subscription_with_attachment("pipe", |_, _, _| Ok(Registration::new(|_| {}, || {})));
    assert_eq!(provider.accepts_attachment("plain"), Some(false));
    assert_eq!(provider.accepts_attachment("pipe"), Some(true));
    assert_eq!(provider.accepts_attachment("missing"), None);

    struct CloseCounter(Arc<AtomicUsize>);
    impl crate::AttachmentSource for CloseCounter {
        fn next(&mut self) -> crate::AttachmentItem {
            crate::AttachmentItem::End
        }
        fn close(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    let plain_closed = Arc::new(AtomicUsize::new(0));
    let err = start_subscription_with_attachment(
        &provider,
        "plain",
        Value::Unit,
        crate::Attachment::from_source(CloseCounter(Arc::clone(&plain_closed))),
        1,
    )
    .err();
    assert_eq!(
        err,
        Some(StartError::MissingAttachmentSupport("plain".to_owned()))
    );
    assert_eq!(plain_closed.load(Ordering::SeqCst), 1);

    let missing_closed = Arc::new(AtomicUsize::new(0));
    let err = start_subscription_with_attachment(
        &provider,
        "missing",
        Value::Unit,
        crate::Attachment::from_source(CloseCounter(Arc::clone(&missing_closed))),
        1,
    )
    .err();
    assert_eq!(err, Some(StartError::NoHandler("missing".to_owned())));
    assert_eq!(missing_closed.load(Ordering::SeqCst), 1);
}

#[test]
fn attachment_close_racing_with_pull_always_closes_source_once() {
    struct YieldingSource {
        next_value: i64,
        closed: Arc<AtomicUsize>,
    }
    impl crate::AttachmentSource for YieldingSource {
        fn next(&mut self) -> crate::AttachmentItem {
            let value = self.next_value;
            self.next_value += 1;
            std::thread::yield_now();
            crate::AttachmentItem::Value(Value::Int(value))
        }
        fn close(&mut self) {
            self.closed.fetch_add(1, Ordering::SeqCst);
        }
    }

    for _ in 0..200 {
        let closed = Arc::new(AtomicUsize::new(0));
        let attachment = crate::Attachment::from_source(YieldingSource {
            next_value: 0,
            closed: Arc::clone(&closed),
        });
        let puller_attachment = attachment.clone();
        let puller = std::thread::spawn(move || {
            for _ in 0..8 {
                if matches!(puller_attachment.next(), crate::AttachmentItem::End) {
                    break;
                }
            }
        });
        let closer_attachment = attachment.clone();
        let closer = std::thread::spawn(move || {
            closer_attachment.close();
        });
        puller.join().unwrap();
        closer.join().unwrap();
        assert_eq!(closed.load(Ordering::SeqCst), 1);
    }
}

#[test]
fn attachment_eof_does_not_close_output_subscription() {
    let provider = Provider::new().subscription_with_attachment("pipe", |_, attachment, sink| {
        std::thread::spawn(move || {
            assert!(matches!(attachment.next(), crate::AttachmentItem::End));
            assert!(sink.next(Value::String("still open".to_owned())));
            assert!(sink.complete());
        });
        Ok(Registration::new(|_| {}, || {}))
    });
    let subscription = start_subscription_with_attachment(
        &provider,
        "pipe",
        Value::Unit,
        crate::Attachment::empty(),
        1,
    )
    .unwrap()
    .unwrap();
    assert!(matches!(
        subscription.next(),
        Some(Event::Next(Value::String(text))) if text == "still open"
    ));
    assert!(matches!(subscription.next(), Some(Event::Complete)));
    assert!(subscription.next().is_none());
}

#[test]
fn panicking_attachment_stop_or_close_still_runs_unsubscribe_and_preserves_errors() {
    struct PanickingSource {
        closed: Arc<AtomicUsize>,
    }
    impl crate::AttachmentSource for PanickingSource {
        fn next(&mut self) -> crate::AttachmentItem {
            crate::AttachmentItem::End
        }
        fn close(&mut self) {
            self.closed.fetch_add(1, Ordering::SeqCst);
            panic!("source close failure");
        }
    }

    // 1. Source close panics during explicit unsubscribe: host unsubscribe
    // still runs once and unsubscribe returns a cleanup defect without panicking.
    let host_unsubscribed = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let source_closed = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&host_unsubscribed);
    let provider = Provider::new()
        .subscription("plain", |_, _| Ok(Registration::new(|_| {}, || {})))
        .subscription_with_attachment("pipe", move |_, _, _| {
            let seen = Arc::clone(&seen);
            Ok(Registration::new(
                |_| {},
                move || seen.store(true, Ordering::SeqCst),
            ))
        })
        .subscription_with_attachment("fail", |_, _, _| Err(ProviderError::new("register failed")));
    let sub = start_subscription_with_attachment(
        &provider,
        "pipe",
        Value::Unit,
        crate::Attachment::from_source(PanickingSource {
            closed: Arc::clone(&source_closed),
        }),
        1,
    )
    .unwrap()
    .unwrap();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| sub.unsubscribe()));
    assert!(matches!(result, Ok(Err(_))));
    assert!(host_unsubscribed.load(Ordering::SeqCst));
    assert_eq!(source_closed.load(Ordering::SeqCst), 1);
    assert!(sub.unsubscribe().is_ok());

    // 2. Stop hook panics during explicit unsubscribe: source.close and host
    // unsubscribe still both run once, returning a cleanup defect.
    let stop_ran = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop_seen = Arc::clone(&stop_ran);
    let host_unsubscribed_2 = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let seen_2 = Arc::clone(&host_unsubscribed_2);
    let source_closed_2 = Arc::new(AtomicUsize::new(0));
    let provider_2 = Provider::new().subscription_with_attachment("pipe", move |_, _, _| {
        let seen = Arc::clone(&seen_2);
        Ok(Registration::new(
            |_| {},
            move || seen.store(true, Ordering::SeqCst),
        ))
    });
    let sub_2 = start_subscription_with_attachment(
        &provider_2,
        "pipe",
        Value::Unit,
        crate::Attachment::from_source_with_stop(
            PanickingSource {
                closed: Arc::clone(&source_closed_2),
            },
            move || {
                stop_seen.store(true, Ordering::SeqCst);
                panic!("stop hook failure");
            },
        ),
        1,
    )
    .unwrap()
    .unwrap();
    let result_2 = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| sub_2.unsubscribe()));
    assert!(matches!(result_2, Ok(Err(_))));
    assert!(stop_ran.load(Ordering::SeqCst));
    assert_eq!(source_closed_2.load(Ordering::SeqCst), 1);
    assert!(host_unsubscribed_2.load(Ordering::SeqCst));

    // 3. Early rejection and registration failure preserve the primary error
    // even when attachment close panics.
    let plain_closed = Arc::new(AtomicUsize::new(0));
    let err = start_subscription_with_attachment(
        &provider,
        "plain",
        Value::Unit,
        crate::Attachment::from_source(PanickingSource {
            closed: Arc::clone(&plain_closed),
        }),
        1,
    )
    .err();
    assert_eq!(
        err,
        Some(StartError::MissingAttachmentSupport("plain".to_owned()))
    );
    assert_eq!(plain_closed.load(Ordering::SeqCst), 1);

    let missing_closed = Arc::new(AtomicUsize::new(0));
    let err = start_subscription_with_attachment(
        &provider,
        "missing",
        Value::Unit,
        crate::Attachment::from_source(PanickingSource {
            closed: Arc::clone(&missing_closed),
        }),
        1,
    )
    .err();
    assert_eq!(err, Some(StartError::NoHandler("missing".to_owned())));
    assert_eq!(missing_closed.load(Ordering::SeqCst), 1);

    let fail_closed = Arc::new(AtomicUsize::new(0));
    let defect = start_subscription_with_attachment(
        &provider,
        "fail",
        Value::Unit,
        crate::Attachment::from_source(PanickingSource {
            closed: Arc::clone(&fail_closed),
        }),
        1,
    )
    .unwrap()
    .err()
    .unwrap();
    assert!(format!("{defect:?}").contains("register failed"));
    assert_eq!(fail_closed.load(Ordering::SeqCst), 1);
}
