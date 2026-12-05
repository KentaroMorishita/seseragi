use crate::Value;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};

/// A callback of the application that the runtime lends to a provider with
/// a resource call, such as the request handler of an HTTP server
/// (spec 15.59). A provider gets it from [`crate::Call::callback`].
///
/// It can be cloned and invoked from any thread; invoking never runs
/// Seseragi code on the provider's thread. The callback is valid while the
/// resource is open: once the runtime revokes it, at the resource's release,
/// every invocation is [`Reply::Aborted`] at once.
#[derive(Clone)]
pub struct Callback {
    pub(crate) shared: Arc<CallbackShared>,
}

pub(crate) struct CallbackShared {
    pub(crate) target: Mutex<Option<Arc<dyn CallbackTarget>>>,
}

impl Callback {
    /// Starts one invocation of the application's callback with `input`.
    pub fn invoke(&self, input: Value) -> Invocation {
        let target = self.shared.target.lock().unwrap().clone();
        Invocation {
            target: target.map(|target| target.invoke(input)),
            state: AtomicU8::new(WAITING),
        }
    }
}

impl std::fmt::Debug for Callback {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Callback(..)")
    }
}

/// The application's answer to one invocation.
#[derive(Debug)]
pub enum Reply {
    /// The callback's result, decoded by the Contract's named codec.
    Value(Value),
    /// The application's work ended without an answer: it was cancelled,
    /// the resource is closing, or it failed and the runtime reported it.
    /// The provider ends the exchange without answering the host, such as by
    /// closing the connection.
    Aborted,
}

/// A value that follows the reply, such as a chunk of a streaming response
/// body.
#[derive(Debug)]
pub enum Pull {
    Next(Value),
    /// No value follows.
    End,
    /// The application's work ended before the values did.
    Aborted,
}

const WAITING: u8 = 0;
/// `reply` waits for the application.
const REPLYING: u8 = 4;
/// The reply was a value; pulls may follow.
const REPLIED: u8 = 1;
/// A pull waits for the application.
const PULLING: u8 = 5;
const ENDED: u8 = 2;
const ABANDONED: u8 = 3;

/// One invocation of a [`Callback`]. It can be shared between threads.
///
/// A provider waits for [`Invocation::reply`], then calls
/// [`Invocation::pull`] until [`Pull::End`] or [`Pull::Aborted`]. Each
/// pull also tells the runtime that the provider has delivered the reply or
/// the value before it, so the runtime keeps the application's work open
/// until then. Dropping the invocation before the end, or calling
/// [`Invocation::cancel`], cancels the application's work.
pub struct Invocation {
    target: Option<Box<dyn InvocationTarget>>,
    state: AtomicU8,
}

impl Invocation {
    /// Blocks until the application answers. Only the first call waits; a
    /// later one is [`Reply::Aborted`].
    pub fn reply(&self) -> Reply {
        let Some(target) = &self.target else {
            self.state.store(ABANDONED, Ordering::SeqCst);
            return Reply::Aborted;
        };
        if self
            .state
            .compare_exchange(WAITING, REPLYING, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return Reply::Aborted;
        }
        let reply = target.reply();
        // Pulls may follow only a value; a cancellation meanwhile stays.
        let next = if matches!(reply, Reply::Value(_)) {
            REPLIED
        } else {
            ABANDONED
        };
        let _ = self
            .state
            .compare_exchange(REPLYING, next, Ordering::SeqCst, Ordering::SeqCst);
        reply
    }

    /// Blocks until the next value after the reply. A pull before the reply,
    /// while another pull waits, after the end, or after cancellation is
    /// [`Pull::Aborted`] and does not reach the runtime.
    pub fn pull(&self) -> Pull {
        let Some(target) = &self.target else {
            return Pull::Aborted;
        };
        if self
            .state
            .compare_exchange(REPLIED, PULLING, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return Pull::Aborted;
        }
        let pulled = target.pull();
        let next = match pulled {
            Pull::Next(_) => REPLIED,
            Pull::End => ENDED,
            Pull::Aborted => ABANDONED,
        };
        // A cancellation meanwhile stays.
        let _ = self
            .state
            .compare_exchange(PULLING, next, Ordering::SeqCst, Ordering::SeqCst);
        pulled
    }

    /// Cancels the application's work, such as when the host's client went
    /// away. Later replies and pulls are [`Reply::Aborted`] and
    /// [`Pull::Aborted`]. It does nothing after the end.
    pub fn cancel(&self) {
        let previous = self
            .state
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |state| {
                matches!(state, WAITING | REPLYING | REPLIED | PULLING).then_some(ABANDONED)
            });
        if previous.is_ok() {
            if let Some(target) = &self.target {
                target.cancel();
            }
        }
    }
}

impl Drop for Invocation {
    fn drop(&mut self) {
        let Some(target) = &self.target else {
            return;
        };
        match self.state.load(Ordering::SeqCst) {
            ENDED => target.finish(),
            ABANDONED => {}
            _ => target.cancel(),
        }
    }
}

impl std::fmt::Debug for Invocation {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Invocation(..)")
    }
}

/// The runtime's side of a [`Callback`] (see [`crate::bridge::lend_callback`]).
pub trait CallbackTarget: Send + Sync {
    /// Starts the application's work for one invocation. It must not block
    /// on that work, since the provider's thread calls it.
    fn invoke(&self, input: Value) -> Box<dyn InvocationTarget>;
}

/// The runtime's side of one [`Invocation`]. The bridge calls `reply` at
/// most once, then `pull` only after a [`Reply::Value`], and ends with
/// exactly one of `finish` (the provider pulled [`Pull::End`] and is done) or
/// `cancel`, unless a reply or pull was already aborted.
pub trait InvocationTarget: Send + Sync {
    fn reply(&self) -> Reply;
    /// Acknowledges the reply or the previous value, then waits for the next.
    fn pull(&self) -> Pull;
    /// The provider delivered everything, the end included.
    fn finish(&self);
    /// The provider abandoned the invocation; the runtime cancels the work.
    fn cancel(&self);
}
