//! The [`Flowgraph`]: owns a set of blocks, wires them together, and
//! drives them to completion.

use std::fmt;

use crate::block::{Block, WorkStatus};

/// A handle to a block previously added to a [`Flowgraph`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockId(usize);

/// Returned by [`Flowgraph::connect`] when the output and input port
/// being wired together carry different item types.
#[derive(Debug, Clone)]
pub struct ConnectError(String);

impl fmt::Display for ConnectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ConnectError {}

/// A directed graph of [`Block`]s connected through typed ports.
///
/// Blocks are added with [`Flowgraph::add`] and wired together with
/// [`Flowgraph::connect`]; [`Flowgraph::run`] then drives every block's
/// [`Block::work`] method in rounds, in the order the blocks were added,
/// until every block reports [`WorkStatus::Done`] or a round makes no
/// progress at all.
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

    /// Runs the flowgraph to completion: repeatedly calls [`Block::work`]
    /// on every not-yet-done block, in insertion order, until every block
    /// is done or a full round makes no progress.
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
            if self.done.iter().all(|&d| d) || !progressed {
                break;
            }
        }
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

#[cfg(test)]
mod tests {
    use crate::Flowgraph;
    use crate::blocks::{Map, VectorSink, VectorSource};

    #[test]
    fn connect_rejects_type_mismatch() {
        let mut fg = Flowgraph::new();
        let source = fg.add(VectorSource::new("ints", vec![1i32, 2, 3]));
        let sink = fg.add(VectorSink::<f32>::new("floats"));

        let err = fg.connect(source, 0, sink, 0).unwrap_err();
        assert!(err.to_string().contains("type mismatch"));
    }

    #[test]
    fn run_terminates_on_unconnected_input_instead_of_hanging() {
        // `sink` is added but never connected to anything: its input port
        // will never close. `run()` must still return instead of looping
        // forever.
        let mut fg = Flowgraph::new();
        let _source = fg.add(VectorSource::new("ints", vec![1i32, 2, 3]));
        let sink = fg.add(VectorSink::<i32>::new("orphan"));

        fg.run();

        assert!(fg.get::<VectorSink<i32>>(sink).unwrap().data().is_empty());
    }

    #[test]
    fn get_recovers_concrete_block_after_run() {
        let mut fg = Flowgraph::new();
        let source = fg.add(VectorSource::new("ints", vec![1i32, 2, 3]));
        let doubled = fg.add(Map::new("double", |x: i32| x * 2));
        let sink = fg.add(VectorSink::<i32>::new("collector"));

        fg.connect(source, 0, doubled, 0).unwrap();
        fg.connect(doubled, 0, sink, 0).unwrap();
        fg.run();

        assert_eq!(fg.get::<VectorSink<i32>>(sink).unwrap().data(), &[2, 4, 6]);
        assert!(fg.get::<VectorSource<i32>>(sink).is_none());
    }

    #[test]
    fn fresh_flowgraph_runs_and_returns_immediately() {
        Flowgraph::new().run();
    }

    #[test]
    fn output_fans_out_to_multiple_inputs() {
        use crate::blocks::Add;

        let mut fg = Flowgraph::new();
        let source = fg.add(VectorSource::new("ints", vec![1i32, 2, 3]));
        let a = fg.add(VectorSink::<i32>::new("a"));
        let b = fg.add(VectorSink::<i32>::new("b"));

        // Same output, two destinations: both should see every item.
        fg.connect(source, 0, a, 0).unwrap();
        fg.connect(source, 0, b, 0).unwrap();
        fg.run();

        assert_eq!(fg.get::<VectorSink<i32>>(a).unwrap().data(), &[1, 2, 3]);
        assert_eq!(fg.get::<VectorSink<i32>>(b).unwrap().data(), &[1, 2, 3]);

        // `Add` has two independent input ports, wired from two sources.
        let mut fg = Flowgraph::new();
        let x = fg.add(VectorSource::new("x", vec![1.0f32, 2.0, 3.0]));
        let y = fg.add(VectorSource::new("y", vec![10.0f32, 20.0, 30.0]));
        let add = fg.add(Add::new("add"));
        let sink = fg.add(VectorSink::<f32>::new("sum"));

        fg.connect(x, 0, add, 0).unwrap();
        fg.connect(y, 0, add, 1).unwrap();
        fg.connect(add, 0, sink, 0).unwrap();
        fg.run();

        assert_eq!(
            fg.get::<VectorSink<f32>>(sink).unwrap().data(),
            &[11.0, 22.0, 33.0]
        );
    }
}
