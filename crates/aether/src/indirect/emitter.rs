use std::any::TypeId;
use std::cell::RefCell;
use std::rc::Rc;

use crate::channel;

use super::listener::Listener;
use super::queue::AnyQueue;

type SubscriberQueue = Rc<RefCell<dyn AnyQueue>>;

/// One emitter on a block: sending a message delivers a clone of
/// it to every currently-connected [`Listener`].
///
/// Created once, at block construction, with [`Emitter::new`].
/// [`crate::Flowgraph::connect_message`] fans it out to additional
/// listeners. An emitter with no connections silently discards whatever is
/// sent to it. Deliberately
/// separate from [`crate::port::OutputPort`]: messages are a distinct
/// channel from the direct flow (see the [`crate::indirect`] module docs).
#[derive(Clone)]
pub struct Emitter {
    subscribers: Rc<RefCell<Vec<SubscriberQueue>>>,
    type_id: TypeId,
    type_name: &'static str,
    channel: &'static str,
}

impl Emitter {
    /// Creates a new, disconnected emitter for messages of type `M`.
    pub fn new<M: 'static>() -> Self {
        Emitter {
            subscribers: Rc::new(RefCell::new(Vec::new())),
            type_id: TypeId::of::<M>(),
            type_name: std::any::type_name::<M>(),
            channel: channel::MESSAGES,
        }
    }

    /// Puts the port on indirect-flow channel `channel` instead of
    /// [`channel::MESSAGES`]. See [`crate::channel`].
    pub fn on(mut self, channel: &'static str) -> Self {
        self.channel = channel;
        self
    }

    /// The channel the port is on.
    pub fn channel(&self) -> &'static str {
        self.channel
    }

    /// The [`TypeId`] of the messages this emitter sends, used by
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

    /// How many listeners this emitter currently fans out to.
    pub fn fan_out(&self) -> usize {
        self.subscribers.borrow().len()
    }

    /// Sends a clone of `message` to every connected listener. `M` must
    /// match the type this emitter was created with, or this panics.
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

    /// Registers `listener` as a new destination of this emitter, so that
    /// future sends reach it too. Called by
    /// [`crate::Flowgraph::connect_message`]; not meant to be called
    /// directly.
    pub(crate) fn connect(&self, listener: &Listener) {
        self.subscribers.borrow_mut().push(listener.queue.clone());
    }

    /// Stops delivering to `listener`. Returns whether it was connected.
    pub(crate) fn disconnect(&self, listener: &Listener) -> bool {
        let mut subscribers = self.subscribers.borrow_mut();
        let Some(at) = subscribers
            .iter()
            .position(|s| std::ptr::addr_eq(Rc::as_ptr(s), Rc::as_ptr(&listener.queue)))
        else {
            return false;
        };
        subscribers.remove(at);
        true
    }
}
