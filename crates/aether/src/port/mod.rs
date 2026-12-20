//! Direct flow: typed, type-erased connections between blocks.
//!
//! An [`OutputPort`] broadcasts every pushed item to all of its
//! connected [`InputPort`]s — one output may fan out to any number of
//! downstream inputs (including zero, in which case pushed items are
//! simply discarded). Every input a block declares owns its own
//! private, single-producer queue, created once at construction;
//! [`crate::Flowgraph::connect`] wires the two together by registering
//! an [`InputPort`]'s queue as a subscriber of an [`OutputPort`] — it
//! never mutates the [`InputPort`] itself.
//!
//! Closing an output (done automatically by source/transform blocks once
//! they have no more data to emit) closes every currently-subscribed
//! input, telling each consumer that no further items will ever arrive
//! on that edge — similar to dropping the sending half of a channel.

mod input;
mod output;
mod queue;

pub use input::InputPort;
pub use output::OutputPort;
