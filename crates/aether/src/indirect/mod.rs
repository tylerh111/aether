//! Indirect flow: [`Emitter`]s and [`Listener`]s, a second way for
//! blocks to reach each other, separate from the direct flow of
//! [`crate::port`].
//!
//! In direct flow, an output is wired to an input and carries the data
//! stream. Indirect flow carries messages: events and control, such as
//! alerts, parameter changes and status. The core's channels for it are
//! `messages` and `errors` (for [`ErrorReport`]s); see [`crate::channel`].
//!
//! An [`Emitter`] delivers a clone of every message it sends to each
//! [`Listener`] connected to it, the same fan-out as
//! [`crate::port::OutputPort`]. [`crate::Flowgraph::connect_message`]
//! connects an emitter to a listener (spec files declare these under
//! `message_connections`, apart from `connections`).
//! [`crate::Flowgraph::run`] hands every block's waiting messages to
//! [`crate::Block::handle_messages`] in a pass separate from
//! [`crate::Block::work`], so a block's data processing and its message
//! handling never interleave within one call.
//!
//! Unlike direct flow, indirect flow has no end of stream: a listener
//! never closes. And a listener with a capacity drops its oldest message
//! once full, where direct flow never drops anything.
//!
//! Most blocks have no listeners or emitters ([`crate::Block`]'s
//! methods for them default to "none"). A block opts in by declaring
//! [`Listener`] or [`Emitter`] fields and overriding
//! [`crate::Block::num_listeners`] and the like. See
//! [`crate::blocks::sink::MessageLog`] (a listener) and
//! [`crate::blocks::transform::Threshold`] (an emitter) for examples.

mod emitter;
mod envelope;
mod listener;
mod report;

pub use emitter::Emitter;
pub(crate) use emitter::PayloadCheck;
pub use envelope::{Envelope, Source};
pub use listener::Listener;
pub use report::ErrorReport;
