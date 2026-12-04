use crate::{ProviderError, Value};
use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex};

/// Delivers the events of one subscription from any thread (spec 15.59).
///
/// It sends at most as many values as the consumer demanded, then ends with
/// exactly one of [`Sink::complete`], [`Sink::failure`], or [`Sink::defect`].
/// A value beyond the demand is a protocol defect that ends the
/// subscription. An event after the end, or after the consumer unsubscribed,
/// is late: the bridge observes and discards it.
#[derive(Clone)]
pub struct Sink {
    pub(crate) state: Arc<SinkState>,
}

impl Sink {
    /// Sends one value. Returns `false` when it was late or beyond demand.
    pub fn next(&self, value: Value) -> bool {
        let mut inner = self.state.inner.lock().unwrap();
        if inner.ended || inner.unsubscribed {
            inner.late += 1;
            return false;
        }
        if inner.demand == 0 {
            inner.protocol_violations += 1;
            inner.end_with(Event::Defect(ProviderError::new(
                "the provider sent a value beyond the consumer's demand",
            )));
            drop(inner);
            self.state.notify();
            return false;
        }
        inner.demand -= 1;
        inner.queue.push_back(Event::Next(value));
        drop(inner);
        self.state.notify();
        true
    }

    /// Ends normally; the values sent before stay and are delivered first.
    pub fn complete(&self) -> bool {
        self.state.end(Event::Complete)
    }

    /// Ends with a typed failure the Contract declares. Values not yet
    /// delivered are discarded (spec 15.36).
    pub fn failure(&self, failure: Value) -> bool {
        self.state.end(Event::Failure(failure))
    }

    /// Ends with a defect. Values not yet delivered are discarded.
    pub fn defect(&self, error: ProviderError) -> bool {
        self.state.end(Event::Defect(error))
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
    pub(crate) demand: Box<dyn Fn(u64) + Send + Sync>,
    pub(crate) unsubscribe: Mutex<Option<Box<dyn FnOnce() + Send>>>,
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
            unsubscribe: Mutex::new(Some(Box::new(unsubscribe))),
        }
    }
}

/// A callback the bridge runs after an event arrives or the subscription
/// ends, so a consumer can poll instead of blocking.
pub(crate) type Waker = Arc<dyn Fn() + Send + Sync>;

#[derive(Default)]
pub(crate) struct SinkState {
    pub(crate) inner: Mutex<SinkInner>,
    pub(crate) ready: Condvar,
    pub(crate) waker: Mutex<Option<Waker>>,
}

#[derive(Default)]
pub(crate) struct SinkInner {
    pub(crate) queue: VecDeque<Event>,
    /// Values the consumer demanded and the provider has not sent yet.
    pub(crate) demand: u64,
    pub(crate) ended: bool,
    pub(crate) unsubscribed: bool,
    pub(crate) late: usize,
    pub(crate) protocol_violations: usize,
}

impl SinkInner {
    /// Ends with `terminal`. A failure or defect takes priority over values
    /// not yet delivered; a normal completion drains them first.
    pub(crate) fn end_with(&mut self, terminal: Event) {
        if !matches!(terminal, Event::Complete) {
            self.queue.clear();
        }
        self.queue.push_back(terminal);
        self.ended = true;
        self.demand = 0;
    }
}

impl SinkState {
    fn end(&self, terminal: Event) -> bool {
        let mut inner = self.inner.lock().unwrap();
        if inner.ended || inner.unsubscribed {
            inner.late += 1;
            return false;
        }
        inner.end_with(terminal);
        drop(inner);
        self.notify();
        true
    }

    /// Wakes a blocked [`crate::bridge::Subscription::next`] and runs the
    /// waker. It is called without the queue's lock held, so the waker may
    /// poll the subscription.
    pub(crate) fn notify(&self) {
        self.ready.notify_all();
        let waker = self.waker.lock().unwrap().clone();
        if let Some(waker) = waker {
            waker();
        }
    }
}
