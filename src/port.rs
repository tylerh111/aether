//! Typed, type-erased connections between blocks.
//!
//! An [`OutputPort`] broadcasts every pushed item to all of its
//! connected [`InputPort`]s — one output may fan out to any number of
//! downstream inputs (including zero, in which case pushed items are
//! simply discarded). Every input a block declares owns its own
//! private, single-producer queue, created once at construction;
//! [`crate::Flowgraph::connect`] wires the two together by registering
//! an [`InputPort`]'s queue as a subscriber of an [`OutputPort`] — it
//! never mutates the [`InputPort`] itself.
//!
//! Closing an output (done automatically by source/transform blocks once
//! they have no more data to emit) closes every currently-subscribed
//! input, telling each consumer that no further items will ever arrive
//! on that edge — similar to dropping the sending half of a channel.

use std::any::{Any, TypeId};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

trait AnyQueue: Any {
    fn as_any_mut(&mut self) -> &mut dyn Any;
    fn len(&self) -> usize;
    fn is_closed(&self) -> bool;
    fn close(&mut self);
}

struct Queue<T> {
    items: VecDeque<T>,
    closed: bool,
}

impl<T: 'static> AnyQueue for Queue<T> {
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn len(&self) -> usize {
        self.items.len()
    }

    fn is_closed(&self) -> bool {
        self.closed
    }

    fn close(&mut self) {
        self.closed = true;
    }
}

/// One input socket on a block: a private queue that only the owning
/// block's [`InputPort::pop`] ever reads from.
///
/// Created once, at block construction, with [`InputPort::new`]; never
/// mutated afterward. [`crate::Flowgraph::connect`] registers it as a
/// subscriber of zero or more [`OutputPort`]s.
#[derive(Clone)]
pub struct InputPort {
    queue: Rc<RefCell<dyn AnyQueue>>,
    type_id: TypeId,
    type_name: &'static str,
}

impl InputPort {
    /// Creates a new, empty, disconnected input port carrying items of
    /// type `T`.
    pub fn new<T: 'static>() -> Self {
        InputPort {
            queue: Rc::new(RefCell::new(Queue::<T> {
                items: VecDeque::new(),
                closed: false,
            })),
            type_id: TypeId::of::<T>(),
            type_name: std::any::type_name::<T>(),
        }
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
        self.queue.borrow().len()
    }

    /// Whether this port currently has no buffered items.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Whether every [`OutputPort`] this input was connected to (there
    /// may have been more than one) has closed. An input that was never
    /// connected to anything is never closed.
    pub fn is_closed(&self) -> bool {
        self.queue.borrow().is_closed()
    }

    /// Pops the oldest buffered item, if any. `T` must match the type
    /// the port was created with, or this panics.
    pub fn pop<T: 'static>(&self) -> Option<T> {
        let mut guard = self.queue.borrow_mut();
        let queue = guard
            .as_any_mut()
            .downcast_mut::<Queue<T>>()
            .expect("aether: port item type mismatch (should have been caught at connect time)");
        queue.items.pop_front()
    }
}

/// One output socket on a block: pushing an item broadcasts a clone of
/// it to every currently-connected [`InputPort`].
///
/// Created once, at block construction, with [`OutputPort::new`].
/// [`crate::Flowgraph::connect`] fans it out to additional inputs by
/// calling [`OutputPort::connect`]. An output with no connections
/// silently discards whatever is pushed to it.
#[derive(Clone)]
pub struct OutputPort {
    subscribers: Rc<RefCell<Vec<SubscriberQueue>>>,
    type_id: TypeId,
    type_name: &'static str,
}

type SubscriberQueue = Rc<RefCell<dyn AnyQueue>>;

impl OutputPort {
    /// Creates a new, disconnected output port carrying items of type
    /// `T`.
    pub fn new<T: 'static>() -> Self {
        OutputPort {
            subscribers: Rc::new(RefCell::new(Vec::new())),
            type_id: TypeId::of::<T>(),
            type_name: std::any::type_name::<T>(),
        }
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

    /// How many inputs this output currently fans out to.
    pub fn fan_out(&self) -> usize {
        self.subscribers.borrow().len()
    }

    /// Pushes a clone of `item` onto every connected input. `T` must
    /// match the type the port was created with, or this panics.
    pub fn push<T: Clone + 'static>(&self, item: T) {
        for subscriber in self.subscribers.borrow().iter() {
            let mut guard = subscriber.borrow_mut();
            let queue = guard.as_any_mut().downcast_mut::<Queue<T>>().expect(
                "aether: port item type mismatch (should have been caught at connect time)",
            );
            queue.items.push_back(item.clone());
        }
    }

    /// Signals every connected input that no more items will ever be
    /// pushed to this output. Called by a block on its own outputs once
    /// it is done producing.
    pub fn close(&self) {
        for subscriber in self.subscribers.borrow().iter() {
            subscriber.borrow_mut().close();
        }
    }

    /// Registers `input` as a new destination of this output, so that
    /// future pushes and closes reach it too. Called by
    /// [`crate::Flowgraph::connect`]; not meant to be called directly.
    pub(crate) fn connect(&self, input: &InputPort) {
        self.subscribers.borrow_mut().push(input.queue.clone());
    }
}
