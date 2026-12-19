use std::any::TypeId;
use std::cell::RefCell;
use std::rc::Rc;

use super::input::InputPort;
use super::queue::AnyQueue;
use super::queue::Queue;

type SubscriberQueue = Rc<RefCell<dyn AnyQueue>>;

/// One output socket on a block: pushing an item broadcasts a clone of
/// it to every currently-connected [`InputPort`].
///
/// Created once, at block construction, with [`OutputPort::new`].
/// [`crate::Flowgraph::connect`] fans it out to additional inputs. An
/// output with no connections silently discards whatever is pushed to it.
#[derive(Clone)]
pub struct OutputPort {
    subscribers: Rc<RefCell<Vec<SubscriberQueue>>>,
    type_id: TypeId,
    type_name: &'static str,
}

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
        input.queue.borrow_mut().add_upstream();
        self.subscribers.borrow_mut().push(input.queue.clone());
    }
}
