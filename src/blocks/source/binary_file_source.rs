use std::any::Any;
use std::path::Path;

use crate::block::{Block, WorkStatus};
use crate::io::{IoFormatError, WireFormat, binary};
use crate::port::{InputPort, OutputPort};

/// Replays every item in a raw binary file (see [`crate::io::binary`]),
/// one item per [`Block::work`] call, closing its output once
/// exhausted.
///
/// The file has no header, so `T` must match however it was written —
/// nothing checks this; getting it wrong silently produces garbage.
pub struct BinaryFileSource<T: WireFormat> {
    name: String,
    items: std::vec::IntoIter<T>,
    output: OutputPort,
}

impl<T: WireFormat> BinaryFileSource<T> {
    /// Reads `path` in its entirety as a flat sequence of `T`s to
    /// replay. Fails if the file can't be read or its length isn't a
    /// whole number of `T::SIZE`-byte records.
    pub fn new(name: impl Into<String>, path: impl AsRef<Path>) -> Result<Self, IoFormatError> {
        let items = binary::read::<T>(path)?;
        Ok(Self {
            name: name.into(),
            items: items.into_iter(),
            output: OutputPort::new::<T>(),
        })
    }
}

impl<T: WireFormat> Block for BinaryFileSource<T> {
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
