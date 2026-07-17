//! The [`Block`] trait: the atomic unit of an Aether flowgraph.

use std::any::Any;

use crate::port::{InputPort, OutputPort};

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

    /// Type-erased view of this block, used by [`crate::Flowgraph::get`]
    /// to recover a concrete block type after it has been added to a
    /// flowgraph. Implementations should simply return `self`.
    fn as_any(&self) -> &dyn Any;

    /// Mutable type-erased view of this block, used by
    /// [`crate::Flowgraph::get_mut`]. Implementations should simply
    /// return `self`.
    fn as_any_mut(&mut self) -> &mut dyn Any;
}
