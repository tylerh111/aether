//! Reading and writing aether's stream item types to files and standard
//! I/O, in three formats:
//!
//! - [`Format::Binary`] (see [`binary`]) — a flat sequence of
//!   fixed-width, little-endian records with no header at all. The
//!   simplest and most interoperable format, but the reader must
//!   already know the item type.
//! - [`Format::Csv`] (see [`csv`]) — a standard, single-column CSV
//!   file, human-readable and opens directly in a spreadsheet or
//!   `pandas.read_csv`.
//! - [`Format::Aether`] (see [`aether_format`]) — aether's own
//!   self-describing format: the same flat records as
//!   [`Format::Binary`], preceded by a small header that records the
//!   item type, so a reader can check it instead of guessing.
//!
//! [`crate::blocks::StdinSource`] / [`crate::blocks::StdoutSink`] read
//! and write the same encoding as [`Format::Binary`], just streamed
//! over standard I/O instead of a file, for piping between processes.
//! [`crate::blocks::BinaryFileSource`] / [`crate::blocks::BinaryFileSink`],
//! [`crate::blocks::CsvFileSource`] / [`crate::blocks::CsvFileSink`], and
//! [`crate::blocks::AetherFileSource`] / [`crate::blocks::AetherFileSink`]
//! are the corresponding file-backed blocks.
//!
//! Every item type usable with these needs to implement [`WireFormat`];
//! `i32` and `f32` already do. [`convert`] (and its named
//! [`binary_to_csv`] / [`csv_to_binary`] / [`csv_to_aether`] /
//! [`aether_to_csv`] shorthands) converts a whole file from one format
//! to another.

mod error;
mod wire;

pub mod aether_format;
pub mod binary;
pub mod csv;

pub use error::IoFormatError;
pub use wire::WireFormat;

use std::path::Path;

/// The three file formats aether reads and writes. See the [module
/// docs](self) for what each looks like.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Binary,
    Csv,
    Aether,
}

fn read<T: WireFormat>(format: Format, path: impl AsRef<Path>) -> Result<Vec<T>, IoFormatError> {
    match format {
        Format::Binary => binary::read(path),
        Format::Csv => csv::read(path),
        Format::Aether => aether_format::read(path),
    }
}

fn write<T: WireFormat>(
    format: Format,
    path: impl AsRef<Path>,
    items: &[T],
) -> Result<(), IoFormatError> {
    match format {
        Format::Binary => binary::write(path, items),
        Format::Csv => csv::write(path, items),
        Format::Aether => aether_format::write(path, items),
    }
}

/// Converts `from_path` (in `from_format`) to `to_path` (in
/// `to_format`), decoding it as a sequence of `T`s and re-encoding it.
///
/// `T` must match the item type actually stored in `from_path`. For
/// [`Format::Aether`] this is checked (a mismatch fails cleanly); for
/// [`Format::Binary`] and [`Format::Csv`], which don't record a type,
/// getting `T` wrong will succeed but produce garbled output.
pub fn convert<T: WireFormat>(
    from_format: Format,
    from_path: impl AsRef<Path>,
    to_format: Format,
    to_path: impl AsRef<Path>,
) -> Result<(), IoFormatError> {
    let items = read::<T>(from_format, from_path)?;
    write::<T>(to_format, to_path, &items)
}

/// Shorthand for [`convert`]`::<T>(`[`Format::Binary`]`, from, `[`Format::Csv`]`, to)`.
pub fn binary_to_csv<T: WireFormat>(
    from: impl AsRef<Path>,
    to: impl AsRef<Path>,
) -> Result<(), IoFormatError> {
    convert::<T>(Format::Binary, from, Format::Csv, to)
}

/// Shorthand for [`convert`]`::<T>(`[`Format::Csv`]`, from, `[`Format::Binary`]`, to)`.
pub fn csv_to_binary<T: WireFormat>(
    from: impl AsRef<Path>,
    to: impl AsRef<Path>,
) -> Result<(), IoFormatError> {
    convert::<T>(Format::Csv, from, Format::Binary, to)
}

/// Shorthand for [`convert`]`::<T>(`[`Format::Csv`]`, from, `[`Format::Aether`]`, to)`.
pub fn csv_to_aether<T: WireFormat>(
    from: impl AsRef<Path>,
    to: impl AsRef<Path>,
) -> Result<(), IoFormatError> {
    convert::<T>(Format::Csv, from, Format::Aether, to)
}

/// Shorthand for [`convert`]`::<T>(`[`Format::Aether`]`, from, `[`Format::Csv`]`, to)`.
pub fn aether_to_csv<T: WireFormat>(
    from: impl AsRef<Path>,
    to: impl AsRef<Path>,
) -> Result<(), IoFormatError> {
    convert::<T>(Format::Aether, from, Format::Csv, to)
}
