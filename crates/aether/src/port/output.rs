use std::any::TypeId;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use super::input::{InputPort, lock};
use super::queue::AnyQueue;
use super::queue::Queue;
use crate::channel;

type SubscriberQueue = Arc<Mutex<dyn AnyQueue>>;

/// One output socket on a block: pushing an item broadcasts a clone of
/// it to every currently-connected [`InputPort`].
///
/// Created once, at block construction, with [`OutputPort::new`].
/// [`crate::Flowgraph::connect`] fans it out to additional inputs. An
/// output with no connections silently discards whatever is pushed to it.
#[derive(Clone)]
pub struct OutputPort {
    subscribers: Arc<Mutex<Vec<SubscriberQueue>>>,
    closed: Arc<AtomicBool>,
    type_id: TypeId,
    type_name: &'static str,
    channel: &'static str,
    name: Option<&'static str>,
}

impl OutputPort {
    /// Creates a new, disconnected output port carrying items of type
    /// `T`.
    pub fn new<T: Send + 'static>() -> Self {
        OutputPort {
            subscribers: Arc::new(Mutex::new(Vec::new())),
            closed: Arc::new(AtomicBool::new(false)),
            type_id: TypeId::of::<T>(),
            type_name: std::any::type_name::<T>(),
            channel: channel::DATA,
            name: None,
        }
    }

    /// Names the port, so specs can find it by name. An unnamed port is
    /// called `out0`, `out1`, ... by its index.
    pub fn named(mut self, name: &'static str) -> Self {
        self.name = Some(name);
        self
    }

    /// The name the block gave the port, if any.
    pub fn port_name(&self) -> Option<&'static str> {
        self.name
    }

    /// Puts the port on direct-flow channel `channel` instead of
    /// [`channel::DATA`]. See [`crate::channel`].
    pub fn on(mut self, channel: &'static str) -> Self {
        self.channel = channel;
        self
    }

    /// The channel the port is on.
    pub fn channel(&self) -> &'static str {
        self.channel
    }

    /// The [`TypeId`] of the items carried by this port, used by
    /// [`crate::Flowgraph::connect`] to reject mismatched connections.
    pub fn type_id(&self) -> TypeId {
        self.type_id
    }

    /// A human-readable name of the item type, used in error messages.
    pub fn type_name(&self) -> &'static str {
        self.type_name
    }

    fn subscribers(&self) -> MutexGuard<'_, Vec<SubscriberQueue>> {
        self.subscribers.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// How many inputs this output currently fans out to.
    pub fn fan_out(&self) -> usize {
        self.subscribers().len()
    }

    /// Pushes a clone of `item` onto every connected input. `T` must
    /// match the type the port was created with, or this panics.
    pub fn push<T: Clone + Send + 'static>(&self, item: T) {
        for subscriber in self.subscribers().iter() {
            let mut guard = lock(subscriber);
            let queue = guard.as_any_mut().downcast_mut::<Queue<T>>().expect(
                "aether: port item type mismatch (should have been caught at connect time)",
            );
            queue.push(item.clone());
        }
    }

    /// Signals every connected input that no more items will ever be
    /// pushed to this output. Called by a block on its own outputs once
    /// it is done producing. Closing twice is the same as closing once.
    ///
    /// An input connected to several outputs closes once all of them
    /// have.
    pub fn close(&self) {
        if self.closed.swap(true, Ordering::AcqRel) {
            return;
        }
        for subscriber in self.subscribers().iter() {
            lock(subscriber).upstream_closed(true);
        }
    }

    /// Whether [`OutputPort::close`] has been called (and the flowgraph
    /// hasn't reopened the output since).
    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }

    /// Undoes [`OutputPort::close`]: the flowgraph reopens a finished
    /// block's outputs when it starts the block again (see
    /// [`crate::Flowgraph::remove`]).
    pub(crate) fn reopen(&self) {
        if !self.closed.swap(false, Ordering::AcqRel) {
            return;
        }
        for subscriber in self.subscribers().iter() {
            lock(subscriber).upstream_closed(false);
        }
    }

    /// Registers `input` as a new destination of this output, so that
    /// future pushes and closes reach it too. Called by
    /// [`crate::Flowgraph::connect`]; not meant to be called directly.
    pub(crate) fn connect(&self, input: &InputPort) {
        input
            .queue
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .upstream_connected(true, self.closed.load(Ordering::Acquire));
        self.subscribers().push(input.queue.clone());
    }

    /// Stops delivering to `input`. Returns whether it was connected.
    pub(crate) fn disconnect(&self, input: &InputPort) -> bool {
        let mut subscribers = self.subscribers();
        let Some(at) = subscribers
            .iter()
            .position(|s| std::ptr::addr_eq(Arc::as_ptr(s), Arc::as_ptr(&input.queue)))
        else {
            return false;
        };
        subscribers.remove(at);
        input
            .queue
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .upstream_connected(false, self.closed.load(Ordering::Acquire));
        true
    }
}
