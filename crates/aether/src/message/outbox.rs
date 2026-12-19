use std::any::TypeId;
use std::cell::RefCell;
use std::rc::Rc;

use super::inbox::MessageInbox;
use super::queue::AnyQueue;

type SubscriberQueue = Rc<RefCell<dyn AnyQueue>>;

/// One message outbox on a block: sending a message delivers a clone of
/// it to every currently-connected [`MessageInbox`].
///
/// Created once, at block construction, with [`MessageOutbox::new`].
/// [`crate::Flowgraph::connect_message`] fans it out to additional
/// inboxes. An outbox with no connections silently discards whatever is
/// sent to it. Deliberately
/// separate from [`crate::port::OutputPort`]: messages are a distinct
/// channel from the data flow (see the [`crate::message`] module docs).
#[derive(Clone)]
pub struct MessageOutbox {
    subscribers: Rc<RefCell<Vec<SubscriberQueue>>>,
    type_id: TypeId,
    type_name: &'static str,
}

impl MessageOutbox {
    /// Creates a new, disconnected outbox for messages of type `M`.
    pub fn new<M: 'static>() -> Self {
        MessageOutbox {
            subscribers: Rc::new(RefCell::new(Vec::new())),
            type_id: TypeId::of::<M>(),
            type_name: std::any::type_name::<M>(),
        }
    }

    /// The [`TypeId`] of the messages this outbox sends, used by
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

    /// How many inboxes this outbox currently fans out to.
    pub fn fan_out(&self) -> usize {
        self.subscribers.borrow().len()
    }

    /// Sends a clone of `message` to every connected inbox. `M` must
    /// match the type this outbox was created with, or this panics.
    pub fn send<M: Clone + 'static>(&self, message: M) {
        for subscriber in self.subscribers.borrow().iter() {
            let mut guard = subscriber.borrow_mut();
            let queue = guard
                .as_any_mut()
                .downcast_mut::<super::queue::Queue<M>>()
                .expect("aether: message type mismatch (should have been caught at connect time)");
            queue.push(message.clone());
        }
    }

    /// Registers `inbox` as a new destination of this outbox, so that
    /// future sends reach it too. Called by
    /// [`crate::Flowgraph::connect_message`]; not meant to be called
    /// directly.
    pub(crate) fn connect(&self, inbox: &MessageInbox) {
        self.subscribers.borrow_mut().push(inbox.queue.clone());
    }

    /// Stops delivering to `inbox`. Returns whether it was connected.
    pub(crate) fn disconnect(&self, inbox: &MessageInbox) -> bool {
        let mut subscribers = self.subscribers.borrow_mut();
        let Some(at) = subscribers
            .iter()
            .position(|s| std::ptr::addr_eq(Rc::as_ptr(s), Rc::as_ptr(&inbox.queue)))
        else {
            return false;
        };
        subscribers.remove(at);
        true
    }
}
