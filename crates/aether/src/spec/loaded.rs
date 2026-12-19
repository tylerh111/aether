//! [`LoadedFlowgraph`]: the result of loading a spec file.

use std::collections::HashMap;

use crate::control::{BlockRef, ControlError, Handle, IntoTarget, Target};
use crate::flowgraph::{BlockId, Edit, EditError};
use crate::variable::{SharedReader, Value, ValueType};
use crate::{Block, BlockReport, Flowgraph};

/// A [`Flowgraph`] built from a spec file and its header metadata. Each
/// block is named by its (possibly dotted, for scope-nested blocks)
/// spec-file `id`, so results can be retrieved by the same name used in
/// the file; blocks added later (see [`Edit`]) by the names they're
/// added with.
#[derive(Debug)]
pub struct LoadedFlowgraph {
    pub flowgraph: Flowgraph,
    pub name: String,
    pub description: Option<String>,
    pub author: Option<String>,
    pub license: Option<String>,
    pub(super) variables: HashMap<String, Value>,
}

impl LoadedFlowgraph {
    /// Runs the underlying flowgraph to completion. Shorthand for
    /// `self.flowgraph.run()`.
    pub fn run(&mut self) {
        self.flowgraph.run();
    }

    /// Runs the underlying flowgraph until it's stopped; see
    /// [`Flowgraph::run_until_stopped`].
    pub fn run_until_stopped(&mut self) {
        self.flowgraph.run_until_stopped();
    }

    /// An empty [`Edit`]; see [`Flowgraph::edit`].
    pub fn edit(&self) -> Edit {
        self.flowgraph.edit()
    }

    /// Applies an edit now; see [`Flowgraph::apply`].
    pub fn apply(&mut self, edit: Edit) -> Result<(), EditError> {
        self.flowgraph.apply(edit)
    }

    /// The runtime [`BlockId`] of the block that was declared with the
    /// given spec-file `id`, if any. For a block nested inside a scope
    /// instance, `id` is the dotted path, e.g. `"stage.capture"`.
    pub fn block_id(&self, id: &str) -> Option<BlockId> {
        self.flowgraph
            .find(id)
            .filter(|&b| self.flowgraph.contains(b))
    }

    /// The value of the variable declared with the given spec-file `id`,
    /// if any: its current value for a live variable, otherwise the value
    /// it had when the spec loaded. For a variable declared inside a
    /// scope instance, `id` is the dotted path, e.g. `"stage.factor"`.
    pub fn variable(&self, id: &str) -> Option<Value> {
        self.flowgraph
            .variable(id)
            .or_else(|| self.variables.get(id).cloned())
    }

    /// Every block's name (its dotted spec-file id) and runtime
    /// [`BlockId`], in id order.
    pub fn blocks(&self) -> Vec<(String, BlockId)> {
        self.flowgraph.named_blocks()
    }

    /// Every variable's (dotted) spec-file id and value (see
    /// [`LoadedFlowgraph::variable`]), sorted by id.
    pub fn variables(&self) -> Vec<(String, Value)> {
        let mut all: Vec<(String, Value)> = self
            .variables
            .keys()
            .filter_map(|id| Some((id.clone(), self.variable(id)?)))
            .collect();
        all.sort_by(|a, b| a.0.cmp(&b.0));
        all
    }

    /// Whether the variable with this (dotted) id is live.
    pub fn is_live(&self, id: &str) -> bool {
        self.flowgraph.variable(id).is_some()
    }

    /// A reader for live variable `id` (its dotted path), if it has an
    /// `access`; see [`Handle::shared`].
    pub fn shared<T: ValueType + 'static>(
        &self,
        id: &str,
    ) -> Result<SharedReader<T>, ControlError> {
        self.flowgraph.handle().shared(id)
    }

    /// A [`Handle`] for changing the flowgraph while it runs. Blocks are
    /// named by their (dotted) spec-file ids. See [`crate::control`].
    pub fn handle(&self) -> Handle {
        self.flowgraph.handle()
    }

    /// Changes a live param now; see [`crate::Flowgraph::set_param`].
    pub fn set_param(
        &mut self,
        block: impl Into<BlockRef>,
        param: &str,
        value: impl Into<Value>,
    ) -> Result<(), ControlError> {
        self.flowgraph.set_param(block, param, value)
    }

    /// Sets `target`, a param (`"stage.amp:gain"`) or a live variable
    /// (`"stage.factor"`), now; see [`crate::Flowgraph::set`].
    pub fn set(
        &mut self,
        target: impl IntoTarget,
        value: impl Into<Value>,
    ) -> Result<(), ControlError> {
        self.flowgraph.set(target, value)
    }

    /// The current value of `target`: a param, or any variable (a
    /// variable that isn't live has the value it was loaded with).
    pub fn value(&self, target: impl IntoTarget) -> Result<Option<Value>, ControlError> {
        match target.into_target()? {
            Target::Variable(name) => self
                .variable(&name)
                .map(Some)
                .ok_or(ControlError::UnknownVariable(name)),
            target => self.flowgraph.value(target),
        }
    }

    /// The value live param `param` of `block` last took; see
    /// [`crate::Flowgraph::param`].
    pub fn param(
        &self,
        block: impl Into<BlockRef>,
        param: &str,
    ) -> Result<Option<Value>, ControlError> {
        self.flowgraph.param(block, param)
    }

    /// Sets a live variable, and every param that follows it, now; see
    /// [`crate::Flowgraph::set_variable`].
    pub fn set_variable(&mut self, id: &str, value: impl Into<Value>) -> Result<(), ControlError> {
        self.flowgraph.set_variable(id, value)
    }

    /// Every block's [`Block::report`], keyed by its (dotted) spec-file
    /// id and sorted by id. Blocks that report nothing are left out.
    pub fn reports(&self) -> Vec<(String, BlockReport)> {
        let mut reports: Vec<_> = self
            .blocks()
            .into_iter()
            .filter_map(|(id, block)| Some((id, self.flowgraph.block(block).report()?)))
            .collect();
        reports.sort_by(|a, b| a.0.cmp(&b.0));
        reports
    }

    /// Recovers a shared reference to the concrete block declared with
    /// the given spec-file `id`, if `T` matches the type it was
    /// constructed as.
    pub fn get<T: Block>(&self, id: &str) -> Option<&T> {
        self.flowgraph.get::<T>(self.block_id(id)?)
    }

    /// Recovers a mutable reference to the concrete block declared with
    /// the given spec-file `id`, if `T` matches the type it was
    /// constructed as.
    pub fn get_mut<T: Block>(&mut self, id: &str) -> Option<&mut T> {
        let block_id = self.block_id(id)?;
        self.flowgraph.get_mut::<T>(block_id)
    }
}
