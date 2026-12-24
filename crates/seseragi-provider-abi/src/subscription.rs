use crate::{ProviderError, Value};
use std::any::Any;
use std::collections::VecDeque;
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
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

/// An item pulled from an application-supplied input stream attached to a
/// subscription (spec 15.59).
#[derive(Debug)]
pub enum AttachmentItem {
    Value(Value),
    /// A typed failure of the input stream itself, not a boundary defect.
    Failure(Value),
    End,
}

/// Pulls items from an application-supplied input stream from any thread.
///
/// At most one [`AttachmentSource::next`] pull runs at a time. Calling
/// [`Attachment::close`] sets the closed flag and fires the optional stop hook
/// without waiting for an in-flight pull, so a blocked reader can wake up.
/// Once [`Attachment::next`] returns [`AttachmentItem::End`] or
/// [`AttachmentItem::Failure`], or after [`Attachment::close`], further calls
/// return [`AttachmentItem::End`] without touching the source again.
#[derive(Clone)]
pub struct Attachment {
    inner: Arc<AttachmentInner>,
}

type StopHook = Box<dyn Fn() + Send + Sync>;

struct AttachmentInner {
    closed: AtomicBool,
    close_notified: AtomicBool,
    stop: Mutex<Option<StopHook>>,
    source: Mutex<Option<Box<dyn AttachmentSource>>>,
}

impl AttachmentInner {
    fn notify_close(&self, mut source: Box<dyn AttachmentSource>) {
        if !self.close_notified.swap(true, Ordering::AcqRel) {
            source.close();
        }
    }

    fn notify_close_caught(
        &self,
        mut source: Box<dyn AttachmentSource>,
    ) -> Result<(), Box<dyn Any + Send>> {
        if !self.close_notified.swap(true, Ordering::AcqRel) {
            return catch_unwind(AssertUnwindSafe(|| source.close()));
        }
        Ok(())
    }
}

impl Attachment {
    pub fn from_source(source: impl AttachmentSource + 'static) -> Self {
        Self::build(Some(Box::new(source)), None)
    }

    /// Creates an attachment with a separate non-blocking `stop` hook that
    /// [`Attachment::close`] runs immediately without waiting for an in-flight
    /// [`AttachmentSource::next`] call to return.
    pub fn from_source_with_stop(
        source: impl AttachmentSource + 'static,
        stop: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        Self::build(Some(Box::new(source)), Some(Box::new(stop)))
    }

    /// Creates a closed attachment that yields [`AttachmentItem::End`].
    pub fn empty() -> Self {
        Self {
            inner: Arc::new(AttachmentInner {
                closed: AtomicBool::new(true),
                close_notified: AtomicBool::new(true),
                stop: Mutex::new(None),
                source: Mutex::new(None),
            }),
        }
    }

    fn build(source: Option<Box<dyn AttachmentSource>>, stop: Option<StopHook>) -> Self {
        Self {
            inner: Arc::new(AttachmentInner {
                closed: AtomicBool::new(false),
                close_notified: AtomicBool::new(false),
                stop: Mutex::new(stop),
                source: Mutex::new(source),
            }),
        }
    }

    /// Pulls the next input item. Pulls are serialized so at most one
    /// [`AttachmentSource::next`] call runs at a time.
    pub fn next(&self) -> AttachmentItem {
        if self.inner.closed.load(Ordering::SeqCst) {
            return AttachmentItem::End;
        }
        let mut slot = self.inner.source.lock().unwrap();
        if self.inner.closed.load(Ordering::SeqCst) {
            if let Some(source) = slot.take() {
                drop(slot);
                self.inner.notify_close(source);
            }
            return AttachmentItem::End;
        }
        let Some(source) = slot.as_mut() else {
            return AttachmentItem::End;
        };
        let item = source.next();
        let closed_during_pull = self.inner.closed.load(Ordering::SeqCst);
        if closed_during_pull || !matches!(item, AttachmentItem::Value(_)) {
            let source = slot.take();
            drop(slot);
            if let Some(source) = source {
                self.inner.notify_close(source);
            }
            if closed_during_pull {
                return AttachmentItem::End;
            }
            return item;
        }
        drop(slot);
        // If `close()` ran after our in-lock `closed` read and its `try_lock()`
        // missed the lock, drain the source now without blocking `close()`.
        if self.inner.closed.load(Ordering::SeqCst) {
            self.try_drain_close();
            return AttachmentItem::End;
        }
        item
    }

    /// Whether [`Attachment::close`] was called, by the provider or by a
    /// consumer that unsubscribed. An [`AttachmentItem::End`] of a closed
    /// attachment does not mean that the input reached its end.
    pub fn is_closed(&self) -> bool {
        self.inner.closed.load(Ordering::SeqCst)
    }

    /// Closes the attachment idempotently and wakes any in-flight pull via the
    /// stop hook without blocking on [`AttachmentSource::next`].
    pub fn close(&self) {
        if let Err(payload) = self.close_caught() {
            resume_unwind(payload);
        }
    }

    pub(crate) fn close_caught(&self) -> Result<(), Box<dyn Any + Send>> {
        self.inner.closed.store(true, Ordering::SeqCst);
        let mut first_panic: Option<Box<dyn Any + Send>> = None;
        let stop = self.inner.stop.lock().unwrap().take();
        if let Some(stop) = stop {
            if let Err(payload) = catch_unwind(AssertUnwindSafe(stop)) {
                first_panic = Some(payload);
            }
        }
        if let Err(payload) = self.try_drain_close_caught() {
            first_panic.get_or_insert(payload);
        }
        match first_panic {
            Some(payload) => Err(payload),
            None => Ok(()),
        }
    }

    fn try_drain_close(&self) {
        if let Err(payload) = self.try_drain_close_caught() {
            resume_unwind(payload);
        }
    }

    fn try_drain_close_caught(&self) -> Result<(), Box<dyn Any + Send>> {
        if let Ok(mut slot) = self.inner.source.try_lock() {
            if let Some(source) = slot.take() {
                drop(slot);
                return self.inner.notify_close_caught(source);
            }
        }
        Ok(())
    }
}

/// Runtime-side backing source for an [`Attachment`].
pub trait AttachmentSource: Send {
    fn next(&mut self) -> AttachmentItem;
    fn close(&mut self) {}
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
