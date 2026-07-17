use std::any::Any;
use std::io::{Stdout, Write};
use std::marker::PhantomData;

use crate::block::{Block, WorkStatus};
use crate::io::WireFormat;
use crate::port::{InputPort, OutputPort};

/// Writes fixed-width binary-encoded items — the same encoding as
/// [`crate::io::binary`] — to the process's standard output as they
/// arrive.
///
/// Pairs naturally with [`crate::blocks::StdinSource`] running in
/// another process over a shell pipe.
pub struct StdoutSink<T: WireFormat> {
    name: String,
    input: InputPort,
    stdout: Stdout,
    buf: Vec<u8>,
    _marker: PhantomData<T>,
}

impl<T: WireFormat> StdoutSink<T> {
    /// Creates a sink that writes to the process's standard output.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            input: InputPort::new::<T>(),
            stdout: std::io::stdout(),
            buf: vec![0u8; T::SIZE],
            _marker: PhantomData,
        }
    }
}

impl<T: WireFormat> Block for StdoutSink<T> {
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
        let mut handle = self.stdout.lock();
        while let Some(item) = self.input.pop::<T>() {
            item.write_bytes(&mut self.buf);
            handle
                .write_all(&self.buf)
                .unwrap_or_else(|e| panic!("{}: failed to write to stdout: {e}", self.name));
            popped = true;
        }
        if popped {
            handle
                .flush()
                .unwrap_or_else(|e| panic!("{}: failed to flush stdout: {e}", self.name));
        }
        drop(handle);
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
