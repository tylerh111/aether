//! Sink blocks: one or more inputs, no outputs.

use std::any::Any;
use std::fmt::Debug;
use std::marker::PhantomData;

use crate::block::{Block, WorkStatus};
use crate::port::Port;

/// Collects every item it receives into an in-memory `Vec`.
///
/// Mirrors GNU Radio's `blocks.vector_sink_f`.
pub struct VectorSink<T: 'static> {
    name: String,
    input: Port,
    data: Vec<T>,
}

impl<T: 'static> VectorSink<T> {
    /// Creates an empty sink.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            input: Port::new::<T>(),
            data: Vec::new(),
        }
    }

    /// The items collected so far.
    pub fn data(&self) -> &[T] {
        &self.data
    }
}

impl<T: 'static> Block for VectorSink<T> {
    fn name(&self) -> &str {
        &self.name
    }

    fn num_inputs(&self) -> usize {
        1
    }

    fn num_outputs(&self) -> usize {
        0
    }

    fn input(&self, idx: usize) -> &Port {
        assert_eq!(idx, 0, "{}: only has input port 0", self.name);
        &self.input
    }

    fn output(&self, idx: usize) -> &Port {
        panic!(
            "{}: no output port {idx} (sink blocks have none)",
            self.name
        )
    }

    fn set_input(&mut self, idx: usize, port: Port) {
        assert_eq!(idx, 0, "{}: only has input port 0", self.name);
        self.input = port;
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

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

/// Prints every item it receives to stdout.
///
/// Mirrors GNU Radio's `blocks.message_debug` used as a quick probe on a
/// flowgraph branch.
pub struct PrintSink<T: Debug + 'static> {
    name: String,
    input: Port,
    _marker: PhantomData<T>,
}

impl<T: Debug + 'static> PrintSink<T> {
    /// Creates a sink that prints each item prefixed with its name.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            input: Port::new::<T>(),
            _marker: PhantomData,
        }
    }
}

impl<T: Debug + 'static> Block for PrintSink<T> {
    fn name(&self) -> &str {
        &self.name
    }

    fn num_inputs(&self) -> usize {
        1
    }

    fn num_outputs(&self) -> usize {
        0
    }

    fn input(&self, idx: usize) -> &Port {
        assert_eq!(idx, 0, "{}: only has input port 0", self.name);
        &self.input
    }

    fn output(&self, idx: usize) -> &Port {
        panic!(
            "{}: no output port {idx} (sink blocks have none)",
            self.name
        )
    }

    fn set_input(&mut self, idx: usize, port: Port) {
        assert_eq!(idx, 0, "{}: only has input port 0", self.name);
        self.input = port;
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
