//! [`BuildContext`]: what a block kind's build function reads its params
//! from.

use crate::control::Handle;
use crate::spec::{LoadError, ParamValue, Params};
use crate::variable::{Value, ValueType};

use super::{BlockDescriptor, ParamDescriptor};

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
    handle: Option<Handle>,
    namespace: &'a str,
    live_variable: Option<LiveLookup<'a>>,
}

/// Maps a live variable name, as written in a scope, to its dotted path.
pub(crate) type LiveLookup<'a> = &'a dyn Fn(&str) -> Option<String>;

/// What a block being added to a flowgraph can reach: the flowgraph's
/// [`Handle`], the scope it is declared in, and the live variables
/// visible from there.
pub(crate) struct Control<'a> {
    pub(crate) handle: Handle,
    /// The dotted path of the scope instance the block is in (empty at
    /// the top level).
    pub(crate) namespace: &'a str,
    /// Maps a live variable name, as written in the block's scope, to
    /// its dotted path. `None` means names are already full paths.
    pub(crate) live_variable: Option<LiveLookup<'a>>,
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
            handle: None,
            namespace: "",
            live_variable: None,
        }
    }

    /// Gives the build function the [`Handle`] of the flowgraph the block
    /// is being added to (see [`BuildContext::handle`]).
    pub fn with_handle(mut self, handle: Handle) -> Self {
        self.handle = Some(handle);
        self
    }

    pub(crate) fn with_control(mut self, control: Control<'a>) -> Self {
        self.handle = Some(control.handle);
        self.namespace = control.namespace;
        self.live_variable = control.live_variable;
        self
    }

    /// The [`Handle`] of the flowgraph the block is being added to, for
    /// blocks that change other blocks. Fails for a block built on its
    /// own rather than with
    /// [`Flowgraph::add_kind`](crate::Flowgraph::add_kind) or a spec.
    pub fn handle(&self) -> Result<Handle, LoadError> {
        self.handle.clone().ok_or_else(|| LoadError::BlockIo {
            id: self.full_id.to_string(),
            message: format!(
                "block kind '{}' must be added to a flowgraph (with Flowgraph::add_kind or a spec), not built on its own",
                self.descriptor.kind()
            ),
        })
    }

    /// The name another block in the same scope instance is known by
    /// (its dotted path), given its `id` there.
    pub fn block_path(&self, id: &str) -> String {
        if self.namespace.is_empty() {
            id.to_string()
        } else {
            format!("{}.{id}", self.namespace)
        }
    }

    /// The name of the live variable `name` as seen from this block (its
    /// dotted path), or `None` if no live variable by that name is
    /// visible. Outside a spec, every name is taken as already complete.
    pub fn live_variable(&self, name: &str) -> Option<String> {
        match self.live_variable {
            Some(lookup) => lookup(name),
            None => Some(name.to_string()),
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

    /// The listener cap from `settings.message_buffer`, if one applies.
    pub fn message_capacity(&self) -> Option<usize> {
        self.message_capacity
    }

    /// Param `name` as a [`Value`] of its declared type: the literal, or
    /// the value of the `$variable` it references, converted and checked
    /// against the param's constraints. Optional params left out get
    /// their default.
    pub fn value(&self, name: &'static str) -> Result<Value, LoadError> {
        let param = self.declared(name)?;
        self.resolve(param)
    }

    /// Param `name` as a `T`, whose [`ValueType::DATA_TYPE`] must be
    /// held the same way as the param's declared type (see
    /// [`DataType::representation`](crate::variable::DataType::representation)):
    /// a `path` param can be read as a `PathBuf` or a `String`.
    pub fn get<T: ValueType>(&self, name: &'static str) -> Result<T, LoadError> {
        let param = self.declared(name)?;
        if param.data_type().representation() != T::DATA_TYPE.representation() {
            return Err(self.invalid(
                name,
                format!(
                    "block kind '{}' reads param '{name}' as {}, but its catalog entry declares {}",
                    self.descriptor.kind(),
                    T::DATA_TYPE,
                    param.data_type()
                ),
            ));
        }
        let value = self.resolve(param)?;
        T::from_value(&value).map_err(|message| self.invalid(name, message))
    }

    pub fn f32(&self, name: &'static str) -> Result<f32, LoadError> {
        self.get(name)
    }

    pub fn i32(&self, name: &'static str) -> Result<i32, LoadError> {
        self.get(name)
    }

    pub fn usize(&self, name: &'static str) -> Result<usize, LoadError> {
        self.get(name)
    }

    pub fn bool(&self, name: &'static str) -> Result<bool, LoadError> {
        self.get(name)
    }

    pub fn string(&self, name: &'static str) -> Result<String, LoadError> {
        self.get(name)
    }

    pub fn path(&self, name: &'static str) -> Result<String, LoadError> {
        self.get::<std::path::PathBuf>(name)
            .map(|p| p.to_string_lossy().into_owned())
    }

    pub fn f32_list(&self, name: &'static str) -> Result<Vec<f32>, LoadError> {
        self.get(name)
    }

    pub fn i32_list(&self, name: &'static str) -> Result<Vec<i32>, LoadError> {
        self.get(name)
    }

    fn declared(&self, name: &'static str) -> Result<&ParamDescriptor, LoadError> {
        self.descriptor.param_named(name).ok_or_else(|| {
            self.invalid(
                name,
                format!(
                    "block kind '{}' reads param '{name}', which its catalog entry doesn't declare",
                    self.descriptor.kind()
                ),
            )
        })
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

    fn resolve(&self, param: &ParamDescriptor) -> Result<Value, LoadError> {
        let name = param.name();
        let data_type = param.data_type();
        let raw = self.raw(param)?;
        if let Some(var) = raw.as_scalar().and_then(|t| t.strip_prefix('$')) {
            let value = (self.lookup)(var).ok_or_else(|| LoadError::UnknownVariable {
                id: self.full_id.to_string(),
                param: name,
                name: var.to_string(),
            })?;
            if !data_type.accepts(value.data_type()) {
                return Err(LoadError::VariableTypeMismatch {
                    id: self.full_id.to_string(),
                    param: name,
                    name: var.to_string(),
                    expected: data_type.name(),
                    found: value.data_type().name(),
                });
            }
            return param
                .coerce(&value)
                .map_err(|message| self.invalid(name, message));
        }
        let text = if data_type.is_list() {
            raw.to_list().join(", ")
        } else {
            raw.as_scalar()
                .ok_or_else(|| {
                    self.invalid(name, "expected a single value, not a list".to_string())
                })?
                .to_string()
        };
        param
            .parse(&text)
            .map_err(|message| self.invalid(name, message))
    }

    fn invalid(&self, name: &'static str, message: String) -> LoadError {
        LoadError::InvalidParamValue {
            id: self.full_id.to_string(),
            param: name,
            message,
        }
    }
}
