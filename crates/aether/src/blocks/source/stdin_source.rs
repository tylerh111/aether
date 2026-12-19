use std::any::Any;
use std::io::{ErrorKind, Read, Stdin};
use std::marker::PhantomData;

use crate::block::{Block, WorkStatus};
use crate::io::WireFormat;
use crate::port::{InputPort, OutputPort};

/// Reads fixed-width binary-encoded items — the same encoding as
/// [`crate::io::binary`] — from the process's standard input, one
/// [`WireFormat::SIZE`]-byte chunk per [`Block::work`] call, until EOF.
///
/// Pairs naturally with [`crate::blocks::StdoutSink`] running in another
/// process over a shell pipe.
pub struct StdinSource<T: WireFormat> {
    name: String,
    stdin: Stdin,
    output: OutputPort,
    _marker: PhantomData<T>,
}

impl<T: WireFormat> StdinSource<T> {
    /// Creates a source that reads from the process's standard input.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            stdin: std::io::stdin(),
            output: OutputPort::new::<T>(),
            _marker: PhantomData,
        }
    }
}

impl<T: WireFormat> Block for StdinSource<T> {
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
        let mut buf = vec![0u8; T::SIZE];
        match self.stdin.lock().read_exact(&mut buf) {
            Ok(()) => {
                self.output.push(T::read_bytes(&buf));
                WorkStatus::Ok
            }
            Err(e) if e.kind() == ErrorKind::UnexpectedEof => {
                self.output.close();
                WorkStatus::Done
            }
            Err(e) => panic!("{}: failed to read from stdin: {e}", self.name),
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}
