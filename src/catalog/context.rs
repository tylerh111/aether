//! [`BuildContext`]: what a block kind's build function reads its params
//! from.

use crate::spec::{LoadError, ParamValue, Params};
use crate::variable::Value;

use super::{BlockDescriptor, ParamDescriptor, ParamKind};

/// Hands a [`BlockDescriptor`]'s build function its block name and
/// typed param values.
///
/// Every getter checks the param against the descriptor: asking for a
/// param the descriptor doesn't declare, or with the wrong kind, is an
/// error. The catalog's tests build every kind this way, so a
/// descriptor that is out of step with its build function fails the
/// test suite instead of misleading a front end.
pub struct BuildContext<'a> {
    name: &'a str,
    full_id: &'a str,
    descriptor: &'a BlockDescriptor,
    params: &'a Params,
    lookup: &'a dyn Fn(&str) -> Option<Value>,
    message_capacity: Option<usize>,
}

impl<'a> BuildContext<'a> {
    /// `name` is the block's own runtime name (its spec `id`), and
    /// `full_id` its dotted path, used in error messages. `lookup`
    /// resolves `$name` variable references.
    pub fn new(
        name: &'a str,
        full_id: &'a str,
        descriptor: &'a BlockDescriptor,
        params: &'a Params,
        lookup: &'a dyn Fn(&str) -> Option<Value>,
        message_capacity: Option<usize>,
    ) -> Self {
        Self {
            name,
            full_id,
            descriptor,
            params,
            lookup,
            message_capacity,
        }
    }

    /// The block's runtime name.
    pub fn name(&self) -> String {
        self.name.to_string()
    }

    /// The block's dotted path within the spec.
    pub fn full_id(&self) -> &str {
        self.full_id
    }

    /// The inbox cap from `settings.message_buffer`, if one applies.
    pub fn message_capacity(&self) -> Option<usize> {
        self.message_capacity
    }

    pub fn f32(&self, name: &'static str) -> Result<f32, LoadError> {
        self.scalar(name, ParamKind::F32, parse_f32, Value::as_f32)
    }

    pub fn i32(&self, name: &'static str) -> Result<i32, LoadError> {
        self.scalar(name, ParamKind::I32, parse_i32, Value::as_i32)
    }

    pub fn usize(&self, name: &'static str) -> Result<usize, LoadError> {
        self.scalar(name, ParamKind::Usize, parse_usize, |v| match v.as_i32() {
            Some(i) if i >= 0 => Some(i as usize),
            _ => None,
        })
    }

    pub fn bool(&self, name: &'static str) -> Result<bool, LoadError> {
        self.scalar(name, ParamKind::Bool, parse_bool, Value::as_bool)
    }

    pub fn string(&self, name: &'static str) -> Result<String, LoadError> {
        self.scalar(
            name,
            ParamKind::String,
            |text| Ok(text.to_string()),
            |v| v.as_str().map(str::to_string),
        )
    }

    pub fn path(&self, name: &'static str) -> Result<String, LoadError> {
        self.scalar(
            name,
            ParamKind::Path,
            |text| Ok(text.to_string()),
            |v| v.as_str().map(str::to_string),
        )
    }

    pub fn f32_list(&self, name: &'static str) -> Result<Vec<f32>, LoadError> {
        self.list(name, ParamKind::F32List, parse_f32)
    }

    pub fn i32_list(&self, name: &'static str) -> Result<Vec<i32>, LoadError> {
        self.list(name, ParamKind::I32List, parse_i32)
    }

    fn declared(&self, name: &'static str, kind: ParamKind) -> Result<&ParamDescriptor, LoadError> {
        let param = self.descriptor.param_named(name).ok_or_else(|| {
            self.invalid(
                name,
                format!(
                    "block kind '{}' reads param '{name}', which its catalog entry doesn't declare",
                    self.descriptor.kind()
                ),
            )
        })?;
        if param.kind() != kind {
            return Err(self.invalid(
                name,
                format!(
                    "block kind '{}' reads param '{name}' as {}, but its catalog entry declares {}",
                    self.descriptor.kind(),
                    kind.name(),
                    param.kind().name()
                ),
            ));
        }
        Ok(param)
    }

    /// The param's raw value, or its default if it is optional and left
    /// out.
    fn raw(&self, param: &ParamDescriptor) -> Result<ParamValue, LoadError> {
        match self.params.get(param.name()) {
            Some(value) => Ok(value.clone()),
            None if !param.is_required() => Ok(ParamValue::Scalar(param.default().to_string())),
            None => Err(LoadError::MissingParam {
                id: self.full_id.to_string(),
                param: param.name(),
            }),
        }
    }

    fn scalar<T>(
        &self,
        name: &'static str,
        kind: ParamKind,
        parse: impl Fn(&str) -> Result<T, String>,
        narrow: impl Fn(&Value) -> Option<T>,
    ) -> Result<T, LoadError> {
        let param = self.declared(name, kind)?;
        let raw = self.raw(param)?;
        let text = raw
            .as_scalar()
            .ok_or_else(|| self.invalid(name, "expected a single value, not a list".to_string()))?;

        if let Some(var) = text.strip_prefix('$') {
            let value = (self.lookup)(var).ok_or_else(|| LoadError::UnknownVariable {
                id: self.full_id.to_string(),
                param: name,
                name: var.to_string(),
            })?;
            let expected = kind
                .variable_type()
                .expect("scalar kinds have a variable type");
            narrow(&value).ok_or_else(|| LoadError::VariableTypeMismatch {
                id: self.full_id.to_string(),
                param: name,
                name: var.to_string(),
                expected: if kind == ParamKind::Usize {
                    "usize"
                } else {
                    expected.name()
                },
                found: value.data_type().name(),
            })
        } else {
            parse(text).map_err(|message| self.invalid(name, message))
        }
    }

    fn list<T>(
        &self,
        name: &'static str,
        kind: ParamKind,
        parse: impl Fn(&str) -> Result<T, String>,
    ) -> Result<Vec<T>, LoadError> {
        let param = self.declared(name, kind)?;
        self.raw(param)?
            .to_list()
            .iter()
            .map(|item| parse(item).map_err(|message| self.invalid(name, message)))
            .collect()
    }

    fn invalid(&self, name: &'static str, message: String) -> LoadError {
        LoadError::InvalidParamValue {
            id: self.full_id.to_string(),
            param: name,
            message,
        }
    }
}

fn parse_f32(text: &str) -> Result<f32, String> {
    text.trim()
        .parse()
        .map_err(|e: std::num::ParseFloatError| e.to_string())
}

fn parse_i32(text: &str) -> Result<i32, String> {
    text.trim()
        .parse()
        .map_err(|e: std::num::ParseIntError| e.to_string())
}

fn parse_usize(text: &str) -> Result<usize, String> {
    text.trim()
        .parse()
        .map_err(|e: std::num::ParseIntError| e.to_string())
}

fn parse_bool(text: &str) -> Result<bool, String> {
    text.trim()
        .parse()
        .map_err(|e: std::str::ParseBoolError| e.to_string())
}

pub(super) fn validate_literal(kind: ParamKind, text: &str) -> Result<(), String> {
    let list = || ParamValue::Scalar(text.to_string()).to_list();
    match kind {
        ParamKind::F32 => parse_f32(text).map(drop),
        ParamKind::I32 => parse_i32(text).map(drop),
        ParamKind::Usize => parse_usize(text).map(drop),
        ParamKind::Bool => parse_bool(text).map(drop),
        ParamKind::String | ParamKind::Path => Ok(()),
        ParamKind::F32List => list().iter().try_for_each(|i| parse_f32(i).map(drop)),
        ParamKind::I32List => list().iter().try_for_each(|i| parse_i32(i).map(drop)),
    }
}
