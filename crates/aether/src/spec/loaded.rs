//! [`LoadedFlowgraph`]: the result of loading a spec file.

use std::collections::HashMap;

use crate::flowgraph::BlockId;
use crate::variable::Value;
use crate::{Block, BlockReport, Flowgraph};

/// A [`Flowgraph`] built from a spec file, its header metadata, and the
/// mapping from each block's (possibly dotted, for scope-nested blocks)
/// spec-file `id` to its runtime [`BlockId`] so results can be retrieved
/// by the same name used in the file.
#[derive(Debug)]
pub struct LoadedFlowgraph {
    pub flowgraph: Flowgraph,
    pub name: String,
    pub description: Option<String>,
    pub author: Option<String>,
    pub license: Option<String>,
    pub(super) block_ids: HashMap<String, BlockId>,
    pub(super) variables: HashMap<String, Value>,
}

impl LoadedFlowgraph {
    /// Runs the underlying flowgraph to completion. Shorthand for
    /// `self.flowgraph.run()`.
    pub fn run(&mut self) {
        self.flowgraph.run();
    }

    /// The runtime [`BlockId`] of the block that was declared with the
    /// given spec-file `id`, if any. For a block nested inside a scope
    /// instance, `id` is the dotted path, e.g. `"stage.capture"`.
    pub fn block_id(&self, id: &str) -> Option<BlockId> {
        self.block_ids.get(id).copied()
    }

    /// The resolved value of the variable declared with the given
    /// spec-file `id`, if any. For a variable declared inside a scope
    /// instance, `id` is the dotted path, e.g. `"stage.factor"`.
    pub fn variable(&self, id: &str) -> Option<&Value> {
        self.variables.get(id)
    }

    /// Every block's (dotted) spec-file id and runtime [`BlockId`], in no
    /// particular order.
    pub fn blocks(&self) -> impl Iterator<Item = (&str, BlockId)> {
        self.block_ids
            .iter()
            .map(|(id, &block)| (id.as_str(), block))
    }

    /// Every variable's (dotted) spec-file id and resolved value, in no
    /// particular order.
    pub fn variables(&self) -> impl Iterator<Item = (&str, &Value)> {
        self.variables
            .iter()
            .map(|(id, value)| (id.as_str(), value))
    }

    /// Every block's [`Block::report`], keyed by its (dotted) spec-file
    /// id and sorted by id. Blocks that report nothing are left out.
    pub fn reports(&self) -> Vec<(String, BlockReport)> {
        let mut reports: Vec<_> = self
            .block_ids
            .iter()
            .filter_map(|(id, &block)| Some((id.clone(), self.flowgraph.block(block).report()?)))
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
