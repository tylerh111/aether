use std::any::Any;
use std::path::Path;

use crate::block::{Block, WorkStatus};
use crate::io::{IoFormatError, WireFormat, csv};
use crate::port::{InputPort, OutputPort};

/// Replays every item in a single-column CSV file (see
/// [`crate::io::csv`]), one item per [`Block::work`] call, closing its
/// output once exhausted.
///
/// Mirrors GNU Radio's `blocks.file_source` pointed at a text file, but
/// standardized on CSV instead of a bespoke text layout.
pub struct CsvFileSource<T: WireFormat> {
    name: String,
    items: std::vec::IntoIter<T>,
    output: OutputPort,
}

impl<T: WireFormat> CsvFileSource<T> {
    /// Reads `path` in its entirety as a single-column CSV file to
    /// replay. Fails if the file can't be read or a row doesn't parse
    /// as `T`.
    pub fn new(name: impl Into<String>, path: impl AsRef<Path>) -> Result<Self, IoFormatError> {
        let items = csv::read::<T>(path)?;
        Ok(Self {
            name: name.into(),
            items: items.into_iter(),
            output: OutputPort::new::<T>(),
        })
    }
}

impl<T: WireFormat> Block for CsvFileSource<T> {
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
