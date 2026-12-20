use std::any::TypeId;
use std::sync::{Arc, Mutex, MutexGuard};

use crate::channel;

use super::envelope::{Envelope, Source};
use super::listener::{self, Listener};

/// Decides, per message, whether a stream delivers it: the part of a
/// listener's filters that looks at the payload.
pub(crate) type PayloadCheck = Arc<dyn Fn(&Envelope) -> bool + Send + Sync>;

/// One stream out of an emitter.
struct Route {
    inbox: listener::Shared,
    source: Option<Source>,
    check: Option<PayloadCheck>,
}

/// One emitter on a block: sending a message delivers it to every
/// listener that hears this emitter.
///
/// Created once, at block construction, and never replaced. An emitter
/// no listener hears discards what it sends.
#[derive(Clone)]
pub struct Emitter {
    routes: Arc<Mutex<Vec<Route>>>,
    type_id: TypeId,
    type_name: &'static str,
    channel: &'static str,
    name: Option<&'static str>,
}

impl Emitter {
    /// A new emitter for messages of type `M`.
    pub fn new<M: 'static>() -> Self {
        Emitter {
            routes: Arc::new(Mutex::new(Vec::new())),
            type_id: TypeId::of::<M>(),
            type_name: std::any::type_name::<M>(),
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
    /// unnamed emitter is called `emit0`, `emit1`, ... by its index.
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

    /// The [`TypeId`] of the messages this emitter sends.
    pub fn type_id(&self) -> TypeId {
        self.type_id
    }

    /// A human-readable name of the message type, used in error
    /// messages.
    pub fn type_name(&self) -> &'static str {
        self.type_name
    }

    /// How many listeners hear this emitter.
    pub fn fan_out(&self) -> usize {
        self.lock().len()
    }

    fn lock(&self) -> MutexGuard<'_, Vec<Route>> {
        self.routes.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Sends `message` to every listener that hears this emitter. `M`
    /// must be the emitter's type, or this panics.
    pub fn send<M: Send + Sync + 'static>(&self, message: M) {
        assert!(
            TypeId::of::<M>() == self.type_id,
            "aether: emitter sends {}, not {}",
            self.type_name,
            std::any::type_name::<M>()
        );
        self.send_envelope(Envelope::new(message));
    }

    /// Sends a message already in an envelope; its type must be the
    /// emitter's.
    pub(crate) fn send_envelope(&self, mut envelope: Envelope) {
        let routes = self.lock();
        for route in routes.iter() {
            envelope.source = route.source;
            if route.check.as_ref().is_some_and(|check| !check(&envelope)) {
                continue;
            }
            listener::lock(&route.inbox).push(envelope.clone());
        }
    }

    /// Starts delivering to `listener`, as stream `source`, delivering
    /// only what `check` admits if given.
    pub(crate) fn connect(
        &self,
        listener: &Listener,
        source: Option<Source>,
        check: Option<PayloadCheck>,
    ) {
        self.lock().push(Route {
            inbox: listener.inbox.clone(),
            source,
            check,
        });
    }

    /// Stops delivering to `listener`. Returns whether it was connected.
    pub(crate) fn disconnect(&self, listener: &Listener) -> bool {
        let mut routes = self.lock();
        let Some(at) = routes
            .iter()
            .position(|r| Arc::ptr_eq(&r.inbox, &listener.inbox))
        else {
            return false;
        };
        routes.remove(at);
        true
    }
}
