//! The [`Block`] trait: the atomic unit of an Aether flowgraph.

use std::any::Any;

use crate::channel::{self, Channel, Flow};
use crate::control::ParamError;
use crate::indirect::{Emitter, Listener};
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

/// One of a block's functions: the one the scheduler calls for a channel.
/// See [`Block::handlers`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Handler {
    /// The channel's flow. Must match the channel's.
    pub flow: Flow,
    /// The channel's name.
    pub channel: &'static str,
}

impl Handler {
    /// The function for `channel`, on `flow`.
    pub const fn new(flow: Flow, channel: &'static str) -> Self {
        Handler { flow, channel }
    }

    /// The function for direct-flow channel `channel`.
    pub const fn direct(channel: &'static str) -> Self {
        Handler::new(Flow::Direct, channel)
    }

    /// The function for indirect-flow channel `channel`.
    pub const fn indirect(channel: &'static str) -> Self {
        Handler::new(Flow::Indirect, channel)
    }
}

/// What a block's function is told about the channel it's called for.
/// See [`Block::handle`].
#[derive(Debug)]
pub struct ChannelCx<'a> {
    pub(crate) channel: &'a Channel,
    pub(crate) waiting: &'a [usize],
}

impl ChannelCx<'_> {
    /// The channel, with this flowgraph's overrides.
    pub fn channel(&self) -> &Channel {
        self.channel
    }

    /// The channel's name.
    pub fn name(&self) -> &'static str {
        self.channel.name()
    }

    /// The most items the function should take in this call, if the
    /// channel's execution policy limits it.
    pub fn budget(&self) -> Option<usize> {
        self.channel.execution_policy().budget()
    }

    /// The block's receiving ports on this channel that have items
    /// waiting: indexes of its inputs, for a direct channel, or of its
    /// listeners, for an indirect one.
    pub fn waiting(&self) -> &[usize] {
        self.waiting
    }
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
/// A block may also declare listeners and emitters, for indirect flow:
/// messages, independent of the direct flow above. The methods for them
/// below all default to "this block has none", so implementing them is
/// entirely opt-in; see the [`crate::indirect`] module docs for how the
/// two flows relate.
///
/// Every port is on a channel ([`crate::channel`]), and the scheduler calls
/// one of the block's functions per channel: [`Block::handlers`] lists
/// them and [`Block::handle`] calls them. By default, the `data`
/// channel's function is [`Block::work`] and the `messages` channel's is
/// [`Block::handle_messages`]. A block with ports on other channels lists
/// its own functions; `#[aether_derive::block]` writes both methods from
/// `#[on(...)]` attributes.
pub trait Block: Any + Send {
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

    /// How many listeners this block declares. Default: 0 (no
    /// message support).
    fn num_listeners(&self) -> usize {
        0
    }

    /// How many emitters this block declares. Default: 0.
    fn num_emitters(&self) -> usize {
        0
    }

    /// Returns the listener at `idx`. Panics if `idx >=
    /// num_listeners()`; the default body is only ever reached when
    /// `num_listeners()` is also left at its default of 0, so it is
    /// unreachable in practice.
    fn listener(&self, idx: usize) -> &Listener {
        panic!("{}: no listener {idx}", self.name())
    }

    /// Returns the emitter at `idx`. Panics if `idx >=
    /// num_emitters()`; see [`Block::listener`].
    fn emitter(&self, idx: usize) -> &Emitter {
        panic!("{}: no emitter {idx}", self.name())
    }

    /// Called once per [`crate::Flowgraph::run`] round, independently of
    /// [`Block::work`], to let the block react to whatever is currently
    /// waiting in its listeners. The default does nothing — a block that
    /// declares listeners but doesn't override this silently
    /// leaves them unread.
    fn handle_messages(&mut self) {}

    /// The block's functions, one per channel it has receiving ports on
    /// (and one for a direct channel, so the block runs even with
    /// nothing to receive). [`Block::handle`] is called with an index
    /// into this list.
    ///
    /// The default is `data` ([`Block::work`]) and `messages`
    /// ([`Block::handle_messages`]). A flowgraph refuses a block with a
    /// receiving port on a channel this list doesn't name, or naming a
    /// channel of the other flow.
    fn handlers(&self) -> Vec<Handler> {
        vec![
            Handler::direct(channel::DATA),
            Handler::indirect(channel::MESSAGES),
        ]
    }

    /// Calls function `handler` (an index into [`Block::handlers`]) for
    /// its channel. When it's called depends on the channel's
    /// [execution policy](crate::channel::Execution): by default, a
    /// direct channel's function every round until it returns
    /// [`WorkStatus::Done`], and an indirect channel's when something
    /// arrived.
    ///
    /// On a direct channel, [`WorkStatus::Done`] finishes the function,
    /// as [`Block::work`]'s does today. An indirect channel's function
    /// is never finished: what it returns only says whether it made
    /// progress.
    fn handle(&mut self, handler: usize, cx: &mut ChannelCx) -> WorkStatus {
        let _ = cx;
        match handler {
            0 => self.work(),
            _ => {
                self.handle_messages();
                WorkStatus::Idle
            }
        }
    }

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
