//! Named, typed values that block parameters can reference instead of
//! embedding a literal — the same role GNU Radio's flowgraph variables
//! play.
//!
//! A [`Variable`] always carries an explicit [`DataType`] from a small,
//! fixed set of primitives; there is no type inference. See
//! [`crate::spec`] for how variables are declared in a spec file and
//! referenced from a block's params with `$name`.

use std::fmt;
use std::str::FromStr;

/// The primitive data types a [`Variable`] may hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataType {
    I32,
    F32,
    Bool,
    String,
}

impl DataType {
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

/// A typed primitive value, produced by parsing a variable's textual
/// spec value according to its declared [`DataType`].
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    I32(i32),
    F32(f32),
    Bool(bool),
    String(String),
}

impl Value {
    /// Parses `text` as `data_type`.
    pub fn parse(data_type: DataType, text: &str) -> Result<Value, String> {
        match data_type {
            DataType::I32 => text
                .parse::<i32>()
                .map(Value::I32)
                .map_err(|e| format!("'{text}' is not a valid i32: {e}")),
            DataType::F32 => text
                .parse::<f32>()
                .map(Value::F32)
                .map_err(|e| format!("'{text}' is not a valid f32: {e}")),
            DataType::Bool => text
                .parse::<bool>()
                .map(Value::Bool)
                .map_err(|e| format!("'{text}' is not a valid bool: {e}")),
            DataType::String => Ok(Value::String(text.to_string())),
        }
    }

    /// The [`DataType`] this value was constructed with.
    pub fn data_type(&self) -> DataType {
        match self {
            Value::I32(_) => DataType::I32,
            Value::F32(_) => DataType::F32,
            Value::Bool(_) => DataType::Bool,
            Value::String(_) => DataType::String,
        }
    }

    pub fn as_i32(&self) -> Option<i32> {
        match self {
            Value::I32(v) => Some(*v),
            _ => None,
        }
    }

    pub fn as_f32(&self) -> Option<f32> {
        match self {
            Value::F32(v) => Some(*v),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(v) => Some(*v),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(v) => Some(v),
            _ => None,
        }
    }
}

/// A named, typed value declared in a flowgraph spec that block
/// parameters can reference by name (`$id`) instead of embedding a
/// literal.
#[derive(Debug, Clone, PartialEq)]
pub struct Variable {
    pub id: String,
    pub value: Value,
}
