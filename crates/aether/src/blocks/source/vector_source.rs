use std::any::Any;

use crate::block::{Block, WorkStatus};
use crate::port::{InputPort, OutputPort};

/// Replays a fixed, in-memory sequence of items, one item per
/// [`Block::work`] call, closing its output once exhausted.
///
/// Mirrors GNU Radio's `blocks.vector_source`.
pub struct VectorSource<T: Clone + Send + 'static> {
    name: String,
    items: std::vec::IntoIter<T>,
    output: OutputPort,
}

impl<T: Clone + Send + 'static> VectorSource<T> {
    /// Creates a source that will emit `items` in order, one per call to
    /// [`Block::work`].
    pub fn new(name: impl Into<String>, items: Vec<T>) -> Self {
        Self {
            name: name.into(),
            items: items.into_iter(),
            output: OutputPort::new::<T>(),
        }
    }
}

impl<T: Clone + Send + 'static> Block for VectorSource<T> {
    fn name(&self) -> &str {
        &self.name
    }

    fn num_inputs(&self) -> usize {
        0
    }

    fn num_outputs(&self) -> usize {
        1
    }

    fn input(&self, idx: usize) -> &InputPort {
        panic!(
            "{}: no input port {idx} (source blocks have none)",
            self.name
        )
    }

    fn output(&self, idx: usize) -> &OutputPort {
        assert_eq!(idx, 0, "{}: only has output port 0", self.name);
        &self.output
    }

    fn work(&mut self) -> WorkStatus {
        match self.items.next() {
            Some(item) => {
                self.output.push(item);
                WorkStatus::Ok
            }
            None => {
                self.output.close();
                WorkStatus::Done
            }
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}
