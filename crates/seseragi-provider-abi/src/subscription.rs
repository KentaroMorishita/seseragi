use crate::{ProviderError, Value};
use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex};

/// Delivers the events of one subscription from any thread (spec 15.59).
///
/// It ends with exactly one of [`Sink::complete`], [`Sink::failure`], or
/// [`Sink::defect`]. An event after the end, or after the consumer
/// unsubscribed, is late: the bridge observes and discards it.
#[derive(Clone)]
pub struct Sink {
    pub(crate) state: Arc<SinkState>,
}

impl Sink {
    /// Sends one value. Returns `false` when the event was late.
    pub fn next(&self, value: Value) -> bool {
        self.state.push(Event::Next(value), false)
    }

    pub fn complete(&self) -> bool {
        self.state.push(Event::Complete, true)
    }

    /// Ends with a typed failure the Contract declares.
    pub fn failure(&self, failure: Value) -> bool {
        self.state.push(Event::Failure(failure), true)
    }

    /// Ends with a defect.
    pub fn defect(&self, error: ProviderError) -> bool {
        self.state.push(Event::Defect(error), true)
    }
}

/// An event of a subscription, as the bridge receives it.
#[derive(Debug)]
pub enum Event {
    Next(Value),
    Complete,
    Failure(Value),
    Defect(ProviderError),
}

/// What a subscription handler returns after registering with the host.
pub struct Registration {
    demand: Box<dyn Fn(u64) + Send + Sync>,
    unsubscribe: Option<Box<dyn FnOnce() + Send>>,
}

impl Registration {
    /// `demand(count)` asks a pull source for at most `count` more events;
    /// `unsubscribe` detaches from the host and runs at most once.
    pub fn new(
        demand: impl Fn(u64) + Send + Sync + 'static,
        unsubscribe: impl FnOnce() + Send + 'static,
    ) -> Self {
        Self {
            demand: Box::new(demand),
            unsubscribe: Some(Box::new(unsubscribe)),
        }
    }

    pub(crate) fn demand(&self, count: u64) {
        (self.demand)(count);
    }

    pub(crate) fn unsubscribe(&mut self) {
        if let Some(unsubscribe) = self.unsubscribe.take() {
            unsubscribe();
        }
    }
}

#[derive(Default)]
pub(crate) struct SinkState {
    pub(crate) inner: Mutex<SinkInner>,
    pub(crate) ready: Condvar,
}

#[derive(Default)]
pub(crate) struct SinkInner {
    pub(crate) queue: VecDeque<Event>,
    pub(crate) ended: bool,
    pub(crate) unsubscribed: bool,
    pub(crate) late: usize,
}

impl SinkState {
    fn push(&self, event: Event, terminal: bool) -> bool {
        let mut inner = self.inner.lock().unwrap();
        if inner.ended || inner.unsubscribed {
            inner.late += 1;
            return false;
        }
        inner.queue.push_back(event);
        inner.ended = terminal;
        self.ready.notify_all();
        true
    }
}
