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
}
