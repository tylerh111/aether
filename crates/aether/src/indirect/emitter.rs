use std::any::TypeId;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard};

use crate::channel::{self, Unheard, Unrouted};

use super::envelope::{Envelope, Source};
use super::listener::{self, Listener};
use super::report::ErrorReport;

/// Decides, per message, whether a stream delivers it: the part of a
/// listener's filters that looks at the payload.
pub(crate) type PayloadCheck = Arc<dyn Fn(&Envelope) -> bool + Send + Sync>;

/// One stream out of an emitter.
struct Route {
    inbox: listener::Shared,
    source: Option<Source>,
    check: Option<PayloadCheck>,
}

/// What an emitter shares with its clones.
#[derive(Default)]
struct Inner {
    routes: Vec<Route>,
    /// The name of the block it's on, once the block is in a flowgraph.
    owner: String,
    /// The channel's unrouted policy, once the block is in a flowgraph.
    unrouted: Option<Arc<dyn Unrouted>>,
}

/// One emitter on a block: sending a message delivers it to every
/// listener that hears this emitter.
///
/// Created once, at block construction, and never replaced. What an
/// emitter no listener hears goes to its channel's
/// [`Unrouted`] policy: `messages` drops it, `errors` logs it.
#[derive(Clone)]
pub struct Emitter {
    inner: Arc<Mutex<Inner>>,
    type_id: TypeId,
    type_name: &'static str,
    channel: &'static str,
    name: Option<&'static str>,
}

impl Emitter {
    /// A new emitter for messages of type `M`.
    pub fn new<M: 'static>() -> Self {
        Emitter {
            inner: Arc::new(Mutex::new(Inner::default())),
            type_id: TypeId::of::<M>(),
            type_name: std::any::type_name::<M>(),
            channel: channel::MESSAGES,
            name: None,
        }
    }

    /// An emitter for [`ErrorReport`]s on the
    /// [`errors`](channel::ERRORS) channel, named `errors`. Send with
    /// [`Emitter::report`].
    pub fn errors() -> Self {
        Emitter::new::<ErrorReport>()
            .on(channel::ERRORS)
            .named("errors")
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
        self.lock().routes.len()
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Takes the name of the block it's on and its channel's unrouted
    /// policy; `None` drops what nobody hears.
    pub(crate) fn equip(&self, owner: &str, unrouted: Option<Arc<dyn Unrouted>>) {
        let mut inner = self.lock();
        if inner.owner != owner {
            inner.owner = owner.to_string();
        }
        inner.unrouted = unrouted;
    }

    /// Sends an [`ErrorReport`] of `message`, from the block this
    /// emitter is on. The emitter must send `ErrorReport`s (see
    /// [`Emitter::errors`]), or this panics.
    pub fn report(&self, message: impl fmt::Display) {
        let origin = self.lock().owner.clone();
        self.send(ErrorReport::new(origin, message.to_string()));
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
        let inner = self.lock();
        let mut heard = false;
        for route in inner.routes.iter() {
            envelope.source = route.source;
            if route.check.as_ref().is_some_and(|check| !check(&envelope)) {
                continue;
            }
            listener::lock(&route.inbox).push(envelope.clone());
            heard = true;
        }
        if heard {
            return;
        }
        let Some(unrouted) = inner.unrouted.clone() else {
            return;
        };
        let origin = inner.owner.clone();
        drop(inner);
        envelope.source = None;
        unrouted.unheard(&Unheard {
            channel: self.channel,
            origin: &origin,
            envelope: &envelope,
        });
    }

    /// Starts delivering to `listener`, as stream `source`, delivering
    /// only what `check` admits if given.
    pub(crate) fn connect(
        &self,
        listener: &Listener,
        source: Option<Source>,
        check: Option<PayloadCheck>,
    ) {
        self.lock().routes.push(Route {
            inbox: listener.inbox.clone(),
            source,
            check,
        });
    }

    /// Stops delivering to `listener`. Returns whether it was connected.
    pub(crate) fn disconnect(&self, listener: &Listener) -> bool {
        let mut inner = self.lock();
        let routes = &mut inner.routes;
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
