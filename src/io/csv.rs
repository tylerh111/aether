//! The CSV format (RFC 4180): a single, unnamed `value` column, one item
//! per line — a standard, human-readable, tool-friendly format (opens
//! directly in a spreadsheet or `pandas.read_csv`).

use std::fs::File;
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::Path;

use super::error::IoFormatError;
use super::wire::WireFormat;

/// Reads `path` as a single-column CSV file. A `value` header line (or
/// any first line that doesn't parse as `T`) is skipped automatically.
pub fn read<T: WireFormat>(path: impl AsRef<Path>) -> Result<Vec<T>, IoFormatError> {
    let path = path.as_ref();
    let file = BufReader::new(File::open(path)?);
    let mut items = Vec::new();
    for (i, line) in file.lines().enumerate() {
        let line = line?;
        let field = line.split(',').next().unwrap_or("").trim();
        if field.is_empty() {
            continue;
        }
        match T::read_csv_field(field) {
            Ok(value) => items.push(value),
            Err(message) if i == 0 => {
                // Treat an unparseable first line as a header row.
                let _ = message;
            }
            Err(message) => {
                return Err(IoFormatError::InvalidCsvField {
                    path: path.display().to_string(),
                    line: i + 1,
                    message,
                });
            }
        }
    }
    Ok(items)
}

/// Writes `items` to `path` as a single-column CSV file with a `value`
/// header, overwriting any existing file.
pub fn write<T: WireFormat>(path: impl AsRef<Path>, items: &[T]) -> Result<(), IoFormatError> {
    let mut file = BufWriter::new(File::create(path)?);
    writeln!(file, "value")?;
    let mut field = String::new();
    for item in items {
        field.clear();
        item.write_csv_field(&mut field);
        writeln!(file, "{field}")?;
    }
    file.flush()?;
    Ok(())
}
