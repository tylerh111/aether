use std::any::Any;

use crate::block::{Block, WorkStatus};
use crate::port::{InputPort, OutputPort};

use super::map::Map;

/// Multiplies every sample by a constant gain.
///
/// Mirrors GNU Radio's `blocks.multiply_const_ff`. Implemented as a thin
/// wrapper around [`Map`] to demonstrate composing blocks out of other
/// blocks.
pub struct Scale {
    inner: Map<f32, f32, Box<dyn FnMut(f32) -> f32>>,
}

impl Scale {
    /// Creates a transform that multiplies every sample by `gain`.
    pub fn new(name: impl Into<String>, gain: f32) -> Self {
        Self {
            inner: Map::new(name, Box::new(move |x| x * gain)),
        }
    }
}

impl Block for Scale {
    fn name(&self) -> &str {
        self.inner.name()
    }

    fn num_inputs(&self) -> usize {
        1
    }

    fn num_outputs(&self) -> usize {
        1
    }

    fn input(&self, idx: usize) -> &InputPort {
        self.inner.input(idx)
    }

    fn output(&self, idx: usize) -> &OutputPort {
        self.inner.output(idx)
    }

    fn work(&mut self) -> WorkStatus {
        self.inner.work()
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}
