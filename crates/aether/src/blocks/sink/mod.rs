//! Sink blocks: one or more inputs, no outputs.

mod aether_file_sink;
mod binary_file_sink;
mod csv_file_sink;
mod message_log;
mod param_setter;
mod print_sink;
mod stdout_sink;
mod vector_sink;

pub use aether_file_sink::AetherFileSink;
pub use binary_file_sink::BinaryFileSink;
pub use csv_file_sink::CsvFileSink;
pub use message_log::MessageLog;
pub use param_setter::{ParamSetter, SetterTarget};
pub use print_sink::PrintSink;
pub use stdout_sink::StdoutSink;
pub use vector_sink::VectorSink;
