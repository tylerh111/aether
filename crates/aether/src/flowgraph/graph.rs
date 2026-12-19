use std::fmt;
use std::sync::Arc;

use crate::block::{Block, WorkStatus};
use crate::catalog::{self, BlockParams, Built, Control};
use crate::control::{
    BlockRef, ControlError, HOOK_DEPTH, Handle, IntoTarget, LiveVariable, ParamError, Shared,
    Target, Writer,
};
use crate::spec::{LoadError, Params};
use crate::variable::{SharedReader, Value, ValueType};

use super::block_id::BlockId;
use super::error::ConnectError;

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
/// round. This is a simple, single-threaded, cooperative scheduler —
/// deliberately much simpler than GNU Radio's, but built on the same
/// block/port/flowgraph vocabulary.
pub struct Flowgraph {
    blocks: Vec<Box<dyn Block>>,
    done: Vec<bool>,
    control: Arc<Shared>,
}

impl fmt::Debug for Flowgraph {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Flowgraph")
            .field(
                "blocks",
                &self.blocks.iter().map(|b| b.name()).collect::<Vec<_>>(),
            )
            .finish()
    }
}

impl Flowgraph {
    /// Creates an empty flowgraph.
    pub fn new() -> Self {
        Self {
            blocks: Vec::new(),
            done: Vec::new(),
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
        let id = BlockId(self.blocks.len());
        self.control.state().register(id, name, None, Vec::new());
        self.push(block)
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
        let id = BlockId(self.blocks.len());
        self.control
            .state()
            .register(id, block.name().to_string(), Some(&declared), live);
        self.push(Box::new(block))
    }

    /// Adds a block built from a catalog entry under `name`. The entry
    /// lets handles check param changes before queuing them, and its live
    /// params' starting values seed the registry.
    pub(crate) fn add_built(&mut self, built: Built<'static>, name: String) -> BlockId {
        let id = BlockId(self.blocks.len());
        self.control
            .state()
            .register(id, name, Some(built.descriptor.params()), built.live);
        self.push(built.block)
    }

    fn push(&mut self, block: Box<dyn Block>) -> BlockId {
        let id = BlockId(self.blocks.len());
        self.blocks.push(block);
        self.done.push(false);
        id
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
        let result = self.apply(id, param, &value);
        self.notify();
        result
    }

    fn apply(&mut self, id: BlockId, param: &str, value: &Value) -> Result<(), ControlError> {
        let label = || self.control.state().label(id).to_string();
        match self.blocks[id.0].set_param(param, value) {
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
        let result = self.apply(id, param, &value).inspect_err(|_| {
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
        let result = commands
            .iter()
            .try_for_each(|command| self.apply(command.block, &command.param, &command.value));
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
        for command in pending {
            if let Err(e) = self.apply(command.block, &command.param, &command.value) {
                self.control.state().push_error(e);
            }
        }
        any
    }

    /// Connects output port `src_port` of `src` to input port `dst_port`
    /// of `dst`, so that everything pushed to the output is also
    /// delivered to that input. Fails if the two ports carry different
    /// item types. May be called more than once with the same `src`
    /// output to fan it out to several inputs.
    pub fn connect(
        &mut self,
        src: BlockId,
        src_port: usize,
        dst: BlockId,
        dst_port: usize,
    ) -> Result<(), ConnectError> {
        let out = self.blocks[src.0].output(src_port);
        let inp = self.blocks[dst.0].input(dst_port);
        if out.type_id() != inp.type_id() {
            return Err(ConnectError(format!(
                "type mismatch connecting {}:{} ({}) -> {}:{} ({})",
                self.blocks[src.0].name(),
                src_port,
                out.type_name(),
                self.blocks[dst.0].name(),
                dst_port,
                inp.type_name(),
            )));
        }
        out.connect(inp);
        Ok(())
    }

    /// Connects message outbox `src_port` of `src` to message inbox
    /// `dst_port` of `dst`, so that everything sent to the outbox is
    /// also delivered to that inbox. Fails if the two ports carry
    /// different message types. May be called more than once with the
    /// same `src` outbox to fan it out to several inboxes. A wholly
    /// separate connection space from [`Flowgraph::connect`] — data and
    /// message ports are numbered independently, so `(src, 0)` here has
    /// nothing to do with `(src, 0)` on the data side.
    pub fn connect_message(
        &mut self,
        src: BlockId,
        src_port: usize,
        dst: BlockId,
        dst_port: usize,
    ) -> Result<(), ConnectError> {
        let out = self.blocks[src.0].message_output(src_port);
        let inp = self.blocks[dst.0].message_input(dst_port);
        if out.type_id() != inp.type_id() {
            return Err(ConnectError(format!(
                "message type mismatch connecting {}:{} ({}) -> {}:{} ({})",
                self.blocks[src.0].name(),
                src_port,
                out.type_name(),
                self.blocks[dst.0].name(),
                dst_port,
                inp.type_name(),
            )));
        }
        out.connect(inp);
        Ok(())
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
    /// [`Handle`] (which counts as progress) and checking for
    /// [`Handle::stop`], which ends the run there.
    pub fn run(&mut self) {
        loop {
            if self.control.take_stop() {
                break;
            }
            let mut progressed = self.settle();

            for (i, block) in self.blocks.iter_mut().enumerate() {
                if self.done[i] {
                    continue;
                }
                match block.work() {
                    WorkStatus::Ok => progressed = true,
                    WorkStatus::Idle => {}
                    WorkStatus::Done => {
                        self.done[i] = true;
                        progressed = true;
                    }
                }
            }

            for block in self.blocks.iter_mut() {
                let had_pending =
                    (0..block.num_message_inputs()).any(|i| !block.message_input(i).is_empty());
                block.handle_messages();
                if had_pending {
                    progressed = true;
                }
            }

            if !progressed {
                break;
            }
        }
        // Changes made in the last round, such as a param a block
        // published, still get their hooks.
        self.settle();
    }

    /// Applies every queued change and runs the hooks subscribed to what
    /// changed, then applies the changes those hooks made, and so on, up
    /// to [`HOOK_DEPTH`] rounds of hooks. Returns whether anything was
    /// applied or heard.
    fn settle(&mut self) -> bool {
        let mut any = self.apply_pending();
        for _ in 0..HOOK_DEPTH {
            if !self.control.run_hooks() {
                return any;
            }
            any = true;
            self.apply_pending();
        }
        let mut state = self.control.state();
        if state.has_changes() {
            state.drop_changes();
            state.push_error(ControlError::HookLoop);
        }
        any
    }

    /// Runs the hooks for changes made directly on the flowgraph. The
    /// changes those hooks make are queued, for the next run.
    fn notify(&mut self) {
        self.control.run_hooks();
    }

    /// The block behind a [`BlockId`], as a trait object.
    pub fn block(&self, id: BlockId) -> &dyn Block {
        self.blocks[id.0].as_ref()
    }

    /// Recovers a shared reference to the concrete block behind a
    /// [`BlockId`], if `T` matches the type it was added with.
    pub fn get<T: Block>(&self, id: BlockId) -> Option<&T> {
        self.blocks[id.0].as_any().downcast_ref::<T>()
    }

    /// Recovers a mutable reference to the concrete block behind a
    /// [`BlockId`], if `T` matches the type it was added with.
    pub fn get_mut<T: Block>(&mut self, id: BlockId) -> Option<&mut T> {
        self.blocks[id.0].as_any_mut().downcast_mut::<T>()
    }
}

impl Drop for Flowgraph {
    /// Drops the hooks, which may hold handles to this flowgraph.
    fn drop(&mut self) {
        self.control.state().clear_subscriptions();
    }
}

impl Default for Flowgraph {
    fn default() -> Self {
        Self::new()
    }
}
