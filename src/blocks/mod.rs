//! Sample blocks demonstrating the [`crate::Block`] interface: sources,
//! sinks, and transforms.

pub mod sink;
pub mod source;
pub mod transform;

pub use sink::{AetherFileSink, BinaryFileSink, CsvFileSink, PrintSink, StdoutSink, VectorSink};
pub use source::{
    AetherFileSource, BinaryFileSource, CsvFileSource, SignalSource, StdinSource, VectorSource,
};
pub use transform::{Add, Map, MovingAverage, Scale};
