//! [`Envelope`]: a message, and the stream it came by.

use std::any::{Any, TypeId};
use std::fmt;
use std::sync::Arc;

use crate::flowgraph::BlockId;

/// The sending end of the stream a message came by: an emitter of a
/// block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Source {
    /// The block that sent it.
    pub block: BlockId,
    /// The index of the block's emitter.
    pub port: usize,
}

/// A message, as a listener receives it: the payload, its type, and the
/// stream it came by. Untyped listeners ([`Listener::any`](super::Listener::any))
/// receive these; typed ones unwrap them.
#[derive(Clone)]
pub struct Envelope {
    pub(crate) source: Option<Source>,
    pub(crate) payload: Arc<dyn Any + Send + Sync>,
    pub(crate) type_id: TypeId,
    pub(crate) type_name: &'static str,
}

impl Envelope {
    /// A message not sent by any block (sent through an emitter that's
    /// not in a flowgraph, or by the flowgraph itself).
    pub fn new<M: Send + Sync + 'static>(message: M) -> Self {
        Envelope {
            source: None,
            payload: Arc::new(message),
            type_id: TypeId::of::<M>(),
            type_name: std::any::type_name::<M>(),
        }
    }

    /// The emitter it came from, if a block sent it.
    pub fn source(&self) -> Option<Source> {
        self.source
    }

    /// Whether the payload is an `M`.
    pub fn is<M: 'static>(&self) -> bool {
        self.type_id == TypeId::of::<M>()
    }

    /// The payload, if it's an `M`.
    pub fn downcast_ref<M: 'static>(&self) -> Option<&M> {
        self.payload.downcast_ref::<M>()
    }

    /// The payload's type.
    pub fn type_id(&self) -> TypeId {
        self.type_id
    }

    /// The payload's type name, for messages.
    pub fn type_name(&self) -> &'static str {
        self.type_name
    }

    /// The payload, taken out if this is its only envelope and cloned
    /// otherwise; `Err(self)` if it isn't an `M`.
    pub fn into_payload<M: Clone + Send + Sync + 'static>(self) -> Result<M, Self> {
        if !self.is::<M>() {
            return Err(self);
        }
        let payload = self
            .payload
            .downcast::<M>()
            .expect("the type was just checked");
        Ok(Arc::try_unwrap(payload).unwrap_or_else(|shared| (*shared).clone()))
    }
}

impl fmt::Debug for Envelope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Envelope")
            .field("source", &self.source)
            .field("type", &self.type_name)
            .finish_non_exhaustive()
    }
}
