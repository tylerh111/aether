use std::fmt;

/// Everything that can go wrong reading or writing one of aether's file
/// formats (see [`crate::io`]).
#[derive(Debug)]
pub enum IoFormatError {
    /// The underlying file or stream operation failed.
    Io(std::io::Error),
    /// A raw-binary or aether-native file's length wasn't a whole
    /// number of encoded records.
    TruncatedRecord { path: String, valid_bytes: usize },
    /// An aether-native file's magic bytes didn't match.
    BadMagic { path: String },
    /// An aether-native file's format version isn't supported by this
    /// build.
    UnsupportedVersion { path: String, version: u8 },
    /// An aether-native file's type tag doesn't match the type it's
    /// being read as.
    TypeMismatch {
        path: String,
        expected: &'static str,
        found: u8,
    },
    /// A CSV row didn't parse as the expected type.
    InvalidCsvField {
        path: String,
        line: usize,
        message: String,
    },
}

impl fmt::Display for IoFormatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            IoFormatError::Io(e) => write!(f, "{e}"),
            IoFormatError::TruncatedRecord { path, valid_bytes } => write!(
                f,
                "'{path}' is not a whole number of records ({valid_bytes} leading bytes decoded cleanly, then a partial record)"
            ),
            IoFormatError::BadMagic { path } => {
                write!(f, "'{path}' is not an aether-format file (bad magic bytes)")
            }
            IoFormatError::UnsupportedVersion { path, version } => write!(
                f,
                "'{path}' is aether-format version {version}, which this build does not support"
            ),
            IoFormatError::TypeMismatch {
                path,
                expected,
                found,
            } => write!(
                f,
                "'{path}' holds type tag {found}, but is being read as {expected}"
            ),
            IoFormatError::InvalidCsvField {
                path,
                line,
                message,
            } => write!(f, "'{path}' line {line}: {message}"),
        }
    }
}

impl std::error::Error for IoFormatError {}

impl From<std::io::Error> for IoFormatError {
    fn from(e: std::io::Error) -> Self {
        IoFormatError::Io(e)
    }
}
