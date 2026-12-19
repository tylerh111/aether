use std::fmt;
use std::path::PathBuf;

use super::DataType;

/// A typed value: a variable's value, or a param's.
///
/// A `path` is held as a [`Value::String`]; every other [`DataType`] has
/// its own variant.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    I32(i32),
    F32(f32),
    Usize(usize),
    Bool(bool),
    String(String),
    F32List(Vec<f32>),
    I32List(Vec<i32>),
}

fn parse_list<T: std::str::FromStr>(text: &str, what: &str) -> Result<Vec<T>, String>
where
    T::Err: fmt::Display,
{
    let text = text.trim();
    let text = text
        .strip_prefix('[')
        .and_then(|t| t.strip_suffix(']'))
        .unwrap_or(text);
    if text.trim().is_empty() {
        return Ok(Vec::new());
    }
    text.split(',')
        .map(|item| {
            let item = item.trim();
            item.parse::<T>()
                .map_err(|e| format!("'{item}' is not a valid {what}: {e}"))
        })
        .collect()
}

impl Value {
    /// Parses `text` as `data_type`. A list is written as comma-separated
    /// items, optionally in brackets: `1.0, 2.0` or `[1.0, 2.0]`.
    pub fn parse(data_type: DataType, text: &str) -> Result<Value, String> {
        let trimmed = text.trim();
        match data_type {
            DataType::I32 => trimmed
                .parse::<i32>()
                .map(Value::I32)
                .map_err(|e| format!("'{text}' is not a valid i32: {e}")),
            DataType::F32 => trimmed
                .parse::<f32>()
                .map(Value::F32)
                .map_err(|e| format!("'{text}' is not a valid f32: {e}")),
            DataType::Usize => trimmed
                .parse::<usize>()
                .map(Value::Usize)
                .map_err(|e| format!("'{text}' is not a valid usize: {e}")),
            DataType::Bool => trimmed
                .parse::<bool>()
                .map(Value::Bool)
                .map_err(|e| format!("'{text}' is not a valid bool: {e}")),
            DataType::String | DataType::Path => Ok(Value::String(text.to_string())),
            DataType::F32List => parse_list(text, "f32").map(Value::F32List),
            DataType::I32List => parse_list(text, "i32").map(Value::I32List),
        }
    }

    /// The type this value is held as (see [`DataType::representation`]:
    /// a path is a `string`).
    pub fn data_type(&self) -> DataType {
        match self {
            Value::I32(_) => DataType::I32,
            Value::F32(_) => DataType::F32,
            Value::Usize(_) => DataType::Usize,
            Value::Bool(_) => DataType::Bool,
            Value::String(_) => DataType::String,
            Value::F32List(_) => DataType::F32List,
            Value::I32List(_) => DataType::I32List,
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

    pub fn as_usize(&self) -> Option<usize> {
        match self {
            Value::Usize(v) => Some(*v),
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

    pub fn as_f32_list(&self) -> Option<&[f32]> {
        match self {
            Value::F32List(v) => Some(v),
            _ => None,
        }
    }

    pub fn as_i32_list(&self) -> Option<&[i32]> {
        match self {
            Value::I32List(v) => Some(v),
            _ => None,
        }
    }

    /// This value as type `to`. Unchanged if it already is one; text is
    /// parsed; and numbers convert where nothing is lost: an `i32` or
    /// `usize` to an `f32`, an `i32` to a `usize` if it isn't negative,
    /// a `usize` to an `i32` if it fits, and an `i32_list` to an
    /// `f32_list`. Anything else is an error.
    pub fn coerce(&self, to: DataType) -> Result<Value, String> {
        let target = to.representation();
        match (self, target) {
            (v, t) if v.data_type() == t => Ok(v.clone()),
            (Value::String(text), _) => Value::parse(to, text),
            (Value::I32(i), DataType::F32) => Ok(Value::F32(*i as f32)),
            (Value::Usize(u), DataType::F32) => Ok(Value::F32(*u as f32)),
            (Value::I32(i), DataType::Usize) => usize::try_from(*i)
                .map(Value::Usize)
                .map_err(|_| format!("expected a usize (a count), not {i}")),
            (Value::Usize(u), DataType::I32) => i32::try_from(*u)
                .map(Value::I32)
                .map_err(|_| format!("{u} is too large for an i32")),
            (Value::I32List(items), DataType::F32List) => {
                Ok(Value::F32List(items.iter().map(|&i| i as f32).collect()))
            }
            (v, _) => Err(format!("expected a {to}, not the {} {v}", v.data_type())),
        }
    }

    /// This value as a `T` (see [`ValueType`]), converted as
    /// [`Value::coerce`] does.
    pub fn get<T: ValueType>(&self) -> Result<T, String> {
        T::from_value(self)
    }

    /// [`Value::coerce`] to an `f32`.
    pub fn to_f32(&self) -> Result<f32, String> {
        self.get()
    }

    /// [`Value::coerce`] to an `i32`.
    pub fn to_i32(&self) -> Result<i32, String> {
        self.get()
    }

    /// [`Value::coerce`] to a `usize`.
    pub fn to_usize(&self) -> Result<usize, String> {
        self.get()
    }

    /// [`Value::coerce`] to a `bool`.
    pub fn to_bool(&self) -> Result<bool, String> {
        self.get()
    }
}

/// The value as spec text: what [`Value::parse`] reads back. Lists are
/// comma-separated.
impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fn list<T>(f: &mut fmt::Formatter<'_>, items: &[T], one: fn(&T) -> String) -> fmt::Result {
            let parts: Vec<String> = items.iter().map(one).collect();
            f.write_str(&parts.join(", "))
        }
        match self {
            Value::I32(v) => write!(f, "{v}"),
            Value::F32(v) => write!(f, "{v:?}"),
            Value::Usize(v) => write!(f, "{v}"),
            Value::Bool(v) => write!(f, "{v}"),
            Value::String(v) => f.write_str(v),
            Value::F32List(items) => list(f, items, |v| format!("{v:?}")),
            Value::I32List(items) => list(f, items, |v| v.to_string()),
        }
    }
}

/// A Rust type that holds one [`DataType`]: the field types a block's
/// params can have.
///
/// `PathBuf` is a `path`; `String` is a `string`. Block authors use this
/// through [`Value::get`] and the `aether-derive` crate.
pub trait ValueType: Sized {
    /// The type this Rust type holds.
    const DATA_TYPE: DataType;

    /// Converts `value` to this type, as [`Value::coerce`] does.
    fn from_value(value: &Value) -> Result<Self, String>;

    /// This value as a [`Value`].
    fn to_value(&self) -> Value;
}

macro_rules! value_type {
    ($t:ty, $data_type:ident, $variant:ident, |$v:ident| $from:expr, |$s:ident| $to:expr) => {
        impl ValueType for $t {
            const DATA_TYPE: DataType = DataType::$data_type;

            fn from_value(value: &Value) -> Result<Self, String> {
                match value.coerce(DataType::$data_type)? {
                    Value::$variant($v) => Ok($from),
                    _ => unreachable!("coerce returns the requested type"),
                }
            }

            fn to_value(&self) -> Value {
                let $s = self;
                $to
            }
        }

        impl From<$t> for Value {
            fn from(v: $t) -> Self {
                v.to_value()
            }
        }
    };
}

value_type!(i32, I32, I32, |v| v, |s| Value::I32(*s));
value_type!(f32, F32, F32, |v| v, |s| Value::F32(*s));
value_type!(usize, Usize, Usize, |v| v, |s| Value::Usize(*s));
value_type!(bool, Bool, Bool, |v| v, |s| Value::Bool(*s));
value_type!(String, String, String, |v| v, |s| Value::String(s.clone()));
value_type!(PathBuf, Path, String, |v| PathBuf::from(v), |s| {
    Value::String(s.to_string_lossy().into_owned())
});
value_type!(Vec<f32>, F32List, F32List, |v| v, |s| Value::F32List(
    s.clone()
));
value_type!(Vec<i32>, I32List, I32List, |v| v, |s| Value::I32List(
    s.clone()
));

impl From<&str> for Value {
    fn from(v: &str) -> Self {
        Value::String(v.to_string())
    }
}
