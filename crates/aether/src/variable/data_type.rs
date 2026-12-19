use std::fmt;
use std::str::FromStr;

use serde::Serialize;

/// The type of a value: a variable's declared type, and the type of a
/// block param. Variables and params share this one set, so anything a
/// param can hold, a variable can too.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DataType {
    I32,
    F32,
    /// A non-negative integer (a count or size).
    Usize,
    Bool,
    String,
    /// A filesystem path. Held as a string, but a front end can offer a
    /// file picker for it.
    Path,
    /// A list of `f32`s (`[1.0, 2.0]` or `"1.0, 2.0"`).
    F32List,
    /// A list of `i32`s.
    I32List,
}

impl DataType {
    /// Every data type, in display order.
    pub const ALL: [DataType; 8] = [
        DataType::I32,
        DataType::F32,
        DataType::Usize,
        DataType::Bool,
        DataType::String,
        DataType::Path,
        DataType::F32List,
        DataType::I32List,
    ];

    /// The name used for this type in spec files, docs, and error
    /// messages.
    pub const fn name(&self) -> &'static str {
        match self {
            DataType::I32 => "i32",
            DataType::F32 => "f32",
            DataType::Usize => "usize",
            DataType::Bool => "bool",
            DataType::String => "string",
            DataType::Path => "path",
            DataType::F32List => "f32_list",
            DataType::I32List => "i32_list",
        }
    }

    /// Whether a live variable of this type can be shared with
    /// [`Access::Atomic`](super::Access::Atomic): `i32`, `f32`, `usize`,
    /// and `bool`.
    pub const fn has_atomic_form(&self) -> bool {
        matches!(
            self,
            DataType::I32 | DataType::F32 | DataType::Usize | DataType::Bool
        )
    }

    /// Whether the value is a list rather than a single value.
    pub fn is_list(&self) -> bool {
        matches!(self, DataType::F32List | DataType::I32List)
    }

    /// The type a [`Value`](super::Value) of this type is held as: the
    /// same type, except that a `path` is held as a `string`.
    pub const fn representation(&self) -> DataType {
        match self {
            DataType::Path => DataType::String,
            t => *t,
        }
    }

    /// Whether a variable of type `variable` can be referenced (`$name`)
    /// from a param of this type: the same type, or one that always
    /// converts without loss of meaning: an `i32` for a `usize` (checked
    /// to be non-negative), a `string` for a `path`, and an `i32_list`
    /// for an `f32_list`.
    pub fn accepts(&self, variable: DataType) -> bool {
        *self == variable
            || matches!(
                (self, variable),
                (DataType::Usize, DataType::I32)
                    | (DataType::Path, DataType::String)
                    | (DataType::F32List, DataType::I32List)
            )
    }

    /// Checks that `text` is a valid literal of this type. A `$name`
    /// variable reference is not a literal and is not accepted here.
    pub fn validate_literal(&self, text: &str) -> Result<(), String> {
        super::Value::parse(*self, text).map(drop)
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
        DataType::ALL
            .into_iter()
            .find(|t| t.name() == s)
            .ok_or_else(|| {
                let names: Vec<_> = DataType::ALL.iter().map(DataType::name).collect();
                format!(
                    "unknown data type '{s}' (expected one of: {})",
                    names.join(", ")
                )
            })
    }
}
