//! [`Params`]: a block's constructor parameters, kept as a generic,
//! ordered name → value map so that adding a param to a block kind
//! never requires touching the schema. Which names a kind accepts, and
//! how each is typed, is described by its
//! [`BlockDescriptor`](crate::catalog::BlockDescriptor) in
//! [`crate::catalog`].

use std::fmt;

use serde::de::{self, Deserializer, MapAccess, SeqAccess, Visitor};
use serde::ser::{SerializeMap, Serializer};
use serde::{Deserialize, Serialize};

use super::schema::VariableOverrideSpec;

/// The key that holds a `scope_ref` block's variable overrides. Unlike
/// every other param, its value is a list of objects rather than text.
pub const VARIABLE_OVERRIDES: &str = "variable_overrides";

/// One param's raw, unparsed value, as written in the spec file.
///
/// Values stay as text until the block is built. Then the param's
/// declared [`ParamKind`](crate::catalog::ParamKind) decides how to
/// parse them, and a scalar written as `"$name"` is resolved against
/// the visible variables.
///
/// A one-element list and a scalar with the same text compare equal:
/// XML can't tell them apart, and every reader treats them the same.
#[derive(Debug, Clone, Eq)]
pub enum ParamValue {
    /// A single value: `"0.5"`, `0.5`, `true`, or `"$gain"`.
    Scalar(String),
    /// An array (`[1, 2, 3]`). In XML this is the same element repeated.
    List(Vec<String>),
}

impl ParamValue {
    /// The scalar text, or `None` for a list.
    pub fn as_scalar(&self) -> Option<&str> {
        match self {
            ParamValue::Scalar(s) => Some(s),
            ParamValue::List(_) => None,
        }
    }

    /// The value as list elements. A scalar is split on commas, so
    /// `"1, 2, 3"` and a single XML element both work as lists.
    pub fn to_list(&self) -> Vec<String> {
        match self {
            ParamValue::List(items) => items.clone(),
            ParamValue::Scalar(s) if s.trim().is_empty() => Vec::new(),
            ParamValue::Scalar(s) => s.split(',').map(|p| p.trim().to_string()).collect(),
        }
    }
}

impl PartialEq for ParamValue {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (ParamValue::Scalar(a), ParamValue::Scalar(b)) => a == b,
            (ParamValue::List(a), ParamValue::List(b)) => a == b,
            (ParamValue::Scalar(s), ParamValue::List(l))
            | (ParamValue::List(l), ParamValue::Scalar(s)) => l.len() == 1 && &l[0] == s,
        }
    }
}

impl fmt::Display for ParamValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ParamValue::Scalar(s) => f.write_str(s),
            ParamValue::List(items) => f.write_str(&items.join(", ")),
        }
    }
}

/// A block's constructor parameters, in the order they were written.
///
/// Every key except [`VARIABLE_OVERRIDES`] holds a [`ParamValue`].
/// `variable_overrides` configures a `scope_ref` block (see the
/// [`crate::spec`] module docs).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Params {
    values: Vec<(String, ParamValue)>,
    pub variable_overrides: Vec<VariableOverrideSpec>,
}

impl Params {
    /// An empty param set.
    pub fn new() -> Self {
        Self::default()
    }

    /// The value of param `name`, if set.
    pub fn get(&self, name: &str) -> Option<&ParamValue> {
        self.values.iter().find(|(k, _)| k == name).map(|(_, v)| v)
    }

    /// The scalar text of param `name`, if it is set to a scalar.
    pub fn scalar(&self, name: &str) -> Option<&str> {
        self.get(name).and_then(ParamValue::as_scalar)
    }

    /// Sets param `name`, replacing any existing value but keeping its
    /// position. A new name is appended.
    pub fn set(&mut self, name: impl Into<String>, value: ParamValue) {
        let name = name.into();
        match self.values.iter_mut().find(|(k, _)| *k == name) {
            Some((_, v)) => *v = value,
            None => self.values.push((name, value)),
        }
    }

    /// Builder-style [`Params::set`] with a scalar value.
    pub fn with(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.set(name, ParamValue::Scalar(value.into()));
        self
    }

    /// Removes param `name`, returning its old value.
    pub fn remove(&mut self, name: &str) -> Option<ParamValue> {
        let idx = self.values.iter().position(|(k, _)| k == name)?;
        Some(self.values.remove(idx).1)
    }

    /// Every param name and value, in order (not including
    /// `variable_overrides`).
    pub fn iter(&self) -> impl Iterator<Item = (&str, &ParamValue)> {
        self.values.iter().map(|(k, v)| (k.as_str(), v))
    }

    /// Whether there are no params and no overrides.
    pub fn is_empty(&self) -> bool {
        self.values.is_empty() && self.variable_overrides.is_empty()
    }

    fn push_repeated(&mut self, name: String, value: ParamValue) {
        // XML writes a list as the same element repeated, which arrives
        // here as the same key several times: merge them into one list.
        match self.values.iter_mut().find(|(k, _)| *k == name) {
            Some((_, existing)) => {
                let mut items = existing.to_list_raw();
                items.extend(value.to_list_raw());
                *existing = ParamValue::List(items);
            }
            None => self.values.push((name, value)),
        }
    }
}

impl ParamValue {
    /// Like [`ParamValue::to_list`], but without comma splitting, for
    /// merging repeated XML elements.
    fn to_list_raw(&self) -> Vec<String> {
        match self {
            ParamValue::List(items) => items.clone(),
            ParamValue::Scalar(s) => vec![s.clone()],
        }
    }
}

// --- Deserialization -------------------------------------------------

/// quick-xml presents an element's text as a one-entry map keyed
/// `$text` (or `$value`) when asked for "any" value. Unwrap it.
fn xml_text<'de, A: MapAccess<'de>>(mut map: A) -> Result<String, A::Error> {
    let mut text = String::new();
    while let Some(key) = map.next_key::<String>()? {
        if key == "$text" || key == "$value" {
            let ScalarText(t) = map.next_value()?;
            text = t;
        } else {
            return Err(de::Error::custom(format!(
                "unexpected nested field '{key}' in a param value"
            )));
        }
    }
    Ok(text)
}

/// A float as text that reads back as the same text: `1.0` stays
/// `"1.0"` rather than becoming `"1"`.
fn float_text(v: f64) -> String {
    format!("{v:?}")
}

/// Accepts any scalar the three formats can produce and keeps it as
/// text, so `0.5` and `"0.5"` load identically.
pub(super) struct ScalarText(pub(super) String);

impl<'de> Deserialize<'de> for ScalarText {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = ScalarText;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a string, number, or boolean")
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<ScalarText, E> {
                Ok(ScalarText(v.to_string()))
            }
            fn visit_string<E: de::Error>(self, v: String) -> Result<ScalarText, E> {
                Ok(ScalarText(v))
            }
            fn visit_bool<E: de::Error>(self, v: bool) -> Result<ScalarText, E> {
                Ok(ScalarText(v.to_string()))
            }
            fn visit_i64<E: de::Error>(self, v: i64) -> Result<ScalarText, E> {
                Ok(ScalarText(v.to_string()))
            }
            fn visit_u64<E: de::Error>(self, v: u64) -> Result<ScalarText, E> {
                Ok(ScalarText(v.to_string()))
            }
            fn visit_f64<E: de::Error>(self, v: f64) -> Result<ScalarText, E> {
                Ok(ScalarText(float_text(v)))
            }
            fn visit_unit<E: de::Error>(self) -> Result<ScalarText, E> {
                Ok(ScalarText(String::new()))
            }
            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<ScalarText, A::Error> {
                xml_text(map).map(ScalarText)
            }
        }
        d.deserialize_any(V)
    }
}

impl<'de> Deserialize<'de> for ParamValue {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = ParamValue;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a scalar param value or a list of them")
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<ParamValue, E> {
                Ok(ParamValue::Scalar(v.to_string()))
            }
            fn visit_string<E: de::Error>(self, v: String) -> Result<ParamValue, E> {
                Ok(ParamValue::Scalar(v))
            }
            fn visit_bool<E: de::Error>(self, v: bool) -> Result<ParamValue, E> {
                Ok(ParamValue::Scalar(v.to_string()))
            }
            fn visit_i64<E: de::Error>(self, v: i64) -> Result<ParamValue, E> {
                Ok(ParamValue::Scalar(v.to_string()))
            }
            fn visit_u64<E: de::Error>(self, v: u64) -> Result<ParamValue, E> {
                Ok(ParamValue::Scalar(v.to_string()))
            }
            fn visit_f64<E: de::Error>(self, v: f64) -> Result<ParamValue, E> {
                Ok(ParamValue::Scalar(float_text(v)))
            }
            fn visit_unit<E: de::Error>(self) -> Result<ParamValue, E> {
                Ok(ParamValue::Scalar(String::new()))
            }
            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<ParamValue, A::Error> {
                xml_text(map).map(ParamValue::Scalar)
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<ParamValue, A::Error> {
                let mut items = Vec::new();
                while let Some(ScalarText(item)) = seq.next_element()? {
                    items.push(item);
                }
                Ok(ParamValue::List(items))
            }
        }
        d.deserialize_any(V)
    }
}

/// `variable_overrides` as written: an array in JSON/TOML, or one
/// element per override (repeated) in XML.
struct Overrides(Vec<VariableOverrideSpec>);

impl<'de> Deserialize<'de> for Overrides {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Overrides;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a variable override or a list of them")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Overrides, A::Error> {
                let mut items = Vec::new();
                while let Some(item) = seq.next_element()? {
                    items.push(item);
                }
                Ok(Overrides(items))
            }
            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Overrides, A::Error> {
                let one =
                    VariableOverrideSpec::deserialize(de::value::MapAccessDeserializer::new(map))?;
                Ok(Overrides(vec![one]))
            }
        }
        d.deserialize_any(V)
    }
}

impl<'de> Deserialize<'de> for Params {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Params;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a map of block params")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Params, A::Error> {
                let mut params = Params::default();
                while let Some(key) = map.next_key::<String>()? {
                    if key == VARIABLE_OVERRIDES {
                        let Overrides(items) = map.next_value()?;
                        params.variable_overrides.extend(items);
                    } else {
                        let value: ParamValue = map.next_value()?;
                        params.push_repeated(key, value);
                    }
                }
                Ok(params)
            }
            // `<params/>` in XML, or an empty string.
            fn visit_unit<E: de::Error>(self) -> Result<Params, E> {
                Ok(Params::default())
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<Params, E> {
                if v.trim().is_empty() {
                    Ok(Params::default())
                } else {
                    Err(E::invalid_type(de::Unexpected::Str(v), &self))
                }
            }
        }
        d.deserialize_map(V)
    }
}

// --- Serialization ---------------------------------------------------

thread_local! {
    /// Set while writing XML, which has no number type: list items are
    /// then written as their exact text (quick-xml would print `1.0` as
    /// `1`).
    static LISTS_AS_TEXT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Runs `f` with list items written as plain text. See [`LISTS_AS_TEXT`].
pub(super) fn with_lists_as_text<R>(f: impl FnOnce() -> R) -> R {
    LISTS_AS_TEXT.with(|flag| {
        let old = flag.replace(true);
        let out = f();
        flag.set(old);
        out
    })
}

/// One list element. A number is written as a number when that reads
/// back as the same text (so `[1.0, 2.5]` saves as numbers, not
/// strings), and as a string otherwise.
struct ListItem<'a>(&'a str);

impl Serialize for ListItem<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let text = self.0;
        if LISTS_AS_TEXT.with(std::cell::Cell::get) {
            return s.serialize_str(text);
        }
        if let Ok(i) = text.parse::<i64>()
            && i.to_string() == text
        {
            s.serialize_i64(i)
        } else if let Ok(f) = text.parse::<f64>()
            && f.is_finite()
            && float_text(f) == text
        {
            s.serialize_f64(f)
        } else {
            s.serialize_str(text)
        }
    }
}

struct ListItems<'a>(&'a [String]);

impl Serialize for ListItems<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_seq(self.0.iter().map(|item| ListItem(item)))
    }
}

impl Serialize for Params {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let overrides = usize::from(!self.variable_overrides.is_empty());
        let mut map = s.serialize_map(Some(self.values.len() + overrides))?;
        for (key, value) in &self.values {
            match value {
                ParamValue::Scalar(text) => map.serialize_entry(key, text)?,
                ParamValue::List(items) => map.serialize_entry(key, &ListItems(items))?,
            }
        }
        if overrides == 1 {
            map.serialize_entry(VARIABLE_OVERRIDES, &self.variable_overrides)?;
        }
        map.end()
    }
}
