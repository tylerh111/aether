//! Sink blocks: one or more inputs, no outputs.

mod print_sink;
mod vector_sink;

pub use print_sink::PrintSink;
pub use vector_sink::VectorSink;
