use std::any::Any;
use std::fmt::Debug;
use std::marker::PhantomData;

use crate::block::{Block, WorkStatus};
use crate::port::{InputPort, OutputPort};

/// Prints every item it receives to stdout.
///
/// Mirrors GNU Radio's `blocks.message_debug` used as a quick probe on a
/// flowgraph branch.
pub struct PrintSink<T: Debug + Send + 'static> {
    name: String,
    input: InputPort,
    _marker: PhantomData<T>,
}

impl<T: Debug + Send + 'static> PrintSink<T> {
    /// Creates a sink that prints each item prefixed with its name.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            input: InputPort::new::<T>(),
            _marker: PhantomData,
        }
    }
}

impl<T: Debug + Send + 'static> Block for PrintSink<T> {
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
            println!("[{}] {item:?}", self.name);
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

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}
