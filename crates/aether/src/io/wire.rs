/// A stream item type that the raw-binary, aether-native, and
/// stdin/stdout blocks (see [`crate::io`]) know how to serialize: to a
/// fixed number of bytes (always little-endian), and to/from a single
/// CSV field.
pub trait WireFormat: Sized + Clone + Send + 'static {
    /// Encoded size in bytes.
    const SIZE: usize;
    /// A one-byte tag identifying this type in the aether-native file
    /// format header (see [`crate::io::aether_format`]).
    const TAG: u8;
    /// Human-readable type name, used in error messages.
    const NAME: &'static str;

    /// Encodes `self` into `buf`, which is always exactly [`Self::SIZE`]
    /// bytes long.
    fn write_bytes(&self, buf: &mut [u8]);

    /// Decodes a value from `buf`, which is always exactly
    /// [`Self::SIZE`] bytes long.
    fn read_bytes(buf: &[u8]) -> Self;

    /// Appends `self`'s CSV representation to `buf`.
    fn write_csv_field(&self, buf: &mut String);

    /// Parses a single (already-trimmed) CSV field.
    fn read_csv_field(field: &str) -> Result<Self, String>;
}

impl WireFormat for f32 {
    const SIZE: usize = 4;
    const TAG: u8 = 1;
    const NAME: &'static str = "f32";

    fn write_bytes(&self, buf: &mut [u8]) {
        buf.copy_from_slice(&self.to_le_bytes());
    }

    fn read_bytes(buf: &[u8]) -> Self {
        f32::from_le_bytes(buf.try_into().expect("aether: wrong buffer length for f32"))
    }

    fn write_csv_field(&self, buf: &mut String) {
        buf.push_str(&self.to_string());
    }

    fn read_csv_field(field: &str) -> Result<Self, String> {
        field
            .parse()
            .map_err(|e: std::num::ParseFloatError| e.to_string())
    }
}

impl WireFormat for i32 {
    const SIZE: usize = 4;
    const TAG: u8 = 2;
    const NAME: &'static str = "i32";

    fn write_bytes(&self, buf: &mut [u8]) {
        buf.copy_from_slice(&self.to_le_bytes());
    }

    fn read_bytes(buf: &[u8]) -> Self {
        i32::from_le_bytes(buf.try_into().expect("aether: wrong buffer length for i32"))
    }

    fn write_csv_field(&self, buf: &mut String) {
        buf.push_str(&self.to_string());
    }

    fn read_csv_field(field: &str) -> Result<Self, String> {
        field
            .parse()
            .map_err(|e: std::num::ParseIntError| e.to_string())
    }
}
