use std::any::Any;
use std::path::Path;

use crate::block::{Block, WorkStatus};
use crate::io::{IoFormatError, WireFormat, aether_format};
use crate::port::{InputPort, OutputPort};

/// Replays every item in an aether-native format file (see
/// [`crate::io::aether_format`]), one item per [`Block::work`] call,
/// closing its output once exhausted.
///
/// Unlike [`crate::blocks::BinaryFileSource`], the file records its own
/// item type, so opening one written as a different type fails cleanly
/// at construction instead of silently misreading it.
pub struct AetherFileSource<T: WireFormat> {
    name: String,
    items: std::vec::IntoIter<T>,
    output: OutputPort,
}

impl<T: WireFormat> AetherFileSource<T> {
    /// Reads `path` in its entirety as an aether-native format file to
    /// replay. Fails if the file can't be read, its header is invalid,
    /// or its recorded type doesn't match `T`.
    pub fn new(name: impl Into<String>, path: impl AsRef<Path>) -> Result<Self, IoFormatError> {
        let items = aether_format::read::<T>(path)?;
        Ok(Self {
            name: name.into(),
            items: items.into_iter(),
            output: OutputPort::new::<T>(),
        })
    }
}

impl<T: WireFormat> Block for AetherFileSource<T> {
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
