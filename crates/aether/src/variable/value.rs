use std::fmt;

use super::DataType;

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

    /// This value as type `to`: unchanged if it already is one, an `i32`
    /// widened to an `f32`, or text parsed as `to`. Anything else is an
    /// error.
    pub fn coerce(&self, to: DataType) -> Result<Value, String> {
        match (self, to) {
            (v, t) if v.data_type() == t => Ok(v.clone()),
            (Value::I32(i), DataType::F32) => Ok(Value::F32(*i as f32)),
            (Value::String(text), t) => Value::parse(t, text.trim()),
            (v, t) => Err(format!("expected a {t}, not the {} {v}", v.data_type())),
        }
    }

    /// [`Value::coerce`] to an `f32`.
    pub fn to_f32(&self) -> Result<f32, String> {
        self.coerce(DataType::F32)
            .map(|v| v.as_f32().expect("coerced"))
    }

    /// [`Value::coerce`] to an `i32`.
    pub fn to_i32(&self) -> Result<i32, String> {
        self.coerce(DataType::I32)
            .map(|v| v.as_i32().expect("coerced"))
    }

    /// [`Value::coerce`] to a non-negative `i32`, as a `usize`.
    pub fn to_usize(&self) -> Result<usize, String> {
        let i = self.to_i32()?;
        usize::try_from(i).map_err(|_| format!("expected a count, not {i}"))
    }

    /// [`Value::coerce`] to a `bool`.
    pub fn to_bool(&self) -> Result<bool, String> {
        self.coerce(DataType::Bool)
            .map(|v| v.as_bool().expect("coerced"))
    }
}

/// The value as spec text: what [`Value::parse`] reads back.
impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::I32(v) => write!(f, "{v}"),
            Value::F32(v) => write!(f, "{v:?}"),
            Value::Bool(v) => write!(f, "{v}"),
            Value::String(v) => f.write_str(v),
        }
    }
}

impl From<i32> for Value {
    fn from(v: i32) -> Self {
        Value::I32(v)
    }
}

impl From<f32> for Value {
    fn from(v: f32) -> Self {
        Value::F32(v)
    }
}

impl From<bool> for Value {
    fn from(v: bool) -> Self {
        Value::Bool(v)
    }
}

impl From<&str> for Value {
    fn from(v: &str) -> Self {
        Value::String(v.to_string())
    }
}

impl From<String> for Value {
    fn from(v: String) -> Self {
        Value::String(v)
    }
}
