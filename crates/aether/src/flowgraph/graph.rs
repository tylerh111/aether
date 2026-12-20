use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::block::{Block, ChannelCx, Handler, WorkStatus};
use crate::catalog::{self, BlockParams, Built, Control, ParamDescriptor};
use crate::channel::{self, Call, Channel, ChannelError, Flow, Override};
use crate::control::{
    BlockRef, ControlError, HOOK_DEPTH, Handle, IntoTarget, LiveVariable, ParamError, Pending,
    Shared, Target, Writer,
};
use crate::plane;
use crate::spec::{LoadError, Params};
use crate::variable::{SharedReader, Value, ValueType};

use super::block_id::BlockId;
use super::edit::{
    Connection, ConnectionKind, Edit, EditError, Link, Op, PortInfo, Ports, Recipe, port_name,
};
use super::error::ConnectError;
use crate::filter::{Candidate, Filter, PortRef};
use crate::indirect::{Emitter, ErrorReport, PayloadCheck, Source};

/// The origin of the flowgraph's own [`ErrorReport`]s.
const FLOWGRAPH: &str = "flowgraph";

/// How long [`Flowgraph::run_until_stopped`] sleeps when nothing has
/// work, unless a change or a stop wakes it sooner. Blocks that poll
/// other threads (such as [`ThreadedSource`](crate::blocks::ThreadedSource))
/// are looked at again after this long.
pub const IDLE_WAIT: Duration = Duration::from_millis(5);

/// How long the data plane waits for the other planes before looking
/// again whether the flowgraph needs to settle.
const PLANE_WAIT: Duration = Duration::from_millis(1);

/// A block in the flowgraph, and its functions.
struct Slot {
    block: Box<dyn Block>,
    handlers: Vec<Bound>,
}

impl Slot {
    /// Whether the block has finished: it has a function on a direct
    /// channel, and every such function returned `Done`.
    fn is_done(&self) -> bool {
        let mut direct = self
            .handlers
            .iter()
            .filter(|h| h.channel.flow() == Flow::Direct)
            .peekable();
        direct.peek().is_some() && direct.all(|h| h.done)
    }

    /// The planes the block has functions to run on, each once.
    fn planes(&self) -> Vec<String> {
        let mut planes: Vec<String> = Vec::new();
        for h in self.handlers.iter().filter(|h| h.active) {
            let plane = h.channel.plane_name();
            if !planes.iter().any(|p| p == plane) {
                planes.push(plane.to_string());
            }
        }
        planes
    }

    /// Starts every direct-channel function again.
    fn restart(&mut self) {
        for h in &mut self.handlers {
            h.done = false;
        }
    }
}

/// One of a block's functions, with the channel it's for.
struct Bound {
    channel: Channel,
    /// Whether it's ever called: a direct channel's function always is;
    /// an indirect channel's only if the block has a listener on it.
    active: bool,
    done: bool,
    /// The arrivals at the block's ports on the channel when the
    /// function was last called.
    seen: u64,
}

/// A new block an edit adds, built and ready.
struct Fresh {
    block: Box<dyn Block>,
    declared: Option<&'static [ParamDescriptor]>,
    live: Vec<(&'static str, Value)>,
}

/// One change of an edit, checked and ready to apply.
enum Step {
    Add {
        id: BlockId,
        fresh: Fresh,
    },
    Replace {
        id: BlockId,
        fresh: Fresh,
    },
    Remove {
        id: BlockId,
    },
    Connect(Connection),
    Disconnect(Connection),
    Listen(Listen),
    /// Takes away listener `port` of `dst`'s subscriptions: only the one
    /// `connect_message` made for `exact`, if given, or else all.
    Unlisten {
        dst: BlockId,
        port: usize,
        exact: Option<(BlockId, usize)>,
    },
}

/// What a listener was made to hear: a filter, from
/// [`Flowgraph::listen`], or one emitter, from
/// [`Flowgraph::connect_message`].
#[derive(Clone)]
struct Listen {
    dst: BlockId,
    port: usize,
    filter: Filter,
    /// The emitter, for a subscription `connect_message` made.
    exact: Option<(BlockId, usize)>,
}

impl Listen {
    fn is(&self, dst: BlockId, port: usize, exact: Option<(BlockId, usize)>) -> bool {
        self.dst == dst && self.port == port && (exact.is_none() || self.exact == exact)
    }
}

/// The flowgraph as an edit leaves it, for checking each change of the
/// edit before any of them is applied.
struct Shadow {
    /// The ports of blocks the edit added, replaced (`Some`) or removed
    /// (`None`) so far.
    ports: HashMap<BlockId, Option<Ports>>,
    connections: Vec<Connection>,
    listens: Vec<Listen>,
}

/// A directed graph of [`Block`]s connected through typed ports.
///
/// Blocks are added with [`Flowgraph::add`] and wired together with
/// [`Flowgraph::connect`] (data) and [`Flowgraph::connect_message`]
/// (messages); [`Flowgraph::run`] then drives every block's
/// [`Block::work`] method in rounds, in the order the blocks were added,
/// until every block reports [`WorkStatus::Done`] and a round delivers
/// no messages either.
///
/// Because each round visits blocks in insertion order, blocks should be
/// added in topological order (upstream before downstream) so that data
/// a source produces in a round is visible to its consumers in that same
/// round. This is a simple, cooperative scheduler — deliberately much
/// simpler than GNU Radio's, but built on the same block/port/flowgraph
/// vocabulary. Messages are delivered on a second thread, the control
/// plane's; see [`crate::plane`].
///
/// The graph's shape can change too, between runs and while it runs:
/// see [`Edit`] and [`Flowgraph::apply`].
pub struct Flowgraph {
    /// Indexed by [`BlockId`]; `None` for a removed block (or one an edit
    /// has reserved but not added yet).
    slots: Vec<Option<Slot>>,
    /// Direct flow: the wires.
    connections: Vec<Connection>,
    /// Indirect flow: what each listener was made to hear.
    listens: Vec<Listen>,
    /// Indirect flow: the streams those make, worked out by
    /// [`Flowgraph::reroute`].
    streams: Vec<Connection>,
    /// The flowgraph's own emitter, for its errors.
    errors: Emitter,
    /// The listeners that hear it: `(block, listener)`.
    error_streams: Vec<(BlockId, usize)>,
    channels: channel::Table,
    control: Arc<Shared>,
}

impl fmt::Debug for Flowgraph {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Flowgraph")
            .field(
                "blocks",
                &self
                    .slots
                    .iter()
                    .flatten()
                    .map(|s| s.block.name())
                    .collect::<Vec<_>>(),
            )
            .finish()
    }
}

impl Flowgraph {
    /// Creates an empty flowgraph.
    pub fn new() -> Self {
        Self {
            slots: Vec::new(),
            connections: Vec::new(),
            listens: Vec::new(),
            streams: Vec::new(),
            errors: {
                let errors = Emitter::errors();
                errors.equip(FLOWGRAPH, None);
                errors
            },
            error_streams: Vec::new(),
            channels: channel::Table::default(),
            control: Arc::new(Shared::default()),
        }
    }

    /// Adds a block to the flowgraph and returns a handle to it.
    pub fn add(&mut self, block: impl Block + 'static) -> BlockId {
        self.add_boxed(Box::new(block))
    }

    /// Adds an already-boxed block to the flowgraph and returns a handle
    /// to it. Useful when the concrete block type is only known at
    /// runtime, e.g. when building a flowgraph from [`crate::spec`].
    ///
    /// The block can be found by its [`Block::name`] (see
    /// [`Flowgraph::find`]) unless an earlier block already took it.
    pub fn add_boxed(&mut self, block: Box<dyn Block>) -> BlockId {
        let name = block.name().to_string();
        let id = self.control.state().register(name, None, Vec::new());
        self.put(id, block);
        id
    }

    /// Adds a block that declares its params (see [`BlockParams`], which
    /// `#[derive(BlockParams)]` from the `aether-derive` crate
    /// implements). Like a catalog block, its param changes are then
    /// checked against the declarations (type, limits, live, owned)
    /// before they're queued, and [`Flowgraph::param`] knows its live
    /// params' values from the start.
    pub fn add_tunable<B: Block + BlockParams + 'static>(&mut self, block: B) -> BlockId {
        let declared = B::param_descriptors();
        let live = declared
            .iter()
            .filter(|p| p.is_live())
            .filter_map(|p| Some((p.name(), block.param_value(p.name())?)))
            .collect();
        let id = self
            .control
            .state()
            .register(block.name().to_string(), Some(&declared), live);
        self.put(id, Box::new(block));
        id
    }

    /// Adds a block built from a catalog entry under `name`. The entry
    /// lets handles check param changes before queuing them, and its live
    /// params' starting values seed the registry.
    pub(crate) fn add_built(&mut self, built: Built<'static>, name: String) -> BlockId {
        let id = self
            .control
            .state()
            .register(name, Some(built.descriptor.params()), built.live);
        self.put(id, built.block);
        id
    }

    /// Puts `block` in slot `id`. Panics if one of its ports is on a
    /// channel that isn't defined, or on a channel of the other flow;
    /// edits check this first.
    fn put(&mut self, id: BlockId, block: Box<dyn Block>) {
        let handlers = match self.attach(block.as_ref()) {
            Ok(handlers) => handlers,
            Err(e) => panic!("aether: can't add block '{}': {e}", block.name()),
        };
        if self.slots.len() <= id.0 {
            self.slots.resize_with(id.0 + 1, || None);
        }
        self.slots[id.0] = Some(Slot { block, handlers });
        self.reroute();
    }

    /// Checks `block`'s channels (see [`Flowgraph::check_channels`]),
    /// gives each receiving port its channel's policies, and returns the
    /// block's functions.
    fn attach(&self, block: &dyn Block) -> Result<Vec<Bound>, ChannelError> {
        self.check_channels(block)?;
        for i in 0..block.num_inputs() {
            let input = block.input(i);
            input.apply(&self.channels.get(input.channel())?);
        }
        for i in 0..block.num_listeners() {
            let listener = block.listener(i);
            listener.apply(&self.channels.get(listener.channel())?);
        }
        for i in 0..block.num_listeners() {
            block.listener(i).wake(&self.control.signal);
        }
        block
            .handlers()
            .into_iter()
            .map(|h| {
                let channel = self.channels.get(h.channel)?;
                let active = channel.flow() == Flow::Direct
                    || (0..block.num_listeners())
                        .any(|i| block.listener(i).channel() == channel.name());
                Ok(Bound {
                    channel,
                    active,
                    done: false,
                    seen: 0,
                })
            })
            .collect()
    }

    /// Checks that every port and function of `block` is on a defined
    /// channel of its flow, and that the block has a function for every
    /// channel it has a receiving port on.
    fn check_channels(&self, block: &dyn Block) -> Result<(), ChannelError> {
        let handlers = block.handlers();
        let check = |port: String, name: &str, flow: Flow| {
            let channel = self.channels.get(name)?;
            if channel.flow() == flow {
                return Ok(());
            }
            Err(ChannelError::WrongFlow {
                block: block.name().to_string(),
                port,
                channel: name.to_string(),
                flow: channel.flow(),
            })
        };
        for i in 0..block.num_inputs() {
            check(format!("input {i}"), block.input(i).channel(), Flow::Direct)?;
        }
        for i in 0..block.num_outputs() {
            check(
                format!("output {i}"),
                block.output(i).channel(),
                Flow::Direct,
            )?;
        }
        for i in 0..block.num_listeners() {
            check(
                format!("listener {i}"),
                block.listener(i).channel(),
                Flow::Indirect,
            )?;
        }
        for i in 0..block.num_emitters() {
            check(
                format!("emitter {i}"),
                block.emitter(i).channel(),
                Flow::Indirect,
            )?;
        }
        for (i, h) in handlers.iter().enumerate() {
            let channel = self.channels.get(h.channel)?;
            if channel.flow() != h.flow {
                return Err(ChannelError::WrongFlow {
                    block: block.name().to_string(),
                    port: "function".to_string(),
                    channel: h.channel.to_string(),
                    flow: channel.flow(),
                });
            }
            if handlers[..i].iter().any(|other| other.channel == h.channel) {
                return Err(ChannelError::Invalid(format!(
                    "block '{}' has two functions for channel '{}'",
                    block.name(),
                    h.channel
                )));
            }
        }

        let handled = |port: String, name: &str| {
            if handlers.iter().any(|h: &Handler| h.channel == name) {
                return Ok(());
            }
            Err(ChannelError::Invalid(format!(
                "block '{}' {port} is on channel '{name}', but the block has no function for it",
                block.name()
            )))
        };
        for i in 0..block.num_inputs() {
            handled(format!("input {i}"), block.input(i).channel())?;
        }
        for i in 0..block.num_listeners() {
            handled(format!("listener {i}"), block.listener(i).channel())?;
        }
        Ok(())
    }

    /// Overrides channel `name`'s plane or policies for this flowgraph,
    /// on top of any earlier override. Every port on the channel follows
    /// at once. Spec authors can't define channels, only override them;
    /// see [`crate::channel`].
    pub fn override_channel(&mut self, name: &str, o: Override) -> Result<(), ChannelError> {
        let channel = self.channels.set(name, o)?;
        for slot in self.slots.iter_mut().flatten() {
            for h in &mut slot.handlers {
                if h.channel.name() == name {
                    h.channel = channel.clone();
                }
            }
            let block = slot.block.as_ref();
            for i in 0..block.num_inputs() {
                if block.input(i).channel() == name {
                    block.input(i).apply(&channel);
                }
            }
            for i in 0..block.num_listeners() {
                if block.listener(i).channel() == name {
                    block.listener(i).apply(&channel);
                }
            }
        }
        self.equip_emitters();
        Ok(())
    }

    /// Channel `name` as this flowgraph uses it, with its overrides.
    pub fn channel(&self, name: &str) -> Result<Channel, ChannelError> {
        self.channels.get(name)
    }

    /// Every channel this flowgraph overrides, and how, in the order
    /// they were first overridden.
    pub fn channel_overrides(&self) -> Vec<(String, Override)> {
        self.channels.overrides().to_vec()
    }

    /// Builds a block of catalog kind `kind` called `name` (see
    /// [`catalog::instantiate`]) and adds it. Unlike adding a block built
    /// on its own, this gives the block the flowgraph's [`Handle`], which
    /// kinds such as `param_setter` need, and lets handles check changes
    /// to its params against its catalog entry.
    pub fn add_kind(
        &mut self,
        kind: &str,
        name: &str,
        params: &Params,
        message_capacity: Option<usize>,
    ) -> Result<BlockId, LoadError> {
        let descriptor = catalog::find(kind).ok_or_else(|| LoadError::UnknownBlockKind {
            id: name.to_string(),
            kind: kind.to_string(),
        })?;
        let control = Control {
            handle: self.handle().as_writer(Writer::Graph),
            namespace: "",
            live_variable: None,
        };
        let built = descriptor.instantiate_with(
            name,
            name,
            params,
            &|_| None,
            message_capacity,
            Some(control),
        )?;
        Ok(self.add_built(built, name.to_string()))
    }

    /// A [`Handle`] for changing this flowgraph while it runs, from this
    /// thread or another. See [`crate::control`].
    pub fn handle(&self) -> Handle {
        Handle::new(self.control.clone())
    }

    /// The block called `name`: its spec path for a flowgraph loaded from
    /// a spec, otherwise the name it was added with.
    pub fn find(&self, name: &str) -> Option<BlockId> {
        self.control.state().find(name)
    }

    /// Changes param `param` of `block` now. See [`Block::set_param`].
    pub fn set_param(
        &mut self,
        block: impl Into<BlockRef>,
        param: &str,
        value: impl Into<Value>,
    ) -> Result<(), ControlError> {
        let (id, value) = self.control.state().check_param(
            &block.into(),
            param,
            value.into(),
            Writer::External,
        )?;
        let result = self.apply_param(id, param, &value);
        self.notify();
        result
    }

    fn apply_param(&mut self, id: BlockId, param: &str, value: &Value) -> Result<(), ControlError> {
        let label = || self.control.state().label(id).to_string();
        let Some(slot) = self.slots.get_mut(id.0).and_then(Option::as_mut) else {
            return Err(ControlError::UnknownBlock(label()));
        };
        match slot.block.set_param(param, value) {
            Ok(()) => {
                self.control.state().commit(id, param, value.clone());
                Ok(())
            }
            Err(ParamError::Unknown) => Err(ControlError::NotTunable {
                block: label(),
                param: param.to_string(),
            }),
            Err(ParamError::Invalid(message)) => Err(ControlError::InvalidValue {
                block: label(),
                param: param.to_string(),
                message,
            }),
        }
    }

    /// Declares live variable `name` with a starting value, whose type
    /// is the variable's type from then on. Bind params to it with
    /// [`Flowgraph::bind_variable`].
    pub fn add_variable(
        &mut self,
        name: &str,
        value: impl Into<Value>,
    ) -> Result<(), ControlError> {
        self.declare_variable(LiveVariable::new(name, value))
    }

    /// Declares a live variable with limits or writers of its own (see
    /// [`LiveVariable`]).
    pub fn declare_variable(&mut self, variable: LiveVariable) -> Result<(), ControlError> {
        self.control.state().declare_variable(variable)
    }

    /// Binds param `param` of `block` to live variable `variable`, and
    /// sets the param to the variable's current value. From then on,
    /// setting the variable sets the param.
    pub fn bind_variable(
        &mut self,
        variable: &str,
        block: impl Into<BlockRef>,
        param: &str,
    ) -> Result<(), ControlError> {
        let (id, value) = self.control.state().bind(variable, &block.into(), param)?;
        let result = self.apply_param(id, param, &value).inspect_err(|_| {
            self.control.state().unbind(variable, id, param);
        });
        self.notify();
        result
    }

    /// Sets live variable `name`, and every param bound to it, now.
    pub fn set_variable(
        &mut self,
        name: &str,
        value: impl Into<Value>,
    ) -> Result<(), ControlError> {
        let commands =
            self.control
                .state()
                .update_variable(name, value.into(), Writer::External)?;
        let result = commands.iter().try_for_each(|command| {
            self.apply_param(command.block, &command.param, &command.value)
        });
        self.notify();
        result
    }

    /// The current value of live variable `name`.
    pub fn variable(&self, name: &str) -> Option<Value> {
        self.control.state().variable(name)
    }

    /// Sets `target`, a param (`"amp:gain"`) or a live variable
    /// (`"volume"`), now: [`Flowgraph::set_param`] or
    /// [`Flowgraph::set_variable`]. See [`Target`].
    pub fn set(
        &mut self,
        target: impl IntoTarget,
        value: impl Into<Value>,
    ) -> Result<(), ControlError> {
        match target.into_target()? {
            Target::Param { block, param } => self.set_param(block, &param, value),
            Target::Variable(name) => self.set_variable(&name, value),
        }
    }

    /// The current value of `target`; see [`Handle::value`].
    pub fn value(&self, target: impl IntoTarget) -> Result<Option<Value>, ControlError> {
        self.handle().value(target)
    }

    /// The value live param `param` of `block` last took. See
    /// [`Handle::param`].
    pub fn param(
        &self,
        block: impl Into<BlockRef>,
        param: &str,
    ) -> Result<Option<Value>, ControlError> {
        self.control.state().param(&block.into(), param)
    }

    /// A reader for live variable `name`, if it has an access; see
    /// [`Handle::shared`].
    pub fn shared<T: ValueType + 'static>(
        &self,
        name: &str,
    ) -> Result<SharedReader<T>, ControlError> {
        self.control.state().shared(name)
    }

    /// Every live variable and its current value, sorted by name.
    pub fn variables(&self) -> Vec<(String, Value)> {
        self.control.state().variables()
    }

    /// Takes the errors from changes that failed after they were queued:
    /// a block without a catalog entry refusing a value, or a block
    /// reporting one with [`Handle::report_error`].
    pub fn take_control_errors(&mut self) -> Vec<ControlError> {
        self.control.state().take_errors()
    }

    /// Applies every change queued through a [`Handle`], returning
    /// whether there were any.
    fn apply_pending(&mut self) -> bool {
        let pending = self.control.state().take_pending();
        let any = !pending.is_empty();
        for pending in pending {
            let result = match pending {
                Pending::Param(command) => {
                    self.apply_param(command.block, &command.param, &command.value)
                }
                Pending::Edit(edit) => self.apply_edit(edit).map_err(ControlError::Edit),
            };
            if let Err(e) = result {
                self.control.state().push_error(e);
            }
        }
        any
    }

    /// Connects output port `src_port` of `src` to input port `dst_port`
    /// of `dst`, so that everything pushed to the output is also
    /// delivered to that input. Fails if the two ports carry different
    /// item types, or are already connected. May be called more than
    /// once with the same `src` output to fan it out to several inputs,
    /// and with the same input to merge several outputs into it (the
    /// input then closes once all of them have).
    pub fn connect(
        &mut self,
        src: impl Into<BlockRef>,
        src_port: usize,
        dst: impl Into<BlockRef>,
        dst_port: usize,
    ) -> Result<(), ConnectError> {
        let mut edit = self.edit();
        edit.connect(src, src_port, dst, dst_port);
        self.apply(edit).map_err(|e| ConnectError(e.to_string()))
    }

    /// Connects emitter `src_port` of `src` to listener
    /// `dst_port` of `dst`, so that everything sent to the emitter is
    /// also delivered to that listener. Fails if the two ports carry
    /// different message types. May be called more than once with the
    /// same `src` emitter to fan it out to several listeners. A wholly
    /// separate connection space from [`Flowgraph::connect`] — data and
    /// message ports are numbered independently, so `(src, 0)` here has
    /// nothing to do with `(src, 0)` on the data side.
    pub fn connect_message(
        &mut self,
        src: impl Into<BlockRef>,
        src_port: usize,
        dst: impl Into<BlockRef>,
        dst_port: usize,
    ) -> Result<(), ConnectError> {
        let mut edit = self.edit();
        edit.connect_message(src, src_port, dst, dst_port);
        self.apply(edit).map_err(|e| ConnectError(e.to_string()))
    }

    /// Disconnects output `src_port` of `src` from input `dst_port`
    /// of `dst`. Items already delivered stay in the input. The input
    /// doesn't close: with no upstream left, it waits for a new one.
    pub fn disconnect(
        &mut self,
        src: impl Into<BlockRef>,
        src_port: usize,
        dst: impl Into<BlockRef>,
        dst_port: usize,
    ) -> Result<(), EditError> {
        let mut edit = self.edit();
        edit.disconnect(src, src_port, dst, dst_port);
        self.apply(edit)
    }

    /// Disconnects emitter `src_port` of `src` from listener
    /// `dst_port` of `dst`.
    pub fn disconnect_message(
        &mut self,
        src: impl Into<BlockRef>,
        src_port: usize,
        dst: impl Into<BlockRef>,
        dst_port: usize,
    ) -> Result<(), EditError> {
        let mut edit = self.edit();
        edit.disconnect_message(src, src_port, dst, dst_port);
        self.apply(edit)
    }

    /// Removes `block`, and every connection to and from it, and returns
    /// it. Its id is never reused, and its name is free for a new block.
    /// Nothing downstream closes; see [`Edit`].
    pub fn remove(&mut self, block: impl Into<BlockRef>) -> Result<Box<dyn Block>, EditError> {
        let mut edit = self.edit();
        edit.remove(block);
        let (ops, reserved) = edit.take();
        Ok(self.execute(ops, reserved, Vec::new())?.remove(0))
    }

    /// Replaces `block` with `new`, keeping its id, name and connections,
    /// and returns the old block. See [`Edit::replace_kind`] for the
    /// rules.
    pub fn replace(
        &mut self,
        block: impl Into<BlockRef>,
        new: impl Block + 'static,
    ) -> Result<Box<dyn Block>, EditError> {
        let mut edit = self.edit();
        edit.ops.push(Op::Replace {
            block: block.into(),
            recipe: Recipe::Given,
        });
        let (ops, reserved) = edit.take();
        let old = self.execute(ops, reserved, vec![Box::new(new)])?.remove(0);
        self.notify();
        Ok(old)
    }

    /// Replaces `block` with a new block of catalog kind `kind`; see
    /// [`Edit::replace_kind`]. Returns the old block.
    pub fn replace_kind(
        &mut self,
        block: impl Into<BlockRef>,
        kind: &str,
        params: &Params,
    ) -> Result<Box<dyn Block>, EditError> {
        let mut edit = self.edit();
        edit.replace_kind(block, kind, params)?;
        let (ops, reserved) = edit.take();
        let old = self.execute(ops, reserved, Vec::new())?.remove(0);
        self.notify();
        Ok(old)
    }

    /// An empty [`Edit`] for this flowgraph.
    pub fn edit(&self) -> Edit {
        Edit::new(&self.control)
    }

    /// Applies `edit` now: every change in it, or, if any can't be made,
    /// none. See [`Edit`].
    pub fn apply(&mut self, edit: Edit) -> Result<(), EditError> {
        self.apply_edit(edit)?;
        self.notify();
        Ok(())
    }

    fn apply_edit(&mut self, mut edit: Edit) -> Result<(), EditError> {
        let (ops, reserved) = edit.take();
        self.execute(ops, reserved, Vec::new()).map(drop)
    }

    /// Every connection: the direct-flow wires, in the order they were
    /// made, then the indirect-flow streams (see
    /// [`Flowgraph::streams`]).
    pub fn connections(&self) -> Vec<Connection> {
        self.connections
            .iter()
            .chain(&self.streams)
            .copied()
            .collect()
    }

    /// The indirect-flow streams: each emitter a listener hears, as the
    /// listeners' filters and [`Flowgraph::connect_message`] say. Worked
    /// out again after every change to the graph.
    pub fn streams(&self) -> &[Connection] {
        &self.streams
    }

    /// Makes listener `port` of `dst` also hear every emitter on its
    /// channel, of a type it accepts, that any of `filters` admits. Each
    /// such emitter becomes a stream to it, now and as blocks come and go.
    /// See [`crate::filter`].
    ///
    /// ```
    /// use aether::blocks::{MessageLog, Threshold, VectorSource};
    /// use aether::filter::Filter;
    /// use aether::Flowgraph;
    ///
    /// let mut fg = Flowgraph::new();
    /// let src = fg.add(VectorSource::new("src", vec![0.5_f32, 2.0]));
    /// let watch = fg.add(Threshold::new("watch", 1.0));
    /// let log = fg.add(MessageLog::new("log"));
    /// fg.connect(src, 0, watch, 0).unwrap();
    /// fg.listen(log, 0, [Filter::from(["watch"])]).unwrap();
    /// assert_eq!(fg.streams().len(), 1); // watch's alerts reach log
    /// fg.run();
    /// ```
    pub fn listen(
        &mut self,
        dst: impl Into<BlockRef>,
        port: impl Into<PortRef>,
        filters: impl IntoIterator<Item = Filter>,
    ) -> Result<(), EditError> {
        let mut edit = self.edit();
        edit.listen(dst, port, filters);
        self.apply(edit)
    }

    /// Takes away everything listener `port` of `dst` was made to hear,
    /// [`Flowgraph::connect_message`] included. Messages already waiting
    /// stay.
    pub fn unlisten(
        &mut self,
        dst: impl Into<BlockRef>,
        port: impl Into<PortRef>,
    ) -> Result<(), EditError> {
        let mut edit = self.edit();
        edit.unlisten(dst, port);
        self.apply(edit)
    }

    /// Every listener's filters: `(block, listener, filter)`, in the
    /// order they were given. A connection made with
    /// [`Flowgraph::connect_message`] is a [`Filter::Emitter`].
    pub fn listens(&self) -> Vec<(BlockId, usize, Filter)> {
        self.listens
            .iter()
            .map(|l| (l.dst, l.port, l.filter.clone()))
            .collect()
    }

    /// Listeners whose filters match no emitter, as messages such as
    /// `"listener 'log:listen0' hears nothing: its filters match no emitter"`.
    /// Not an error: a later block may match.
    pub fn route_warnings(&self) -> Vec<String> {
        let mut warnings = Vec::new();
        let mut seen = Vec::new();
        for l in &self.listens {
            if seen.contains(&(l.dst, l.port)) {
                continue;
            }
            seen.push((l.dst, l.port));
            if self
                .streams
                .iter()
                .any(|s| s.dst == l.dst && s.dst_port == l.port)
                || self.error_streams.contains(&(l.dst, l.port))
            {
                continue;
            }
            let Some(slot) = self.slot(l.dst) else {
                continue;
            };
            let listener = slot.block.listener(l.port);
            warnings.push(format!(
                "listener '{}:{}' hears nothing: its filters match no emitter of {} on channel '{}'",
                self.label(l.dst),
                port_name(listener.port_name(), "listen", l.port),
                listener.type_name(),
                listener.channel(),
            ));
        }
        warnings
    }

    /// Gives listener `port` of `block` a loss policy of its own, which
    /// wins over its channel's; `None` takes it away. See
    /// [`crate::channel::Loss`].
    pub fn set_listener_loss(
        &mut self,
        block: impl Into<BlockRef>,
        port: impl Into<PortRef>,
        loss: Option<Arc<dyn channel::Loss>>,
    ) -> Result<(), EditError> {
        let shadow = self.shadow();
        let id = self.resolve(&shadow, &block.into())?;
        let (port, _) =
            self.find_port(&shadow, id, ConnectionKind::Indirect, false, &port.into())?;
        self.block_ref(id).listener(port).set_loss(loss);
        Ok(())
    }

    /// Whether `id` is a block in this flowgraph (not one removed).
    pub fn contains(&self, id: BlockId) -> bool {
        self.slots.get(id.0).is_some_and(Option::is_some)
    }

    /// The name block `id` was added with (its dotted path, for a
    /// block loaded from a spec), if it's in the flowgraph.
    pub fn name(&self, id: BlockId) -> Option<String> {
        self.contains(id).then(|| self.label(id))
    }

    /// Every block's name and id, in id order. A block whose name an
    /// earlier block took is left out.
    pub fn named_blocks(&self) -> Vec<(String, BlockId)> {
        self.control.state().blocks()
    }

    /// Every block's id, in the order the scheduler runs them.
    pub fn block_ids(&self) -> impl Iterator<Item = BlockId> + '_ {
        self.slots
            .iter()
            .enumerate()
            .filter(|(_, s)| s.is_some())
            .map(|(i, _)| BlockId(i))
    }

    /// Whether block `id` has finished: it returned
    /// [`WorkStatus::Done`] and hasn't been started again since.
    pub fn is_done(&self, id: BlockId) -> bool {
        self.slot(id).is_some_and(Slot::is_done)
    }

    fn slot(&self, id: BlockId) -> Option<&Slot> {
        self.slots.get(id.0).and_then(Option::as_ref)
    }

    fn block_ref(&self, id: BlockId) -> &dyn Block {
        self.slot(id).expect("checked by the edit").block.as_ref()
    }

    /// Builds, checks and applies the changes of an edit, returning the
    /// blocks it removed or replaced, in order. `given` holds the blocks
    /// for [`Recipe::Given`], in order.
    fn execute(
        &mut self,
        ops: Vec<Op>,
        reserved: Vec<BlockId>,
        given: Vec<Box<dyn Block>>,
    ) -> Result<Vec<Box<dyn Block>>, EditError> {
        match self.prepare(ops, given) {
            Ok(steps) => Ok(self.perform(steps)),
            Err(e) => {
                let mut state = self.control.state();
                for id in reserved {
                    state.release(id);
                }
                Err(e)
            }
        }
    }

    /// Builds the new blocks of an edit and checks every change against
    /// the graph as the changes before it leave it.
    fn prepare(
        &mut self,
        ops: Vec<Op>,
        given: Vec<Box<dyn Block>>,
    ) -> Result<Vec<Step>, EditError> {
        let mut given = given.into_iter();
        let mut shadow = self.shadow();
        let mut steps = Vec::with_capacity(ops.len());
        for op in ops {
            let step = match op {
                Op::Add { id, recipe } => {
                    let fresh = self.build(id, recipe, &mut given)?;
                    self.check_channels(fresh.block.as_ref())?;
                    shadow
                        .ports
                        .insert(id, Some(Ports::of(fresh.block.as_ref())));
                    Step::Add { id, fresh }
                }
                Op::Replace { block, recipe } => {
                    let id = self.resolve(&shadow, &block)?;
                    let fresh = self.build(id, recipe, &mut given)?;
                    self.check_channels(fresh.block.as_ref())?;
                    let ports = Ports::of(fresh.block.as_ref());
                    let touching: Vec<Connection> = shadow
                        .connections
                        .iter()
                        .filter(|c| c.touches(id))
                        .copied()
                        .collect();
                    shadow.ports.insert(id, Some(ports));
                    for c in touching {
                        self.check_ports(&shadow, &c)
                            .map_err(|e| EditError::Incompatible {
                                block: self.label(id),
                                message: format!("{}: {e}", self.describe(&c)),
                            })?;
                    }
                    let listening: Vec<Listen> = shadow
                        .listens
                        .iter()
                        .filter(|l| l.dst == id || l.exact.is_some_and(|(src, _)| src == id))
                        .cloned()
                        .collect();
                    for l in listening {
                        let check = match l.exact {
                            Some((src, src_port)) => {
                                let c = Connection {
                                    kind: ConnectionKind::Indirect,
                                    src,
                                    src_port,
                                    dst: l.dst,
                                    dst_port: l.port,
                                };
                                self.check_ports(&shadow, &c)
                                    .map_err(|e| format!("{}: {e}", self.describe(&c)))
                            }
                            None => {
                                self.find_port(
                                    &shadow,
                                    id,
                                    ConnectionKind::Indirect,
                                    false,
                                    &PortRef::Index(l.port),
                                )
                                .map(drop)
                                .map_err(|e| format!("it has filters for listener {}: {e}", l.port))
                            }
                        };
                        check.map_err(|message| EditError::Incompatible {
                            block: self.label(id),
                            message,
                        })?;
                    }
                    Step::Replace { id, fresh }
                }
                Op::Remove { block } => {
                    let id = self.resolve(&shadow, &block)?;
                    shadow.connections.retain(|c| !c.touches(id));
                    shadow
                        .listens
                        .retain(|l| l.dst != id && l.exact.is_none_or(|(src, _)| src != id));
                    shadow.ports.insert(id, None);
                    Step::Remove { id }
                }
                Op::Connect(link) if link.kind == ConnectionKind::Indirect => {
                    let c = self.resolve_link(&shadow, &link)?;
                    self.check_ports(&shadow, &c)?;
                    let exact = Some((c.src, c.src_port));
                    if shadow
                        .listens
                        .iter()
                        .any(|l| l.is(c.dst, c.dst_port, exact))
                    {
                        return Err(EditError::AlreadyConnected(self.describe(&c)));
                    }
                    let listen = Listen {
                        dst: c.dst,
                        port: c.dst_port,
                        filter: Filter::emitter(c.src, c.src_port),
                        exact,
                    };
                    shadow.listens.push(listen.clone());
                    Step::Listen(listen)
                }
                Op::Disconnect(link) if link.kind == ConnectionKind::Indirect => {
                    let c = self.resolve_link(&shadow, &link)?;
                    let exact = Some((c.src, c.src_port));
                    let Some(at) = shadow
                        .listens
                        .iter()
                        .position(|l| l.is(c.dst, c.dst_port, exact))
                    else {
                        return Err(EditError::NotConnected(self.describe(&c)));
                    };
                    shadow.listens.remove(at);
                    Step::Unlisten {
                        dst: c.dst,
                        port: c.dst_port,
                        exact,
                    }
                }
                Op::Connect(link) => {
                    let c = self.resolve_link(&shadow, &link)?;
                    self.check_ports(&shadow, &c)?;
                    if shadow.connections.contains(&c) {
                        return Err(EditError::AlreadyConnected(self.describe(&c)));
                    }
                    shadow.connections.push(c);
                    Step::Connect(c)
                }
                Op::Disconnect(link) => {
                    let c = self.resolve_link(&shadow, &link)?;
                    let Some(at) = shadow.connections.iter().position(|x| *x == c) else {
                        return Err(EditError::NotConnected(self.describe(&c)));
                    };
                    shadow.connections.remove(at);
                    Step::Disconnect(c)
                }
                Op::Listen { dst, port, filter } => {
                    let dst = self.resolve(&shadow, &dst)?;
                    let (port, _) =
                        self.find_port(&shadow, dst, ConnectionKind::Indirect, false, &port)?;
                    let listen = Listen {
                        dst,
                        port,
                        filter,
                        exact: None,
                    };
                    shadow.listens.push(listen.clone());
                    Step::Listen(listen)
                }
                Op::Unlisten { dst, port } => {
                    let dst = self.resolve(&shadow, &dst)?;
                    let (port, _) =
                        self.find_port(&shadow, dst, ConnectionKind::Indirect, false, &port)?;
                    shadow.listens.retain(|l| !l.is(dst, port, None));
                    Step::Unlisten {
                        dst,
                        port,
                        exact: None,
                    }
                }
            };
            steps.push(step);
        }
        Ok(steps)
    }

    /// Builds a new block for block id `id`.
    fn build(
        &self,
        id: BlockId,
        recipe: Recipe,
        given: &mut impl Iterator<Item = Box<dyn Block>>,
    ) -> Result<Fresh, EditError> {
        match recipe {
            Recipe::Kind {
                kind,
                params,
                message_capacity,
            } => {
                let name = self.label(id);
                let variables = self.control.state().variables();
                let lookup = |n: &str| {
                    variables
                        .iter()
                        .find(|(v, _)| v == n)
                        .map(|(_, value)| value.clone())
                };
                let control = Control {
                    handle: self.handle().as_writer(Writer::Graph),
                    namespace: "",
                    live_variable: None,
                };
                let built = kind
                    .instantiate_with(
                        &name,
                        &name,
                        &params,
                        &lookup,
                        message_capacity,
                        Some(control),
                    )
                    .map_err(|e| EditError::Build {
                        block: name.clone(),
                        message: e.to_string(),
                    })?;
                Ok(Fresh {
                    block: built.block,
                    declared: Some(built.descriptor.params()),
                    live: built.live,
                })
            }
            Recipe::Factory(make) => Ok(Fresh {
                block: make(),
                declared: None,
                live: Vec::new(),
            }),
            Recipe::Given => Ok(Fresh {
                block: given.next().expect("one given block per Given recipe"),
                declared: None,
                live: Vec::new(),
            }),
        }
    }

    fn label(&self, id: BlockId) -> String {
        self.control.state().label(id).to_string()
    }

    /// A block an edit names, if it's there as the edit so far leaves
    /// the graph.
    fn resolve(&self, shadow: &Shadow, block: &BlockRef) -> Result<BlockId, EditError> {
        let unknown = || {
            EditError::UnknownBlock(match block {
                BlockRef::Id(id) => format!("#{}", id.0),
                BlockRef::Name(name) => name.clone(),
            })
        };
        let id = self.control.state().resolve(block).map_err(|_| unknown())?;
        match shadow.ports.get(&id) {
            Some(Some(_)) => Ok(id),
            Some(None) => Err(unknown()),
            None if self.contains(id) => Ok(id),
            None => Err(unknown()),
        }
    }

    fn resolve_link(&self, shadow: &Shadow, link: &Link) -> Result<Connection, EditError> {
        Ok(Connection {
            kind: link.kind,
            src: self.resolve(shadow, &link.src)?,
            src_port: link.src_port,
            dst: self.resolve(shadow, &link.dst)?,
            dst_port: link.dst_port,
        })
    }

    /// Block `id`'s ports, as the edit so far leaves it.
    fn ports(&self, shadow: &Shadow, id: BlockId) -> Ports {
        match shadow.ports.get(&id) {
            Some(Some(ports)) => ports.clone(),
            _ => Ports::of(self.block_ref(id)),
        }
    }

    /// The graph as it is, for checking an edit against.
    fn shadow(&self) -> Shadow {
        Shadow {
            ports: HashMap::new(),
            connections: self.connections.clone(),
            listens: self.listens.clone(),
        }
    }

    /// A port of block `id`, as the edit so far leaves it.
    fn find_port(
        &self,
        shadow: &Shadow,
        id: BlockId,
        kind: ConnectionKind,
        out: bool,
        port: &PortRef,
    ) -> Result<(usize, PortInfo), EditError> {
        self.ports(shadow, id)
            .port(kind, out, port)
            .map(|(i, info)| (i, info.clone()))
            .map_err(|port| EditError::NoPort {
                block: self.label(id),
                port,
            })
    }

    /// Checks that both ends of `c` exist, are on the same channel, and
    /// carry the same type (an untyped listener hears any).
    fn check_ports(&self, shadow: &Shadow, c: &Connection) -> Result<(), EditError> {
        let (_, src) = self.find_port(shadow, c.src, c.kind, true, &PortRef::Index(c.src_port))?;
        let (_, dst) = self.find_port(shadow, c.dst, c.kind, false, &PortRef::Index(c.dst_port))?;
        if src.channel != dst.channel {
            return Err(EditError::Channel(ChannelError::Invalid(format!(
                "{} joins channel '{}' to channel '{}'",
                self.describe(c),
                src.channel,
                dst.channel
            ))));
        }
        if src.type_id == dst.type_id || dst.untyped {
            return Ok(());
        }
        let what = match c.kind {
            ConnectionKind::Direct => "type mismatch",
            ConnectionKind::Indirect => "message type mismatch",
        };
        Err(EditError::TypeMismatch(format!(
            "{what} connecting {}:{} ({}) -> {}:{} ({})",
            self.label(c.src),
            c.src_port,
            src.type_name,
            self.label(c.dst),
            c.dst_port,
            dst.type_name,
        )))
    }

    /// `c` as text, e.g. `"src:0 -> amp:0"`.
    fn describe(&self, c: &Connection) -> String {
        let prefix = match c.kind {
            ConnectionKind::Direct => "",
            ConnectionKind::Indirect => "message connection ",
        };
        format!(
            "{prefix}{}:{} -> {}:{}",
            self.label(c.src),
            c.src_port,
            self.label(c.dst),
            c.dst_port
        )
    }

    /// Applies checked changes, returning the blocks removed or
    /// replaced.
    fn perform(&mut self, steps: Vec<Step>) -> Vec<Box<dyn Block>> {
        self.unroute();
        let mut old = Vec::new();
        for step in steps {
            match step {
                Step::Add { id, fresh } => {
                    self.put(id, fresh.block);
                    self.control.state().declare(id, fresh.declared, fresh.live);
                }
                Step::Remove { id } => {
                    self.unlink_all(id);
                    self.listens
                        .retain(|l| l.dst != id && l.exact.is_none_or(|(src, _)| src != id));
                    let slot = self.slots[id.0].take().expect("checked by the edit");
                    self.control.state().remove_block(id);
                    old.push(slot.block);
                }
                Step::Replace { id, fresh } => {
                    let touching = self.unlink_all(id);
                    let handlers = self
                        .attach(fresh.block.as_ref())
                        .expect("checked by the edit");
                    let slot = self.slots[id.0].as_mut().expect("checked by the edit");
                    let previous = std::mem::replace(&mut slot.block, fresh.block);
                    slot.handlers = handlers;
                    carry_over(previous.as_ref(), slot.block.as_ref());
                    for c in touching {
                        self.link(c);
                    }
                    let commands =
                        self.control
                            .state()
                            .replace_block(id, fresh.declared, fresh.live);
                    for command in commands {
                        if let Err(e) =
                            self.apply_param(command.block, &command.param, &command.value)
                        {
                            self.control.state().push_error(e);
                        }
                    }
                    old.push(previous);
                }
                Step::Connect(c) => self.link(c),
                Step::Disconnect(c) => self.unlink(c),
                Step::Listen(listen) => self.listens.push(listen),
                Step::Unlisten { dst, port, exact } => match exact {
                    Some(_) => {
                        if let Some(at) = self.listens.iter().position(|l| l.is(dst, port, exact)) {
                            self.listens.remove(at);
                        }
                    }
                    None => self.listens.retain(|l| !l.is(dst, port, None)),
                },
            }
        }
        self.reroute();
        old
    }

    /// Disconnects every indirect-flow stream.
    fn unroute(&mut self) {
        for (dst, port) in std::mem::take(&mut self.error_streams) {
            if let Some(slot) = self.slot(dst) {
                self.errors.disconnect(slot.block.listener(port));
            }
        }
        for c in std::mem::take(&mut self.streams) {
            let (Some(src), Some(dst)) = (self.slot(c.src), self.slot(c.dst)) else {
                continue;
            };
            src.block
                .emitter(c.src_port)
                .disconnect(dst.block.listener(c.dst_port));
        }
    }

    /// Works out the indirect-flow streams from what the listeners were
    /// made to hear, and connects them. The old streams must be
    /// disconnected first ([`Flowgraph::unroute`]).
    fn reroute(&mut self) {
        self.unroute();
        let labels: HashMap<BlockId, String> =
            self.block_ids().map(|id| (id, self.label(id))).collect();
        // Per stream, `None` if it delivers everything, or the payload
        // tests deciding what it delivers.
        let mut found: Vec<(Connection, Option<Vec<Filter>>)> = Vec::new();
        // The same, for the flowgraph's own emitter, per listener.
        type Tests = Option<Vec<Filter>>;
        let mut own: Vec<((BlockId, usize), Tests)> = Vec::new();
        for l in &self.listens {
            let Some(dst) = self.slot(l.dst) else {
                continue;
            };
            if l.port >= dst.block.num_listeners() {
                continue;
            }
            let listener = dst.block.listener(l.port);
            let upstream = self.distances(l.dst, true);
            let downstream = self.distances(l.dst, false);
            for (i, slot) in self.slots.iter().enumerate() {
                let Some(slot) = slot else { continue };
                let src = BlockId(i);
                for e in 0..slot.block.num_emitters() {
                    let emitter = slot.block.emitter(e);
                    if emitter.channel() != listener.channel()
                        || !listener.accepts(emitter.type_id())
                    {
                        continue;
                    }
                    let port_name = port_name(emitter.port_name(), "emit", e);
                    let candidate = Candidate {
                        block: Some(src),
                        label: &labels[&src],
                        port: e,
                        port_name: &port_name,
                        type_id: emitter.type_id(),
                        listener_label: &labels[&l.dst],
                        upstream: &upstream,
                        downstream: &downstream,
                    };
                    let residual = match l.filter.admits(&candidate) {
                        Some(false) => continue,
                        Some(true) => None,
                        None => Some(l.filter.residual(&candidate)),
                    };
                    let c = Connection {
                        kind: ConnectionKind::Indirect,
                        src,
                        src_port: e,
                        dst: l.dst,
                        dst_port: l.port,
                    };
                    match found.iter_mut().find(|(k, _)| *k == c) {
                        None => found.push((c, residual.map(|r| vec![r]))),
                        Some((_, tests)) => match (tests.as_mut(), residual) {
                            (Some(list), Some(r)) => list.push(r),
                            _ => *tests = None,
                        },
                    }
                }
            }
            // The flowgraph's own emitter.
            if self.errors.channel() == listener.channel()
                && listener.accepts(self.errors.type_id())
            {
                let candidate = Candidate {
                    block: None,
                    label: FLOWGRAPH,
                    port: 0,
                    port_name: "errors",
                    type_id: self.errors.type_id(),
                    listener_label: &labels[&l.dst],
                    upstream: &upstream,
                    downstream: &downstream,
                };
                let residual = match l.filter.admits(&candidate) {
                    Some(false) => None,
                    Some(true) => Some(None),
                    None => Some(Some(l.filter.residual(&candidate))),
                };
                if let Some(residual) = residual {
                    let key = (l.dst, l.port);
                    match own.iter_mut().find(|(k, _)| *k == key) {
                        None => own.push((key, residual.map(|r| vec![r]))),
                        Some((_, tests)) => match (tests.as_mut(), residual) {
                            (Some(list), Some(r)) => list.push(r),
                            _ => *tests = None,
                        },
                    }
                }
            }
        }
        let checker = |tests: Option<Vec<Filter>>| -> Option<PayloadCheck> {
            tests.map(|tests| {
                let filter = Filter::Any(tests);
                Arc::new(move |envelope: &crate::indirect::Envelope| {
                    filter.admits_payload(envelope)
                }) as PayloadCheck
            })
        };
        for ((dst, port), tests) in own {
            let listener = self.block_ref(dst).listener(port);
            self.errors.connect(listener, None, checker(tests));
            self.error_streams.push((dst, port));
        }
        for (c, tests) in found {
            let check = checker(tests);
            let src = self.block_ref(c.src);
            let dst = self.block_ref(c.dst);
            src.emitter(c.src_port).connect(
                dst.listener(c.dst_port),
                Some(Source {
                    block: c.src,
                    port: c.src_port,
                }),
                check,
            );
            self.streams.push(c);
        }
        self.equip_emitters();
    }

    /// Tells every block's emitters their block's name and their
    /// channel's unrouted policy.
    fn equip_emitters(&self) {
        for (i, slot) in self.slots.iter().enumerate() {
            let Some(slot) = slot else { continue };
            let label = self.label(BlockId(i));
            for e in 0..slot.block.num_emitters() {
                let emitter = slot.block.emitter(e);
                let unrouted = self
                    .channels
                    .get(emitter.channel())
                    .ok()
                    .map(|c| c.unrouted_policy().clone());
                emitter.equip(&label, unrouted);
            }
        }
    }

    /// Sends the errors queued since the last call (see
    /// [`Flowgraph::take_control_errors`]) on the flowgraph's own
    /// emitter. Returns whether there were any.
    fn publish_errors(&self) -> bool {
        let errors = self.control.state().take_unpublished();
        let any = !errors.is_empty();
        for message in errors {
            self.errors.send(ErrorReport::new(FLOWGRAPH, message));
        }
        any
    }

    /// How many direct-flow connections away from `id` each block
    /// upstream (or downstream) of it is.
    fn distances(&self, id: BlockId, upstream: bool) -> HashMap<BlockId, usize> {
        let mut distances = HashMap::new();
        let mut frontier = vec![id];
        let mut depth = 0;
        while !frontier.is_empty() {
            depth += 1;
            let mut next = Vec::new();
            for at in frontier {
                for c in &self.connections {
                    let (from, to) = if upstream {
                        (c.dst, c.src)
                    } else {
                        (c.src, c.dst)
                    };
                    if from == at && to != id && !distances.contains_key(&to) {
                        distances.insert(to, depth);
                        next.push(to);
                    }
                }
            }
            frontier = next;
        }
        distances
    }

    /// Disconnects everything to and from `id`, returning what was
    /// connected.
    fn unlink_all(&mut self, id: BlockId) -> Vec<Connection> {
        let touching: Vec<Connection> = self
            .connections
            .iter()
            .filter(|c| c.touches(id))
            .copied()
            .collect();
        for c in &touching {
            self.unlink(*c);
        }
        touching
    }

    fn link(&mut self, c: Connection) {
        let was_closed = self.input_closed(&c);
        let src = self.block_ref(c.src);
        let dst = self.block_ref(c.dst);
        src.output(c.src_port).connect(dst.input(c.dst_port));
        self.connections.push(c);
        self.reopened(&c, was_closed);
    }

    fn unlink(&mut self, c: Connection) {
        let was_closed = self.input_closed(&c);
        let src = self.block_ref(c.src);
        let dst = self.block_ref(c.dst);
        src.output(c.src_port).disconnect(dst.input(c.dst_port));
        if let Some(at) = self.connections.iter().position(|x| *x == c) {
            self.connections.remove(at);
        }
        self.reopened(&c, was_closed);
    }

    /// Whether the input `c` ends at is closed.
    fn input_closed(&self, c: &Connection) -> bool {
        c.kind == ConnectionKind::Direct && self.block_ref(c.dst).input(c.dst_port).is_closed()
    }

    /// Starts `c`'s destination again if its input was closed and isn't
    /// any more.
    fn reopened(&mut self, c: &Connection, was_closed: bool) {
        if was_closed && !self.input_closed(c) {
            self.revive(c.dst);
        }
    }

    /// Starts a finished block again, reopening its outputs, and so on
    /// downstream for every block whose input that reopens.
    fn revive(&mut self, id: BlockId) {
        let mut todo = vec![id];
        while let Some(id) = todo.pop() {
            let Some(slot) = self.slots.get_mut(id.0).and_then(Option::as_mut) else {
                continue;
            };
            if !slot.is_done() {
                continue;
            }
            slot.restart();
            let slot = self.slot(id).expect("just seen");
            for port in 0..slot.block.num_outputs() {
                let output = slot.block.output(port);
                if !output.is_closed() {
                    continue;
                }
                let downstream: Vec<(Connection, bool)> = self
                    .connections
                    .iter()
                    .filter(|c| {
                        c.kind == ConnectionKind::Direct && c.src == id && c.src_port == port
                    })
                    .map(|c| (*c, self.input_closed(c)))
                    .collect();
                output.reopen();
                for (c, was_closed) in downstream {
                    if was_closed && !self.input_closed(&c) {
                        todo.push(c.dst);
                    }
                }
            }
        }
    }

    /// Runs the flowgraph to completion: repeatedly calls [`Block::work`]
    /// on every not-yet-done block and then [`Block::handle_messages`]
    /// on every block, in insertion order, until a full round leaves
    /// every block done and delivers no messages.
    ///
    /// The message pass runs every round for every block regardless of
    /// its data-done status — a block finished with its data stream can
    /// still send and receive messages — and counts as progress on its
    /// own, so a message sent late in a round (by a block that comes
    /// after its recipient in insertion order) is guaranteed to be
    /// delivered on the following round rather than silently dropped
    /// once data processing alone would have stopped the loop.
    ///
    /// Each round starts by applying the changes queued through a
    /// [`Handle`] (which counts as progress), edits to the graph
    /// included, and checking for [`Handle::stop`], which ends the run
    /// there.
    pub fn run(&mut self) {
        self.run_loop(false);
    }

    /// Runs the flowgraph until [`Handle::stop`] is called, from another
    /// thread or a hook. Unlike [`Flowgraph::run`], it doesn't return when
    /// nothing has work: it sleeps until a change is queued or a stop is
    /// asked for, looking at the blocks again every [`IDLE_WAIT`]. Use it
    /// for a flowgraph that's changed while it runs (see [`Edit`]), or
    /// fed from other threads.
    pub fn run_until_stopped(&mut self) {
        self.run_loop(true);
    }

    fn run_loop(&mut self, wait: bool) {
        loop {
            if self.control.take_stop() {
                break;
            }
            let mut progressed = self.settle();
            progressed |= self.segment();
            if !progressed {
                if !wait {
                    break;
                }
                self.control.wait(IDLE_WAIT);
            }
        }
        // Changes made in the last round, such as a param a block
        // published, still get their hooks.
        self.settle();
    }

    /// Runs every plane until the flowgraph needs to settle (see
    /// [`Shared::needs_settle`]) or nothing has work. The data plane runs
    /// on this thread; every other plane with functions to run gets a
    /// thread of its own, joined before this returns. Returns whether
    /// anything happened.
    fn segment(&mut self) -> bool {
        let control = &self.control;
        let signal = &control.signal;
        // Lend each block to the planes it has functions on: one plane
        // takes it as it is, several share it behind a lock.
        let mut own: Vec<(String, BlockId, &mut Slot)> = Vec::new();
        let mut several: Vec<(Vec<String>, BlockId, Mutex<&mut Slot>)> = Vec::new();
        for (i, slot) in self.slots.iter_mut().enumerate() {
            let Some(slot) = slot.as_mut() else { continue };
            let mut planes = slot.planes();
            match planes.len() {
                0 => {}
                1 => own.push((planes.remove(0), BlockId(i), slot)),
                _ => several.push((planes, BlockId(i), Mutex::new(slot))),
            }
        }
        let mut planes: Vec<(String, Vec<Member>)> = vec![(plane::DATA.to_string(), Vec::new())];
        let mut members = |plane: &str| -> usize {
            match planes.iter().position(|(p, _)| p == plane) {
                Some(at) => at,
                None => {
                    planes.push((plane.to_string(), Vec::new()));
                    planes.len() - 1
                }
            }
        };
        let mut placed: Vec<(usize, BlockId, Lent)> = Vec::new();
        for (plane, id, slot) in own {
            placed.push((members(&plane), id, Lent::Own(slot)));
        }
        for (names, id, slot) in &several {
            for plane in names {
                placed.push((members(plane), *id, Lent::Shared(slot)));
            }
        }
        for (at, id, lent) in placed {
            planes[at].1.push(Member { id, lent });
        }
        // Blocks in the order they were added, within each plane.
        for (_, list) in &mut planes {
            list.sort_by_key(|m| m.id.0);
        }
        let (main, others) = planes.split_first_mut().expect("the data plane is first");
        if others.is_empty() {
            return main_plane(&mut main.1, control, 0);
        }
        {
            let mut activity = signal.lock();
            activity.stop = false;
            activity.failed = false;
            activity.idle = 0;
        }
        let threads = others.len();
        std::thread::scope(|scope| {
            let handles: Vec<_> = others
                .iter_mut()
                .map(|(name, list)| {
                    let name = name.clone();
                    std::thread::Builder::new()
                        .name(format!("aether-{name}"))
                        .spawn_scoped(scope, move || threaded_plane(&name, list, control))
                        .expect("aether: can't start a plane's thread")
                })
                .collect();
            let stop = plane::StopOnDrop(signal);
            let mut progressed = main_plane(&mut main.1, control, threads);
            drop(stop);
            for handle in handles {
                match handle.join() {
                    Ok(p) => progressed |= p,
                    Err(panic) => std::panic::resume_unwind(panic),
                }
            }
            progressed
        })
    }

    /// Applies every queued change and runs the hooks subscribed to what
    /// changed, then applies the changes those hooks made, and so on, up
    /// to [`HOOK_DEPTH`] rounds of hooks. Returns whether anything was
    /// applied or heard.
    fn settle(&mut self) -> bool {
        let mut any = self.apply_pending();
        let mut looped = true;
        for _ in 0..HOOK_DEPTH {
            if !self.control.run_hooks() {
                looped = false;
                break;
            }
            any = true;
            self.apply_pending();
        }
        if looped {
            let mut state = self.control.state();
            if state.has_changes() {
                state.drop_changes();
                state.push_error(ControlError::HookLoop);
            }
        }
        self.publish_errors() || any
    }

    /// Runs the hooks for changes made directly on the flowgraph. The
    /// changes those hooks make are queued, for the next run.
    fn notify(&mut self) {
        self.control.run_hooks();
    }

    /// The block behind a [`BlockId`], as a trait object. Panics if the
    /// block was removed; see [`Flowgraph::contains`].
    pub fn block(&self, id: BlockId) -> &dyn Block {
        match self.slot(id) {
            Some(slot) => slot.block.as_ref(),
            None => panic!("block #{} isn't in the flowgraph", id.0),
        }
    }

    /// Recovers a shared reference to the concrete block behind a
    /// [`BlockId`], if `T` matches the type it was added with (and the
    /// block wasn't removed).
    pub fn get<T: Block>(&self, id: BlockId) -> Option<&T> {
        self.slot(id)?.block.as_any().downcast_ref::<T>()
    }

    /// Recovers a mutable reference to the concrete block behind a
    /// [`BlockId`], if `T` matches the type it was added with (and the
    /// block wasn't removed).
    pub fn get_mut<T: Block>(&mut self, id: BlockId) -> Option<&mut T> {
        self.slots
            .get_mut(id.0)?
            .as_mut()?
            .block
            .as_any_mut()
            .downcast_mut::<T>()
    }
}

/// The arrivals so far at `block`'s receiving ports on `channel`, and
/// which of those ports have items waiting.
/// A block lent to a plane for one [`Flowgraph::segment`].
enum Lent<'a, 's> {
    /// Only this plane calls it.
    Own(&'a mut Slot),
    /// Several planes do, one call at a time.
    Shared(&'s Mutex<&'a mut Slot>),
}

struct Member<'a, 's> {
    id: BlockId,
    lent: Lent<'a, 's>,
}

impl Member<'_, '_> {
    fn run(&mut self, flow: Flow, plane: &str, control: &Shared) -> bool {
        match &mut self.lent {
            Lent::Own(slot) => run_slot(self.id, slot, flow, plane, control),
            Lent::Shared(slot) => {
                let mut slot = slot.lock().unwrap_or_else(|e| e.into_inner());
                run_slot(self.id, &mut slot, flow, plane, control)
            }
        }
    }
}

/// One round of a plane: every block's functions for its direct
/// channels on it, then for its indirect ones, each called as its
/// channel's execution policy says. Returns whether anything happened.
fn plane_round(members: &mut [Member], plane: &str, control: &Shared) -> bool {
    let mut progressed = false;
    for flow in [Flow::Direct, Flow::Indirect] {
        for member in members.iter_mut() {
            progressed |= member.run(flow, plane, control);
        }
    }
    progressed
}

/// The data plane, on the run's thread: rounds until the flowgraph needs
/// to settle, or until a round does nothing while the `threads` other
/// planes are asleep with nothing new. Returns whether anything
/// happened.
fn main_plane(members: &mut [Member], control: &Shared, threads: usize) -> bool {
    let signal = &control.signal;
    let mut any = false;
    loop {
        if control.needs_settle() {
            return any;
        }
        let (sends, progress) = {
            let a = signal.lock();
            (a.sends, a.progress)
        };
        if plane_round(members, plane::DATA, control) {
            any = true;
            continue;
        }
        if threads == 0 {
            if signal.lock().sends == sends {
                return any;
            }
            continue;
        }
        // Wait for the other planes to go to sleep, looking up now and
        // then in case the flowgraph needs to settle.
        loop {
            let activity = signal.lock();
            if activity.failed {
                return any;
            }
            if activity.idle == threads {
                if activity.sends == sends && activity.progress == progress {
                    return any;
                }
                any |= activity.progress != progress;
                break;
            }
            drop(signal.wait_timeout(activity, PLANE_WAIT));
            if control.needs_settle() {
                return any;
            }
        }
    }
}

/// A plane on a thread of its own: rounds while there's work, then sleeps
/// until something is sent, until the run tells it to stop. Returns
/// whether anything happened.
fn threaded_plane(plane: &str, members: &mut [Member], control: &Shared) -> bool {
    let signal = &control.signal;
    let _fail = plane::FailOnPanic(signal);
    let mut any = false;
    loop {
        let sends = signal.lock().sends;
        if plane_round(members, plane, control) {
            any = true;
            signal.lock().progress += 1;
            continue;
        }
        let mut activity = signal.lock();
        if activity.stop {
            return any;
        }
        if activity.sends != sends {
            continue;
        }
        activity.idle += 1;
        signal.notify();
        while activity.sends == sends && !activity.stop {
            activity = signal.wait(activity);
        }
        activity.idle -= 1;
        if activity.stop {
            return any;
        }
    }
}

/// Calls block `id`'s functions for channels of `flow` on `plane` that
/// are due. Returns whether anything happened.
fn run_slot(id: BlockId, slot: &mut Slot, flow: Flow, plane: &str, control: &Shared) -> bool {
    let was_done = slot.is_done();
    let mut progressed = false;
    for (h, bound) in slot.handlers.iter_mut().enumerate() {
        if !bound.active || bound.channel.flow() != flow || bound.channel.plane_name() != plane {
            continue;
        }
        let (arrivals, waiting) = receiving(slot.block.as_ref(), &bound.channel);
        let call = Call {
            done: bound.done,
            arrived: arrivals != bound.seen,
            waiting: !waiting.is_empty(),
        };
        if !bound.channel.execution_policy().should_call(&call) {
            continue;
        }
        bound.seen = arrivals;
        let mut cx = ChannelCx {
            channel: &bound.channel,
            waiting: &waiting,
        };
        match slot.block.handle(h, &mut cx) {
            WorkStatus::Ok => progressed = true,
            WorkStatus::Idle => progressed |= call.arrived,
            WorkStatus::Done if flow == Flow::Direct => {
                bound.done = true;
                progressed = true;
            }
            WorkStatus::Done => progressed |= call.arrived,
        }
    }
    if !was_done && slot.is_done() {
        control.state().finished(id);
    }
    progressed
}

fn receiving(block: &dyn Block, channel: &Channel) -> (u64, Vec<usize>) {
    let name = channel.name();
    let mut arrivals = 0u64;
    let mut waiting = Vec::new();
    match channel.flow() {
        Flow::Direct => {
            for i in 0..block.num_inputs() {
                let input = block.input(i);
                if input.channel() == name {
                    arrivals = arrivals.wrapping_add(input.arrivals());
                    if !input.is_empty() {
                        waiting.push(i);
                    }
                }
            }
        }
        Flow::Indirect => {
            for i in 0..block.num_listeners() {
                let listener = block.listener(i);
                if listener.channel() == name {
                    arrivals = arrivals.wrapping_add(listener.arrivals());
                    if !listener.is_empty() {
                        waiting.push(i);
                    }
                }
            }
        }
    }
    (arrivals, waiting)
}

/// Moves a replaced block's waiting items and messages to its
/// replacement, port by port, where the two carry the same type.
fn carry_over(old: &dyn Block, new: &dyn Block) {
    for i in 0..old.num_inputs().min(new.num_inputs()) {
        let (from, to) = (old.input(i), new.input(i));
        if from.type_id() == to.type_id() {
            from.move_into(to);
        }
    }
    for i in 0..old.num_listeners().min(new.num_listeners()) {
        let (from, to) = (old.listener(i), new.listener(i));
        if from.type_id() == to.type_id() {
            from.move_into(to);
        }
    }
}

impl Drop for Flowgraph {
    /// Drops the hooks, which may hold handles to this flowgraph, and the
    /// changes still queued (outside the registry's lock, since an edit
    /// gives back its reserved ids when it's dropped).
    fn drop(&mut self) {
        let pending = {
            let mut state = self.control.state();
            state.clear_subscriptions();
            state.take_pending()
        };
        drop(pending);
    }
}

impl Default for Flowgraph {
    fn default() -> Self {
        Self::new()
    }
}
