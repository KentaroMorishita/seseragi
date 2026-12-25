//! The panic hook stays with the host. This runs alone in its process,
//! because the hook belongs to the whole process.

use seseragi_native_runtime::*;
use std::{
    future::Future,
    pin::pin,
    sync::{Arc, Mutex},
    task::{Context, Wake, Waker},
    thread,
};

struct BrokenWaker;

impl Wake for BrokenWaker {
    fn wake(self: Arc<Self>) {
        panic!("host waker");
    }
}

fn sleep() -> V {
    let duration = native_clock_duration_from_parts(0, 50_000_000).unwrap();
    native_clock_operation("std/clock::sleep", vec![duration])
}

#[test]
fn the_host_hook_sees_host_panics_but_no_defects() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    std::panic::set_hook(Box::new(move |info| {
        let message = info.payload().downcast_ref::<&str>().copied();
        log.lock().unwrap().push(message.unwrap_or("?").to_owned());
    }));
    let host_panic = |message: &'static str| {
        assert!(thread::spawn(move || panic!("{}", message)).join().is_err());
    };
    let first = HostRuntime::start(false, || {}).unwrap();
    let second = HostRuntime::start(false, || {}).unwrap();
    for runtime in [&first, &second] {
        let defect: HostInvocation<(), ()> =
            runtime.invoke(|| panic!("inside the program"), |_| (), |_| ());
        assert!(matches!(defect.wait(), Ok(HostOutcome::Defect(_))));
    }
    // A host's waker that panics is a host panic, and ends no other invocation.
    let other: HostInvocation<(), ()> = first.invoke(
        || V::bind(sleep(), V::fun(vec![], |_, _| sleep())),
        |_| (),
        |_| (),
    );
    let broken: HostInvocation<(), ()> = first.invoke(sleep, |_| (), |_| ());
    let waker = Waker::from(Arc::new(BrokenWaker));
    let mut broken = pin!(broken);
    assert!(broken
        .as_mut()
        .poll(&mut Context::from_waker(&waker))
        .is_pending());
    assert_eq!(other.wait(), Ok(HostOutcome::Success(())));
    let next: HostInvocation<(), ()> = first.invoke(sleep, |_| (), |_| ());
    assert_eq!(next.wait(), Ok(HostOutcome::Success(())));
    assert_eq!(*seen.lock().unwrap(), ["host waker"]);
    host_panic("both open");
    first.close().wait().unwrap();
    host_panic("one closed");
    second.close().wait().unwrap();
    host_panic("both closed");
    let _ = std::panic::take_hook();
    assert_eq!(seen.lock().unwrap().len(), 4, "{seen:?}");
}
