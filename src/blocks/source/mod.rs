//! Source blocks: no inputs, one or more outputs.

mod aether_file_source;
mod binary_file_source;
mod csv_file_source;
mod signal_source;
mod stdin_source;
mod vector_source;

pub use aether_file_source::AetherFileSource;
pub use binary_file_source::BinaryFileSource;
pub use csv_file_source::CsvFileSource;
pub use signal_source::SignalSource;
pub use stdin_source::StdinSource;
pub use vector_source::VectorSource;
