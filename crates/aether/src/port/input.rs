use std::any::TypeId;
use std::sync::{Arc, Mutex, MutexGuard};

use super::queue::{AnyQueue, Queue};
use crate::channel::{self, Channel};

/// One input socket on a block: a private queue that only the owning
/// block's [`InputPort::pop`] ever reads from.
///
/// Created once, at block construction, with [`InputPort::new`]; never
/// mutated afterward. [`crate::Flowgraph::connect`] registers it as a
/// subscriber of zero or more [`super::OutputPort`]s.
#[derive(Clone)]
pub struct InputPort {
    pub(super) queue: Arc<Mutex<dyn AnyQueue>>,
    type_id: TypeId,
    type_name: &'static str,
    channel: &'static str,
    name: Option<&'static str>,
}

/// Locks a port's queue. A block that panicked while holding it leaves
/// it as it was.
pub(super) fn lock(queue: &Mutex<dyn AnyQueue>) -> MutexGuard<'_, dyn AnyQueue> {
    queue.lock().unwrap_or_else(|e| e.into_inner())
}

impl InputPort {
    /// Creates a new, empty, disconnected input port carrying items of
    /// type `T`.
    pub fn new<T: Send + 'static>() -> Self {
        InputPort {
            queue: Arc::new(Mutex::new(Queue::<T>::new())),
            type_id: TypeId::of::<T>(),
            type_name: std::any::type_name::<T>(),
            channel: channel::DATA,
            name: None,
        }
    }

    /// Names the port, so specs can find it by name. An unnamed port is
    /// called `in0`, `in1`, ... by its index.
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

    /// How many items have arrived and upstream changes happened, ever.
    pub(crate) fn arrivals(&self) -> u64 {
        lock(&self.queue).arrivals()
    }

    /// Takes `channel`'s policies.
    pub(crate) fn apply(&self, channel: &Channel) {
        lock(&self.queue).set_policies(
            channel.lifecycle_policy().clone(),
            channel.loss_policy().clone(),
        );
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

    /// Number of items currently buffered on this port.
    pub fn len(&self) -> usize {
        lock(&self.queue).len()
    }

    /// Whether this port currently has no buffered items.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Whether every [`super::OutputPort`] this input is connected to
    /// (there may be more than one) has closed. An input connected to
    /// nothing is never closed: it waits for an upstream, which is what
    /// lets a flowgraph replace a block's upstream while it runs.
    pub fn is_closed(&self) -> bool {
        lock(&self.queue).is_closed()
    }

    /// Whether any output has been connected to this input. An input
    /// that isn't connected never receives anything and never closes.
    pub fn is_connected(&self) -> bool {
        lock(&self.queue).upstreams() > 0
    }

    /// Whether `self` and `other` are the same port.
    pub(crate) fn same(&self, other: &InputPort) -> bool {
        std::ptr::addr_eq(Arc::as_ptr(&self.queue), Arc::as_ptr(&other.queue))
    }

    /// Moves every buffered item to `other`, which must carry the same
    /// item type. Returns how many moved.
    pub(crate) fn move_into(&self, other: &InputPort) -> usize {
        if self.same(other) {
            return 0;
        }
        let mut theirs = lock(&other.queue);
        lock(&self.queue).move_into(&mut *theirs)
    }

    /// Pops the oldest buffered item, if any. `T` must match the type
    /// the port was created with, or this panics.
    pub fn pop<T: Send + 'static>(&self) -> Option<T> {
        let mut guard = lock(&self.queue);
        let queue = guard
            .as_any_mut()
            .downcast_mut::<Queue<T>>()
            .expect("aether: port item type mismatch (should have been caught at connect time)");
        queue.items.pop_front()
    }
}
