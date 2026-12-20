use std::any::Any;

use crate::block::{Block, BlockReport, WorkStatus};
use crate::port::{InputPort, OutputPort};

/// Collects every item it receives into an in-memory `Vec`.
///
/// Mirrors GNU Radio's `blocks.vector_sink_f`.
pub struct VectorSink<T: Send + 'static> {
    name: String,
    input: InputPort,
    data: Vec<T>,
}

impl<T: Send + 'static> VectorSink<T> {
    /// Creates an empty sink.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            input: InputPort::new::<T>(),
            data: Vec::new(),
        }
    }

    /// The items collected so far.
    pub fn data(&self) -> &[T] {
        &self.data
    }
}

impl<T: Send + 'static> Block for VectorSink<T> {
    fn name(&self) -> &str {
        &self.name
    }

    fn num_inputs(&self) -> usize {
        1
    }

    fn num_outputs(&self) -> usize {
        0
    }

    fn input(&self, idx: usize) -> &InputPort {
        assert_eq!(idx, 0, "{}: only has input port 0", self.name);
        &self.input
    }

    fn output(&self, idx: usize) -> &OutputPort {
        panic!(
            "{}: no output port {idx} (sink blocks have none)",
            self.name
        )
    }

    fn work(&mut self) -> WorkStatus {
        let mut popped = false;
        while let Some(item) = self.input.pop::<T>() {
            self.data.push(item);
            popped = true;
        }
        if self.input.is_closed() {
            WorkStatus::Done
        } else if popped {
            WorkStatus::Ok
        } else {
            WorkStatus::Idle
        }
    }

    fn report(&self) -> Option<BlockReport> {
        let data: &dyn Any = &self.data;
        let series = if let Some(v) = data.downcast_ref::<Vec<f32>>() {
            v.iter().map(|&x| f64::from(x)).collect()
        } else if let Some(v) = data.downcast_ref::<Vec<i32>>() {
            v.iter().map(|&x| f64::from(x)).collect()
        } else if let Some(v) = data.downcast_ref::<Vec<f64>>() {
            v.clone()
        } else {
            Vec::new()
        };
        let n = self.data.len();
        Some(BlockReport {
            summary: format!("{n} item{}", if n == 1 { "" } else { "s" }),
            series,
        })
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}
