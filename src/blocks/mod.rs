//! Sample blocks demonstrating the [`crate::Block`] interface: sources,
//! sinks, and transforms.

pub mod sink;
pub mod source;
pub mod transform;

pub use sink::{
    AetherFileSink, BinaryFileSink, CsvFileSink, MessageLog, PrintSink, StdoutSink, VectorSink,
};
pub use source::{
    AetherFileSource, BinaryFileSource, CsvFileSource, SignalSource, StdinSource, TcpLineSource,
    ThreadedSource, VectorSource,
};
pub use transform::{
    Add, BinaryOp, Divide, Map, Max, Min, MovingAverage, Multiply, Scale, Subtract, Threshold,
    VecAdd, VecBinaryOp, VecDivide, VecMax, VecMin, VecMultiply, VecSubtract,
};
