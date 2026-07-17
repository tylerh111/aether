//! Sample blocks demonstrating the [`crate::Block`] interface: sources,
//! sinks, and transforms.

pub mod sink;
pub mod source;
pub mod transform;

pub use sink::{PrintSink, VectorSink};
pub use source::{SignalSource, VectorSource};
pub use transform::{Add, Map, MovingAverage, Scale};
