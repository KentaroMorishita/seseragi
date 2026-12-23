//! The panic hook stays with the host. This runs alone in its process,
//! because the hook belongs to the whole process.

use seseragi_native_runtime::*;
use std::{
    sync::{Arc, Mutex},
    thread,
};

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
    host_panic("both open");
    first.close().wait().unwrap();
    host_panic("one closed");
    second.close().wait().unwrap();
    host_panic("both closed");
    let _ = std::panic::take_hook();
    assert_eq!(seen.lock().unwrap().len(), 3, "{seen:?}");
}
