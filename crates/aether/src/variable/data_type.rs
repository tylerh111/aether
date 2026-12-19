use std::fmt;
use std::str::FromStr;

/// The primitive data types a [`super::Variable`] may hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataType {
    I32,
    F32,
    Bool,
    String,
}

impl DataType {
    /// Every data type, in display order.
    pub const ALL: [DataType; 4] = [
        DataType::I32,
        DataType::F32,
        DataType::Bool,
        DataType::String,
    ];

    /// The name used for this type in spec files and error messages.
    pub fn name(&self) -> &'static str {
        match self {
            DataType::I32 => "i32",
            DataType::F32 => "f32",
            DataType::Bool => "bool",
            DataType::String => "string",
        }
    }
}

impl fmt::Display for DataType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl FromStr for DataType {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "i32" => Ok(DataType::I32),
            "f32" => Ok(DataType::F32),
            "bool" => Ok(DataType::Bool),
            "string" => Ok(DataType::String),
            other => Err(format!(
                "unknown data type '{other}' (expected one of: i32, f32, bool, string)"
            )),
        }
    }
}
