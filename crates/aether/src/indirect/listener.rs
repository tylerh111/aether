use std::any::TypeId;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};

use crate::channel::{self, Admit, Channel, DropOldest, Loss, Lossless};
use crate::plane::Signal;

use super::envelope::{Envelope, Source};

/// A listener's queue, shared with every emitter it hears.
pub(super) struct Inbox {
    items: VecDeque<Envelope>,
    /// The listener's own loss policy, from its capacity or a spec;
    /// wins over `channel`.
    own: Option<Arc<dyn Loss>>,
    /// The loss policy of the listener's channel.
    channel: Arc<dyn Loss>,
    /// Counts every message added, so a scheduler can tell whether any
    /// arrived since it last looked.
    arrivals: u64,
    /// Wakes the flowgraph's planes when a message arrives.
    signal: Option<Arc<Signal>>,
}

impl Inbox {
    pub(super) fn push(&mut self, envelope: Envelope) {
        let loss = self.own.as_ref().unwrap_or(&self.channel);
        match loss.admit(self.items.len()) {
            Admit::Keep => {}
            Admit::DropOldest => {
                self.items.pop_front();
            }
            Admit::DropNew => return,
        }
        self.arrivals = self.arrivals.wrapping_add(1);
        self.items.push_back(envelope);
        if let Some(signal) = &self.signal {
            signal.sent();
        }
    }
}

pub(super) type Shared = Arc<Mutex<Inbox>>;

pub(super) fn lock(inbox: &Shared) -> MutexGuard<'_, Inbox> {
    inbox.lock().unwrap_or_else(|e| e.into_inner())
}

/// One listener on a block: a queue of messages that only the owning
/// block reads, filled by the emitters it hears.
///
/// Created once, at block construction, and never replaced. Which
/// emitters it hears is the flowgraph's to decide: spec authors route
/// them with filters ([`crate::Flowgraph::listen`]), or connect one
/// emitter directly ([`crate::Flowgraph::connect_message`]).
///
/// A **typed** listener ([`Listener::new`]) hears only messages of its
/// type. An **untyped** one ([`Listener::any`]) hears any type, and its
/// block reads [`Envelope`]s.
#[derive(Clone)]
pub struct Listener {
    pub(super) inbox: Shared,
    /// `None` for an untyped listener.
    accepts: Option<(TypeId, &'static str)>,
    channel: &'static str,
    name: Option<&'static str>,
}

impl Listener {
    /// A new, empty listener for messages of type `M`, with no capacity
    /// of its own (it follows its channel's loss policy).
    pub fn new<M: 'static>() -> Self {
        Self::with_capacity::<M>(None)
    }

    /// A new, empty listener for messages of type `M`, holding at most
    /// `capacity` messages (dropping the oldest once full) if given.
    pub fn with_capacity<M: 'static>(capacity: Option<usize>) -> Self {
        Self::make(
            Some((TypeId::of::<M>(), std::any::type_name::<M>())),
            capacity,
        )
    }

    /// A new, empty, untyped listener: it hears messages of any type
    /// its filters admit. Read it with [`Listener::try_recv_envelope`].
    pub fn any() -> Self {
        Self::make(None, None)
    }

    /// [`Listener::any`] holding at most `capacity` messages.
    pub fn any_with_capacity(capacity: Option<usize>) -> Self {
        Self::make(None, capacity)
    }

    fn make(accepts: Option<(TypeId, &'static str)>, capacity: Option<usize>) -> Self {
        Listener {
            inbox: Arc::new(Mutex::new(Inbox {
                items: VecDeque::new(),
                own: capacity.map(|capacity| Arc::new(DropOldest { capacity }) as Arc<dyn Loss>),
                channel: Arc::new(Lossless),
                arrivals: 0,
                signal: None,
            })),
            accepts,
            channel: channel::MESSAGES,
            name: None,
        }
    }

    /// Puts the port on indirect-flow channel `channel` instead of
    /// [`channel::MESSAGES`]. See [`crate::channel`].
    pub fn on(mut self, channel: &'static str) -> Self {
        self.channel = channel;
        self
    }

    /// Names the port, so specs and filters can find it by name. An
    /// unnamed listener is called `listen0`, `listen1`, ... by its index.
    pub fn named(mut self, name: &'static str) -> Self {
        self.name = Some(name);
        self
    }

    /// The channel the port is on.
    pub fn channel(&self) -> &'static str {
        self.channel
    }

    /// The name the block gave the port, if any.
    pub fn port_name(&self) -> Option<&'static str> {
        self.name
    }

    /// Whether this is an untyped listener ([`Listener::any`]).
    pub fn is_untyped(&self) -> bool {
        self.accepts.is_none()
    }

    /// Whether the listener can hear messages of type `type_id`.
    pub fn accepts(&self, type_id: TypeId) -> bool {
        self.accepts.is_none_or(|(t, _)| t == type_id)
    }

    /// The type of message the listener hears; [`Envelope`]'s for an
    /// untyped listener.
    pub fn type_id(&self) -> TypeId {
        self.accepts.map_or(TypeId::of::<Envelope>(), |(t, _)| t)
    }

    /// The name of the type it hears (`"any"` for an untyped listener),
    /// for messages.
    pub fn type_name(&self) -> &'static str {
        self.accepts.map_or("any", |(_, n)| n)
    }

    /// How many messages have arrived, ever.
    pub(crate) fn arrivals(&self) -> u64 {
        lock(&self.inbox).arrivals
    }

    /// Takes `channel`'s loss policy, used unless the listener has one of
    /// its own.
    pub(crate) fn apply(&self, channel: &Channel) {
        lock(&self.inbox).channel = channel.loss_policy().clone();
    }

    /// Wakes `signal` whenever a message arrives.
    pub(crate) fn wake(&self, signal: &Arc<Signal>) {
        lock(&self.inbox).signal = Some(signal.clone());
    }

    /// Gives the listener a loss policy of its own, which wins over its
    /// channel's (or, with `None`, takes that away).
    pub fn set_loss(&self, loss: Option<Arc<dyn Loss>>) {
        lock(&self.inbox).own = loss;
    }

    /// Number of messages currently waiting.
    pub fn len(&self) -> usize {
        lock(&self.inbox).items.len()
    }

    /// Whether no messages are waiting.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Whether `self` and `other` are the same listener.
    pub(crate) fn same(&self, other: &Listener) -> bool {
        Arc::ptr_eq(&self.inbox, &other.inbox)
    }

    /// Moves every waiting message `other` can hear to `other`.
    pub(crate) fn move_into(&self, other: &Listener) {
        if self.same(other) {
            return;
        }
        let items: Vec<Envelope> = lock(&self.inbox).items.drain(..).collect();
        let mut theirs = lock(&other.inbox);
        for envelope in items {
            if other.accepts(envelope.type_id) {
                theirs.push(envelope);
            }
        }
    }

    /// Takes the oldest waiting message, if it's an `M`. On a typed
    /// listener, `M` must be its type, or this panics; on an untyped
    /// one, a message of another type is left waiting.
    pub fn try_recv<M: Clone + Send + Sync + 'static>(&self) -> Option<M> {
        self.recv_with::<M>().map(|(m, _)| m)
    }

    /// [`Listener::try_recv`], with the stream the message came by.
    pub fn recv_with<M: Clone + Send + Sync + 'static>(&self) -> Option<(M, Option<Source>)> {
        if let Some((t, name)) = self.accepts {
            assert!(
                t == TypeId::of::<M>(),
                "aether: listener hears {name}, not {}",
                std::any::type_name::<M>()
            );
        }
        let mut inbox = lock(&self.inbox);
        if !inbox.items.front()?.is::<M>() {
            return None;
        }
        let envelope = inbox.items.pop_front()?;
        drop(inbox);
        let source = envelope.source;
        let payload = envelope
            .into_payload::<M>()
            .unwrap_or_else(|_| unreachable!("the type was just checked"));
        Some((payload, source))
    }

    /// Takes the oldest waiting message, whatever its type.
    pub fn try_recv_envelope(&self) -> Option<Envelope> {
        lock(&self.inbox).items.pop_front()
    }
}
