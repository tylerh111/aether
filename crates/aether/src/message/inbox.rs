use std::any::TypeId;
use std::cell::RefCell;
use std::rc::Rc;

use super::queue::{AnyQueue, Queue};

/// One message inbox on a block: a private queue that only the owning
/// block's [`MessageInbox::try_recv`] ever reads from.
///
/// Created once, at block construction, with [`MessageInbox::new`];
/// never mutated afterward. [`crate::Flowgraph::connect_message`]
/// registers it as a subscriber of zero or more [`super::MessageOutbox`]s.
/// Deliberately separate from [`crate::port::InputPort`]: messages are a
/// distinct channel from the data flow, delivered on their own schedule
/// (see [`crate::Block::handle_messages`]) rather than polled from
/// [`crate::Block::work`].
#[derive(Clone)]
pub struct MessageInbox {
    pub(super) queue: Rc<RefCell<dyn AnyQueue>>,
    type_id: TypeId,
    type_name: &'static str,
}

impl MessageInbox {
    /// Creates a new, empty, disconnected, unbounded inbox for messages
    /// of type `M`.
    pub fn new<M: 'static>() -> Self {
        Self::with_capacity::<M>(None)
    }

    /// Creates a new, empty, disconnected inbox for messages of type
    /// `M`, holding at most `capacity` messages (dropping the oldest
    /// once full) if given, or unbounded if `None`.
    pub fn with_capacity<M: 'static>(capacity: Option<usize>) -> Self {
        MessageInbox {
            queue: Rc::new(RefCell::new(Queue::<M>::new(capacity))),
            type_id: TypeId::of::<M>(),
            type_name: std::any::type_name::<M>(),
        }
    }

    /// The [`TypeId`] of the messages this inbox accepts, used by
    /// [`crate::Flowgraph::connect_message`] to reject mismatched
    /// connections.
    pub fn type_id(&self) -> TypeId {
        self.type_id
    }

    /// A human-readable name of the message type, used in error
    /// messages.
    pub fn type_name(&self) -> &'static str {
        self.type_name
    }

    /// Number of messages currently waiting in this inbox.
    pub fn len(&self) -> usize {
        self.queue.borrow().len()
    }

    /// Whether this inbox currently has no waiting messages.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Whether `self` and `other` are the same inbox.
    pub(crate) fn same(&self, other: &MessageInbox) -> bool {
        std::ptr::addr_eq(Rc::as_ptr(&self.queue), Rc::as_ptr(&other.queue))
    }

    /// Moves every waiting message to `other`, which must carry the same
    /// message type.
    pub(crate) fn move_into(&self, other: &MessageInbox) {
        if self.same(other) {
            return;
        }
        let mut theirs = other.queue.borrow_mut();
        self.queue.borrow_mut().move_into(&mut *theirs);
    }

    /// Pops the oldest waiting message, if any. `M` must match the type
    /// this inbox was created with, or this panics.
    pub fn try_recv<M: 'static>(&self) -> Option<M> {
        let mut guard = self.queue.borrow_mut();
        let queue = guard
            .as_any_mut()
            .downcast_mut::<Queue<M>>()
            .expect("aether: message type mismatch (should have been caught at connect time)");
        queue.items.pop_front()
    }
}
