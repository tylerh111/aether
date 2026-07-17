use std::any::Any;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::marker::PhantomData;
use std::path::Path;

use crate::block::{Block, WorkStatus};
use crate::io::{IoFormatError, WireFormat};
use crate::port::{InputPort, OutputPort};

/// Writes every item it receives to a raw binary file (see
/// [`crate::io::binary`]) as it arrives, with no header.
pub struct BinaryFileSink<T: WireFormat> {
    name: String,
    input: InputPort,
    file: BufWriter<File>,
    buf: Vec<u8>,
    _marker: PhantomData<T>,
}

impl<T: WireFormat> BinaryFileSink<T> {
    /// Creates (or truncates) `path` and prepares to write items to it
    /// as they arrive.
    pub fn new(name: impl Into<String>, path: impl AsRef<Path>) -> Result<Self, IoFormatError> {
        let file = BufWriter::new(File::create(path)?);
        Ok(Self {
            name: name.into(),
            input: InputPort::new::<T>(),
            file,
            buf: vec![0u8; T::SIZE],
            _marker: PhantomData,
        })
    }
}

impl<T: WireFormat> Block for BinaryFileSink<T> {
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
            item.write_bytes(&mut self.buf);
            self.file
                .write_all(&self.buf)
                .unwrap_or_else(|e| panic!("{}: failed to write to file: {e}", self.name));
            popped = true;
        }
        if popped {
            self.file
                .flush()
                .unwrap_or_else(|e| panic!("{}: failed to flush file: {e}", self.name));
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
