//! A second, independent communication channel between blocks, kept
//! deliberately separate from the data flow ([`crate::port`]).
//!
//! A [`MessageOutbox`] broadcasts every sent message to all of its
//! connected [`MessageInbox`]es, the same fan-out shape as
//! [`crate::port::OutputPort`] — but messages are typed and delivered
//! independently of the data stream: [`crate::Flowgraph::connect_message`]
//! wires an outbox to an inbox as its own kind of connection (spec files
//! declare these under `message_connections`, alongside but distinct
//! from `connections`), and [`crate::Flowgraph::run`] hands every
//! block's waiting messages to [`crate::Block::handle_messages`] in a
//! pass separate from [`crate::Block::work`] — a block's data
//! processing and its message handling never interleave within a single
//! call.
//!
//! Most blocks have no message ports at all ([`crate::Block`]'s message
//! methods default to "none"); a block opts in by declaring one or more
//! [`MessageInbox`]/[`MessageOutbox`] fields and overriding
//! [`crate::Block::num_message_inputs`] etc. See
//! [`crate::blocks::sink::MessageLog`] (a message consumer) and
//! [`crate::blocks::transform::Threshold`] (a message producer) for
//! examples.

mod inbox;
mod outbox;
mod queue;

pub use inbox::MessageInbox;
pub use outbox::MessageOutbox;
