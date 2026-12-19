use std::fmt;

use super::Value;

/// The limits a param or variable may put on its values: a range for
/// numbers (every number, in a list) and a set of choices for strings.
///
/// Params declare theirs on their
/// [`ParamDescriptor`](crate::catalog::ParamDescriptor); variables in a
/// spec with `"at_least"`, `"at_most"`, and `"one_of"`.
///
/// ```
/// use aether::variable::{Limits, Value};
///
/// let limits = Limits::default().at_least(0.0).at_most(1.0);
/// assert!(limits.check(&Value::F32(0.5)).is_ok());
/// assert!(limits.check(&Value::F32(2.0)).is_err());
/// assert_eq!(limits.to_string(), "0 to 1");
/// ```
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Limits {
    pub min: Option<f64>,
    pub max: Option<f64>,
    /// The allowed strings, or empty for any.
    pub choices: Vec<String>,
}

impl Limits {
    pub fn at_least(mut self, min: f64) -> Self {
        self.min = Some(min);
        self
    }

    pub fn at_most(mut self, max: f64) -> Self {
        self.max = Some(max);
        self
    }

    pub fn one_of<S: Into<String>>(mut self, choices: impl IntoIterator<Item = S>) -> Self {
        self.choices = choices.into_iter().map(Into::into).collect();
        self
    }

    /// Whether there are no limits at all.
    pub fn is_empty(&self) -> bool {
        self.min.is_none() && self.max.is_none() && self.choices.is_empty()
    }

    /// Checks `value` against the limits.
    pub fn check(&self, value: &Value) -> Result<(), String> {
        check(self.min, self.max, &self.choices, value)
    }
}

impl fmt::Display for Limits {
    /// The limits as short text, such as `≥ 1` or `one of: a, b`, or
    /// empty if there are none.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&text(self.min, self.max, &self.choices))
    }
}

/// [`Limits::check`], for limits held in other forms.
pub(crate) fn check<S: AsRef<str>>(
    min: Option<f64>,
    max: Option<f64>,
    choices: &[S],
    value: &Value,
) -> Result<(), String> {
    let in_range = |x: f64| -> Result<(), String> {
        if let Some(lo) = min
            && x < lo
        {
            return Err(format!("{x} is less than the minimum, {lo}"));
        }
        if let Some(hi) = max
            && x > hi
        {
            return Err(format!("{x} is more than the maximum, {hi}"));
        }
        Ok(())
    };
    match value {
        Value::I32(v) => in_range(f64::from(*v)),
        Value::F32(v) => in_range(f64::from(*v)),
        Value::Usize(v) => in_range(*v as f64),
        Value::F32List(items) => items.iter().try_for_each(|v| in_range(f64::from(*v))),
        Value::I32List(items) => items.iter().try_for_each(|v| in_range(f64::from(*v))),
        Value::String(s) if !choices.is_empty() && !choices.iter().any(|c| c.as_ref() == s) => {
            Err(format!("'{s}' is not one of: {}", join(choices)))
        }
        Value::Bool(_) | Value::String(_) => Ok(()),
    }
}

/// [`Limits`]'s text, for limits held in other forms.
pub(crate) fn text<S: AsRef<str>>(min: Option<f64>, max: Option<f64>, choices: &[S]) -> String {
    let mut parts = Vec::new();
    match (min, max) {
        (Some(lo), Some(hi)) => parts.push(format!("{lo} to {hi}")),
        (Some(lo), None) => parts.push(format!("≥ {lo}")),
        (None, Some(hi)) => parts.push(format!("≤ {hi}")),
        (None, None) => {}
    }
    if !choices.is_empty() {
        parts.push(format!("one of: {}", join(choices)));
    }
    parts.join("; ")
}

fn join<S: AsRef<str>>(items: &[S]) -> String {
    items
        .iter()
        .map(AsRef::as_ref)
        .collect::<Vec<_>>()
        .join(", ")
}
