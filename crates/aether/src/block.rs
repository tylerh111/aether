//! The [`Block`] trait: the atomic unit of an Aether flowgraph.

use std::any::Any;

use crate::control::ParamError;
use crate::message::{MessageInbox, MessageOutbox};
use crate::port::{InputPort, OutputPort};
use crate::variable::Value;

/// The result of a single [`Block::work`] call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkStatus {
    /// The block consumed or produced at least one item and may have
    /// more work to do on a future call.
    Ok,
    /// The block had nothing to do this call (e.g. a transform or sink
    /// whose input is currently empty but not yet closed). Distinct from
    /// [`WorkStatus::Ok`] so the [`crate::Flowgraph`] scheduler can tell
    /// real progress apart from a block spinning on an input that will
    /// never be connected or closed.
    Idle,
    /// The block has permanently finished: a source has no more items to
    /// emit, or a transform/sink has drained a closed input. The
    /// scheduler will not call [`Block::work`] on this block again.
    Done,
}

/// What a block says about its own state, for tools such as `aether-studio`
/// to show after a run. See [`Block::report`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BlockReport {
    /// A short, human-readable summary, e.g. `"20 items"`.
    pub summary: String,
    /// Numeric values worth plotting (e.g. the samples a sink
    /// collected), oldest first. Empty if there is nothing to plot.
    pub series: Vec<f64>,
}

/// A single node in a flowgraph.
///
/// Blocks fall into three informal categories, matching GNU Radio's:
///
/// - **Source**: `num_inputs() == 0`, `num_outputs() >= 1`. See
///   [`crate::blocks::source`].
/// - **Sink**: `num_inputs() >= 1`, `num_outputs() == 0`. See
///   [`crate::blocks::sink`].
/// - **Transform**: `num_inputs() >= 1`, `num_outputs() >= 1`, and may
///   have more than one input (see [`crate::blocks::transform::Add`]).
///   See [`crate::blocks::transform`].
///
/// A block declares its ports at construction time (so it knows their
/// concrete item types) and exposes them through [`Block::input`] /
/// [`Block::output`]; they are never replaced afterward.
/// [`crate::Flowgraph::connect`] wires an output port of one block to an
/// input port of another by registering the input as a subscriber of the
/// output — an output may be connected to any number of inputs
/// ([`OutputPort::push`] broadcasts to all of them), and a block may
/// declare as many independent input ports as it needs.
///
/// [`Block::work`] is called repeatedly by the [`crate::Flowgraph`]
/// scheduler. Each call should do a bounded amount of work — pop what is
/// currently available on its inputs, process it, and push the result to
/// its outputs — rather than blocking until more input arrives.
///
/// A block may also declare [`message`](crate::message) ports — a
/// second channel, independent of the data flow above. The
/// message-related methods below all default to "this block has none",
/// so implementing them is entirely opt-in; see the [`crate::message`]
/// module docs for how the two channels relate.
pub trait Block: Any {
    /// A short, human-readable name for this block instance, used in
    /// diagnostics.
    fn name(&self) -> &str;

    /// How many input ports this block has.
    fn num_inputs(&self) -> usize;

    /// How many output ports this block has.
    fn num_outputs(&self) -> usize;

    /// Returns the input port at `idx`. Panics if `idx >= num_inputs()`.
    fn input(&self, idx: usize) -> &InputPort;

    /// Returns the output port at `idx`. Panics if `idx >= num_outputs()`.
    fn output(&self, idx: usize) -> &OutputPort;

    /// Performs one bounded unit of work. See the trait documentation
    /// for the expected behavior.
    fn work(&mut self) -> WorkStatus;

    /// How many message inboxes this block declares. Default: 0 (no
    /// message support).
    fn num_message_inputs(&self) -> usize {
        0
    }

    /// How many message outboxes this block declares. Default: 0.
    fn num_message_outputs(&self) -> usize {
        0
    }

    /// Returns the message inbox at `idx`. Panics if `idx >=
    /// num_message_inputs()`; the default body is only ever reached when
    /// `num_message_inputs()` is also left at its default of 0, so it is
    /// unreachable in practice.
    fn message_input(&self, idx: usize) -> &MessageInbox {
        panic!("{}: no message input port {idx}", self.name())
    }

    /// Returns the message outbox at `idx`. Panics if `idx >=
    /// num_message_outputs()`; see [`Block::message_input`].
    fn message_output(&self, idx: usize) -> &MessageOutbox {
        panic!("{}: no message output port {idx}", self.name())
    }

    /// Called once per [`crate::Flowgraph::run`] round, independently of
    /// [`Block::work`], to let the block react to whatever is currently
    /// waiting in its inboxes. The default does nothing — a block that
    /// declares message inputs but doesn't override this silently
    /// leaves them unread.
    fn handle_messages(&mut self) {}

    /// Describes the block's current state for display, typically after
    /// [`crate::Flowgraph::run`]. The default reports nothing; blocks
    /// that collect or count things override it.
    fn report(&self) -> Option<BlockReport> {
        None
    }

    /// Changes param `name` while the block runs. Called by the
    /// scheduler between rounds (see [`crate::control`]), never during
    /// [`Block::work`]. The default refuses every param; a block that
    /// overrides this should return [`ParamError::Unknown`] for any param
    /// it doesn't support changing, and mark the ones it does with
    /// [`ParamDescriptor::live`](crate::catalog::ParamDescriptor::live)
    /// in its catalog entry.
    ///
    /// For a catalog block, `value` has already been converted to the
    /// param's type and checked against its limits
    /// ([`ParamDescriptor::coerce`](crate::catalog::ParamDescriptor::coerce)).
    /// Other blocks get it as the caller gave it; [`Value::to_f32`] and
    /// its siblings convert leniently.
    fn set_param(&mut self, name: &str, value: &Value) -> Result<(), ParamError> {
        let _ = (name, value);
        Err(ParamError::Unknown)
    }

    /// Type-erased view of this block, used by [`crate::Flowgraph::get`]
    /// to recover a concrete block type after it has been added to a
    /// flowgraph. Implementations should simply return `self`.
    fn as_any(&self) -> &dyn Any;

    /// Mutable type-erased view of this block, used by
    /// [`crate::Flowgraph::get_mut`]. Implementations should simply
    /// return `self`.
    fn as_any_mut(&mut self) -> &mut dyn Any;
}
