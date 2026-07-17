//! The raw binary format: a flat sequence of fixed-width, little-endian
//! records with no header at all. The simplest and most interoperable
//! of aether's formats — any tool that can write little-endian numbers
//! can produce one — but the reader must already know the item type,
//! since nothing in the file records it.

use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::Path;

use super::error::IoFormatError;
use super::wire::WireFormat;

/// Reads `path` in its entirety as a flat sequence of `T`s. Fails if the
/// file's length isn't a whole number of `T::SIZE`-byte records.
pub fn read<T: WireFormat>(path: impl AsRef<Path>) -> Result<Vec<T>, IoFormatError> {
    let path = path.as_ref();
    let mut file = BufReader::new(File::open(path)?);
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    decode_all::<T>(&bytes, path)
}

/// Decodes a flat byte buffer (as read from a raw-binary or, past its
/// header, an aether-native file) into a sequence of `T`s.
pub(super) fn decode_all<T: WireFormat>(
    bytes: &[u8],
    path: &Path,
) -> Result<Vec<T>, IoFormatError> {
    let whole = bytes.len() - (bytes.len() % T::SIZE);
    if whole != bytes.len() {
        return Err(IoFormatError::TruncatedRecord {
            path: path.display().to_string(),
            valid_bytes: whole,
        });
    }
    Ok(bytes.chunks_exact(T::SIZE).map(T::read_bytes).collect())
}

/// Writes `items` to `path` as a flat sequence of fixed-width records,
/// with no header, overwriting any existing file.
pub fn write<T: WireFormat>(path: impl AsRef<Path>, items: &[T]) -> Result<(), IoFormatError> {
    let mut file = BufWriter::new(File::create(path)?);
    let mut buf = vec![0u8; T::SIZE];
    for item in items {
        item.write_bytes(&mut buf);
        file.write_all(&buf)?;
    }
    file.flush()?;
    Ok(())
}
