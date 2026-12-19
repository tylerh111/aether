use std::fmt;

use crate::block::{Block, WorkStatus};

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
        }
    }

    /// Adds a block to the flowgraph and returns a handle to it.
    pub fn add(&mut self, block: impl Block + 'static) -> BlockId {
        self.add_boxed(Box::new(block))
    }

    /// Adds an already-boxed block to the flowgraph and returns a handle
    /// to it. Useful when the concrete block type is only known at
    /// runtime, e.g. when building a flowgraph from [`crate::spec`].
    pub fn add_boxed(&mut self, block: Box<dyn Block>) -> BlockId {
        self.blocks.push(block);
        self.done.push(false);
        BlockId(self.blocks.len() - 1)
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
    pub fn run(&mut self) {
        loop {
            let mut progressed = false;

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

impl Default for Flowgraph {
    fn default() -> Self {
        Self::new()
    }
}
