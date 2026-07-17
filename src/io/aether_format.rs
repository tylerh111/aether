//! Aether's own self-describing binary format: a 6-byte header —
//! 4-byte magic (`b"AETH"`), a 1-byte format version, and a 1-byte
//! [`WireFormat::TAG`] — followed by the same flat, fixed-width,
//! little-endian records as [`crate::io::binary`]. Unlike the raw binary
//! format, a reader can check that the file actually holds the type
//! it's being read as instead of silently misinterpreting it.

use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::Path;

use super::error::IoFormatError;
use super::wire::WireFormat;

/// The fixed 4-byte magic every aether-native file starts with.
pub const MAGIC: [u8; 4] = *b"AETH";

/// The format version this build reads and writes.
pub const VERSION: u8 = 1;

const HEADER_LEN: usize = 6;

/// Reads `path` as an aether-native format file, checking its magic,
/// version, and type tag against `T` before decoding the records that
/// follow the header.
pub fn read<T: WireFormat>(path: impl AsRef<Path>) -> Result<Vec<T>, IoFormatError> {
    let path = path.as_ref();
    let mut file = BufReader::new(File::open(path)?);
    let mut header = [0u8; HEADER_LEN];
    file.read_exact(&mut header)?;

    if header[0..4] != MAGIC {
        return Err(IoFormatError::BadMagic {
            path: path.display().to_string(),
        });
    }
    let version = header[4];
    if version != VERSION {
        return Err(IoFormatError::UnsupportedVersion {
            path: path.display().to_string(),
            version,
        });
    }
    let tag = header[5];
    if tag != T::TAG {
        return Err(IoFormatError::TypeMismatch {
            path: path.display().to_string(),
            expected: T::NAME,
            found: tag,
        });
    }

    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    super::binary::decode_all::<T>(&bytes, path)
}

/// Writes `items` to `path` as an aether-native format file (header
/// plus records), overwriting any existing file.
pub fn write<T: WireFormat>(path: impl AsRef<Path>, items: &[T]) -> Result<(), IoFormatError> {
    let mut file = BufWriter::new(File::create(path)?);
    file.write_all(&MAGIC)?;
    file.write_all(&[VERSION, T::TAG])?;
    let mut buf = vec![0u8; T::SIZE];
    for item in items {
        item.write_bytes(&mut buf);
        file.write_all(&buf)?;
    }
    file.flush()?;
    Ok(())
}
