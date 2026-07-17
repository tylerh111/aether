//! Typed, type-erased connections between blocks.
//!
//! A [`Port`] is a small handle around a shared, single-producer /
//! single-consumer queue. Every block creates its own ports at
//! construction time (so it knows the concrete item type), and
//! [`crate::Flowgraph::connect`] wires an output [`Port`] to a downstream
//! input [`Port`] by cloning the handle — after that, both sides refer to
//! the same underlying queue.
//!
//! Closing a port (done automatically by source/transform blocks once
//! they have no more data to emit) tells the consumer on the other end
//! that no further items will ever arrive, similar to dropping the
//! sending half of a channel.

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

/// A handle to one end of a connection between two blocks.
///
/// Every block owns one `Port` per input/output it declares. Before a
/// block is connected, its ports are live but disconnected queues of the
/// right type; [`crate::Flowgraph::connect`] makes an output and an input
/// port refer to the same underlying queue.
#[derive(Clone)]
pub struct Port {
    queue: Rc<RefCell<dyn AnyQueue>>,
    type_id: TypeId,
    type_name: &'static str,
}

impl Port {
    /// Creates a new, empty, disconnected port carrying items of type `T`.
    pub fn new<T: 'static>() -> Self {
        Port {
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

    /// Whether the producing end has signaled that no more items will
    /// ever be pushed.
    pub fn is_closed(&self) -> bool {
        self.queue.borrow().is_closed()
    }

    /// Signals that no more items will ever be pushed to this port.
    /// Called by a block on its own output ports once it is done
    /// producing.
    pub fn close(&self) {
        self.queue.borrow_mut().close();
    }

    /// Pushes an item onto this port. `T` must match the type the port
    /// was created with, or this panics.
    pub fn push<T: 'static>(&self, item: T) {
        self.with_queue_mut::<T, _>(|q| q.items.push_back(item))
    }

    /// Pops the oldest buffered item, if any.
    pub fn pop<T: 'static>(&self) -> Option<T> {
        self.with_queue_mut::<T, _>(|q| q.items.pop_front())
    }

    fn with_queue_mut<T: 'static, R>(&self, f: impl FnOnce(&mut Queue<T>) -> R) -> R {
        let mut guard = self.queue.borrow_mut();
        let queue = guard
            .as_any_mut()
            .downcast_mut::<Queue<T>>()
            .expect("aether: port item type mismatch (should have been caught at connect time)");
        f(queue)
    }
}
