//! A Clock provider whose instants advance by a fixed step on each `now`,
//! and whose `sleep` returns at once.
use seseragi_provider_abi::{Completion, Outcome, Provider, ProviderError, Value};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(1_000_000_000);
const STEP: u64 = 1_500_000_000;

pub fn clock_provider() -> Provider {
    Provider::new()
        .one_shot("now", |_, _| {
            let nanoseconds = NEXT.fetch_add(STEP, Ordering::SeqCst);
            Completion::Done(Ok(Outcome::Success(Value::record([
                ("seconds", Value::Int((nanoseconds / 1_000_000_000) as i64)),
                ("nanoseconds", Value::Int((nanoseconds % 1_000_000_000) as i64)),
            ]))))
        })
        .one_shot("sleep", |input, _| match input.field("seconds") {
            Some(Value::Int(_)) => Completion::Done(Ok(Outcome::Success(Value::Unit))),
            _ => Completion::Done(Err(ProviderError::new("expected a Duration record"))),
        })
}
