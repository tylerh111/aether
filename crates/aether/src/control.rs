//! Changing a flowgraph while it runs: live params, live variables, and
//! stopping a run.
//!
//! A block opts in to having a param changed by implementing
//! [`Block::set_param`](crate::Block::set_param); catalog kinds mark
//! such params with
//! [`ParamDescriptor::live`](crate::catalog::ParamDescriptor::live).
//!
//! There are two ways in:
//!
//! - Directly on the [`Flowgraph`](crate::Flowgraph), between runs:
//!   [`Flowgraph::set_param`](crate::Flowgraph::set_param) and
//!   [`Flowgraph::set_variable`](crate::Flowgraph::set_variable) take
//!   effect at once.
//! - Through a [`Handle`] from
//!   [`Flowgraph::handle`](crate::Flowgraph::handle), during a run. A
//!   handle can be cloned and sent to other threads, and blocks can keep
//!   one too. Its changes are queued and applied by the scheduler at the
//!   start of its next round, so a block never sees a param change in the
//!   middle of `work()`.
//!
//! A **live variable** is a named value with any number of block params
//! bound to it. Setting the variable sets every bound param. Specs
//! declare them with `"live": true`; in code, use
//! [`Flowgraph::add_variable`](crate::Flowgraph::add_variable) and
//! [`Flowgraph::bind_variable`](crate::Flowgraph::bind_variable).
//!
//! ```
//! use aether::blocks::{Scale, VectorSink, VectorSource};
//! use aether::Flowgraph;
//!
//! let mut fg = Flowgraph::new();
//! let src = fg.add(VectorSource::new("src", vec![1.0_f32, 2.0]));
//! let amp = fg.add(Scale::new("amp", 1.0));
//! let dst = fg.add(VectorSink::<f32>::new("dst"));
//! fg.connect(src, 0, amp, 0).unwrap();
//! fg.connect(amp, 0, dst, 0).unwrap();
//!
//! fg.add_variable("volume", 1.0_f32).unwrap();
//! fg.bind_variable("volume", "amp", "gain").unwrap();
//! fg.set_variable("volume", 10.0_f32).unwrap();
//!
//! fg.run();
//! assert_eq!(fg.get::<VectorSink<f32>>(dst).unwrap().data(), &[10.0, 20.0]);
//! ```

use std::collections::HashMap;
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::catalog::ParamDescriptor;
use crate::flowgraph::BlockId;
use crate::variable::{DataType, Limits, Value};

/// Why [`Block::set_param`](crate::Block::set_param) refused a change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParamError {
    /// The block has no param by that name that can change while it
    /// runs.
    Unknown,
    /// The value isn't acceptable, for the reason given.
    Invalid(String),
}

impl From<String> for ParamError {
    fn from(message: String) -> Self {
        ParamError::Invalid(message)
    }
}

/// Everything that can go wrong changing a flowgraph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ControlError {
    /// No block has that name (or the id is from another flowgraph).
    UnknownBlock(String),
    /// The block has no param by that name that can change while it
    /// runs.
    NotTunable { block: String, param: String },
    /// The block rejected the value.
    InvalidValue {
        block: String,
        param: String,
        message: String,
    },
    /// No live variable has that name.
    UnknownVariable(String),
    /// A live variable by that name already exists.
    DuplicateVariable(String),
    /// The value doesn't fit the variable's type.
    VariableType { variable: String, message: String },
    /// The param follows a live variable, so it changes only through
    /// that variable.
    Follows {
        block: String,
        param: String,
        variable: String,
    },
    /// The text isn't a valid [`Target`].
    InvalidTarget(String),
    /// The block sets this param itself (see
    /// [`ParamDescriptor::owned`](crate::catalog::ParamDescriptor::owned)):
    /// it can be read, but not set or bound from outside.
    Owned { block: String, param: String },
}

impl fmt::Display for ControlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ControlError::UnknownBlock(b) => write!(f, "no block named '{b}'"),
            ControlError::NotTunable { block, param } => write!(
                f,
                "block '{block}' has no param '{param}' that can change while it runs"
            ),
            ControlError::InvalidValue {
                block,
                param,
                message,
            } => write!(f, "block '{block}' param '{param}': {message}"),
            ControlError::UnknownVariable(v) => write!(f, "no live variable named '{v}'"),
            ControlError::DuplicateVariable(v) => {
                write!(f, "a live variable named '{v}' already exists")
            }
            ControlError::VariableType { variable, message } => {
                write!(f, "variable '{variable}': {message}")
            }
            ControlError::Follows {
                block,
                param,
                variable,
            } => write!(
                f,
                "block '{block}' param '{param}' follows live variable '{variable}'; set the variable instead"
            ),
            ControlError::InvalidTarget(message) => f.write_str(message),
            ControlError::Owned { block, param } => write!(
                f,
                "block '{block}' sets param '{param}' itself; it can be read, but not set"
            ),
        }
    }
}

impl std::error::Error for ControlError {}

/// A block, by id or by name.
///
/// A block's name is its spec path for a flowgraph loaded from a spec
/// (`"stage.gain"`), and otherwise the [`Block::name`](crate::Block::name)
/// it was added with. If two blocks share a name, the first one added
/// keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlockRef {
    Id(BlockId),
    Name(String),
}

impl From<BlockId> for BlockRef {
    fn from(id: BlockId) -> Self {
        BlockRef::Id(id)
    }
}

impl From<&str> for BlockRef {
    fn from(name: &str) -> Self {
        BlockRef::Name(name.to_string())
    }
}

impl From<String> for BlockRef {
    fn from(name: String) -> Self {
        BlockRef::Name(name)
    }
}

impl From<&String> for BlockRef {
    fn from(name: &String) -> Self {
        BlockRef::Name(name.clone())
    }
}

/// Something that can be set while a flowgraph runs: a block's live
/// param, or a live variable.
///
/// As text, a param is `block:param` and a variable is its name, so
/// `"amp:gain"` is param `gain` of block `amp`, and `"stage.amp:gain"`
/// the same in scope instance `stage`, while `"volume"` and
/// `"stage.factor"` are variables.
///
/// ```
/// use aether::control::Target;
///
/// assert_eq!(Target::parse("stage.amp:gain").unwrap(), Target::param("stage.amp", "gain"));
/// assert_eq!(Target::parse("volume").unwrap(), Target::variable("volume"));
/// assert_eq!(Target::param("amp", "gain").to_string(), "amp:gain");
/// assert!(Target::parse("amp:").is_err());
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// Param `param` of `block`.
    Param { block: BlockRef, param: String },
    /// The live variable with this name (its dotted path in a spec).
    Variable(String),
}

impl Target {
    pub fn param(block: impl Into<BlockRef>, param: impl Into<String>) -> Self {
        Target::Param {
            block: block.into(),
            param: param.into(),
        }
    }

    pub fn variable(name: impl Into<String>) -> Self {
        Target::Variable(name.into())
    }

    /// Reads `block:param` or a variable name.
    pub fn parse(text: &str) -> Result<Target, ControlError> {
        let text = text.trim();
        let invalid = |why: &str| ControlError::InvalidTarget(format!("'{text}' {why}"));
        match text.rsplit_once(':') {
            Some((block, param)) => {
                let (block, param) = (block.trim(), param.trim());
                if block.is_empty() || param.is_empty() {
                    return Err(invalid("is not a target: a param is written block:param"));
                }
                Ok(Target::param(block, param))
            }
            None if text.is_empty() => Err(ControlError::InvalidTarget(
                "an empty target names nothing (write block:param or a variable name)".to_string(),
            )),
            None => Ok(Target::variable(text)),
        }
    }
}

impl std::str::FromStr for Target {
    type Err = ControlError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Target::parse(s)
    }
}

impl fmt::Display for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Target::Param {
                block: BlockRef::Name(block),
                param,
            } => write!(f, "{block}:{param}"),
            Target::Param {
                block: BlockRef::Id(id),
                param,
            } => write!(f, "#{}:{param}", id.index()),
            Target::Variable(name) => f.write_str(name),
        }
    }
}

/// A [`Target`], or text to parse as one: what
/// [`Handle::set`] and [`Handle::value`] take.
pub trait IntoTarget {
    fn into_target(self) -> Result<Target, ControlError>;
}

impl IntoTarget for Target {
    fn into_target(self) -> Result<Target, ControlError> {
        Ok(self)
    }
}

impl IntoTarget for &Target {
    fn into_target(self) -> Result<Target, ControlError> {
        Ok(self.clone())
    }
}

impl IntoTarget for &str {
    fn into_target(self) -> Result<Target, ControlError> {
        Target::parse(self)
    }
}

impl IntoTarget for &String {
    fn into_target(self) -> Result<Target, ControlError> {
        Target::parse(self)
    }
}

impl IntoTarget for String {
    fn into_target(self) -> Result<Target, ControlError> {
        Target::parse(&self)
    }
}

/// One queued param change.
pub(crate) struct Command {
    pub(crate) block: BlockId,
    pub(crate) param: String,
    pub(crate) value: Value,
}

/// What the registry tracks a property by.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Key {
    /// A param of a block.
    Param(BlockId, String),
    /// A live variable, by name.
    Variable(String),
}

impl Key {
    fn param(id: BlockId, param: &str) -> Self {
        Key::Param(id, param.to_string())
    }
}

/// What the registry knows about one live param or live variable.
#[derive(Default)]
struct Property {
    /// The type its values are converted to, or `None` for a param of a
    /// block that declares no params, which checks values itself.
    data_type: Option<DataType>,
    limits: Limits,
    /// Whether its block sets it itself (params only).
    owned: bool,
    /// The current value, if known: every declared live param and every
    /// variable starts known; other params once they're set.
    value: Option<Value>,
    /// The variable it follows, if any (params only).
    follows: Option<String>,
    /// The params that follow it, in the order they were bound
    /// (variables only).
    followers: Vec<(BlockId, String)>,
}

impl Property {
    /// Converts `value` to the property's type and checks its limits.
    fn coerce(&self, value: Value) -> Result<Value, String> {
        let Some(data_type) = self.data_type else {
            return Ok(value);
        };
        let value = value.coerce(data_type)?;
        self.limits.check(&value)?;
        Ok(value)
    }
}

/// The registry behind a flowgraph and its handles: every block's name,
/// and every live param and live variable as a [`Property`].
#[derive(Default)]
pub(crate) struct State {
    pending: Vec<Command>,
    errors: Vec<ControlError>,
    names: HashMap<String, BlockId>,
    labels: Vec<String>,
    /// Whether each block declares its params (catalog blocks and blocks
    /// added with
    /// [`Flowgraph::add_tunable`](crate::Flowgraph::add_tunable)). Only
    /// a declared live param can change; a block that declares nothing
    /// checks each change itself.
    declares: Vec<bool>,
    properties: HashMap<Key, Property>,
}

impl State {
    /// Registers block `id`, with its declared params, if it declares
    /// them, and the starting value of each live one.
    pub(crate) fn register(
        &mut self,
        id: BlockId,
        name: String,
        declared: Option<&[ParamDescriptor]>,
        values: Vec<(&'static str, Value)>,
    ) {
        debug_assert_eq!(id.index(), self.labels.len());
        self.names.entry(name.clone()).or_insert(id);
        self.labels.push(name);
        self.declares.push(declared.is_some());
        for p in declared.unwrap_or_default().iter().filter(|p| p.is_live()) {
            let value = values
                .iter()
                .find(|(name, _)| *name == p.name())
                .map(|(_, v)| v.clone());
            self.properties.insert(
                Key::param(id, p.name()),
                Property {
                    data_type: Some(p.data_type()),
                    limits: p.limits(),
                    owned: p.is_owned(),
                    value,
                    ..Property::default()
                },
            );
        }
    }

    /// The live param `param` of block `id`, if the registry knows it.
    fn param_property(&self, id: BlockId, param: &str) -> Option<&Property> {
        self.properties.get(&Key::param(id, param))
    }

    /// Records the value a block accepted.
    pub(crate) fn commit(&mut self, id: BlockId, param: &str, value: Value) {
        self.properties
            .entry(Key::param(id, param))
            .or_default()
            .value = Some(value);
    }

    /// The value param `param` of `block` last took, if known.
    pub(crate) fn param(
        &self,
        block: &BlockRef,
        param: &str,
    ) -> Result<Option<Value>, ControlError> {
        let id = self.resolve(block)?;
        Ok(self.param_property(id, param).and_then(|p| p.value.clone()))
    }

    /// Records a new value for a param the block sets itself.
    pub(crate) fn publish(
        &mut self,
        block: &BlockRef,
        param: &str,
        value: Value,
    ) -> Result<(), ControlError> {
        let id = self.resolve(block)?;
        let invalid = |message: String| ControlError::InvalidValue {
            block: self.label(id).to_string(),
            param: param.to_string(),
            message,
        };
        let value = if self.declares[id.index()] {
            let p = self
                .param_property(id, param)
                .filter(|p| p.owned)
                .ok_or_else(|| invalid("only a param the block owns can be published".into()))?;
            p.coerce(value).map_err(invalid)?
        } else {
            value
        };
        self.commit(id, param, value);
        Ok(())
    }

    pub(crate) fn label(&self, id: BlockId) -> &str {
        &self.labels[id.index()]
    }

    fn resolve(&self, block: &BlockRef) -> Result<BlockId, ControlError> {
        match block {
            BlockRef::Id(id) if id.index() < self.labels.len() => Ok(*id),
            BlockRef::Id(id) => Err(ControlError::UnknownBlock(format!("#{}", id.index()))),
            BlockRef::Name(name) => self
                .names
                .get(name)
                .copied()
                .ok_or_else(|| ControlError::UnknownBlock(name.clone())),
        }
    }

    /// Checks a change against the param's declaration, if its block
    /// declares params, and converts the value to the param's type.
    /// Blocks that declare nothing get the value as given and check it
    /// themselves.
    fn prepare(&self, id: BlockId, param: &str, value: Value) -> Result<Value, ControlError> {
        if !self.declares[id.index()] {
            return Ok(value);
        }
        let p = self
            .param_property(id, param)
            .ok_or_else(|| ControlError::NotTunable {
                block: self.label(id).to_string(),
                param: param.to_string(),
            })?;
        p.coerce(value)
            .map_err(|message| ControlError::InvalidValue {
                block: self.label(id).to_string(),
                param: param.to_string(),
                message,
            })
    }

    pub(crate) fn take_pending(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.pending)
    }

    pub(crate) fn push_error(&mut self, error: ControlError) {
        self.errors.push(error);
    }

    pub(crate) fn take_errors(&mut self) -> Vec<ControlError> {
        std::mem::take(&mut self.errors)
    }

    pub(crate) fn find(&self, name: &str) -> Option<BlockId> {
        self.names.get(name).copied()
    }

    /// Refuses a change to a param its block owns, or that follows a
    /// variable other than `except`.
    fn check_writable(
        &self,
        id: BlockId,
        param: &str,
        except: Option<&str>,
    ) -> Result<(), ControlError> {
        let Some(p) = self.param_property(id, param) else {
            return Ok(());
        };
        if p.owned {
            return Err(ControlError::Owned {
                block: self.label(id).to_string(),
                param: param.to_string(),
            });
        }
        if let Some(variable) = p.follows.as_deref()
            && Some(variable) != except
        {
            return Err(ControlError::Follows {
                block: self.label(id).to_string(),
                param: param.to_string(),
                variable: variable.to_string(),
            });
        }
        Ok(())
    }

    /// Resolves and checks a change made directly to a param (not
    /// through a variable) without applying it. A param that follows a
    /// variable, or that the block owns, can't be set this way.
    pub(crate) fn check_param(
        &self,
        block: &BlockRef,
        param: &str,
        value: Value,
    ) -> Result<(BlockId, Value), ControlError> {
        let id = self.resolve(block)?;
        let value = self.prepare(id, param, value)?;
        self.check_writable(id, param, None)?;
        Ok((id, value))
    }

    pub(crate) fn add_variable(&mut self, name: &str, value: Value) -> Result<(), ControlError> {
        let key = Key::Variable(name.to_string());
        if self.properties.contains_key(&key) {
            return Err(ControlError::DuplicateVariable(name.to_string()));
        }
        self.properties.insert(
            key,
            Property {
                data_type: Some(value.data_type()),
                value: Some(value),
                ..Property::default()
            },
        );
        Ok(())
    }

    fn variable_property(&self, name: &str) -> Result<&Property, ControlError> {
        self.properties
            .get(&Key::Variable(name.to_string()))
            .ok_or_else(|| ControlError::UnknownVariable(name.to_string()))
    }

    fn variable_property_mut(&mut self, name: &str) -> &mut Property {
        self.properties
            .get_mut(&Key::Variable(name.to_string()))
            .expect("checked by the caller")
    }

    /// Records a binding and returns the variable's current value,
    /// converted for the param. A param follows at most one variable.
    pub(crate) fn bind(
        &mut self,
        variable: &str,
        block: &BlockRef,
        param: &str,
    ) -> Result<(BlockId, Value), ControlError> {
        let current = self
            .variable_property(variable)?
            .value
            .clone()
            .expect("a variable's value is always known");
        let id = self.resolve(block)?;
        let value = self.prepare(id, param, current)?;
        self.check_writable(id, param, Some(variable))?;
        let var = self.variable_property_mut(variable);
        if !var.followers.iter().any(|(b, p)| *b == id && p == param) {
            var.followers.push((id, param.to_string()));
        }
        self.properties
            .entry(Key::param(id, param))
            .or_default()
            .follows = Some(variable.to_string());
        Ok((id, value))
    }

    pub(crate) fn unbind(&mut self, variable: &str, id: BlockId, param: &str) {
        if let Some(var) = self
            .properties
            .get_mut(&Key::Variable(variable.to_string()))
        {
            var.followers.retain(|(b, p)| !(*b == id && p == param));
        }
        if let Some(p) = self.properties.get_mut(&Key::param(id, param))
            && p.follows.as_deref() == Some(variable)
        {
            p.follows = None;
        }
    }

    /// Stores a new variable value and returns the param changes it
    /// causes.
    pub(crate) fn update_variable(
        &mut self,
        name: &str,
        value: Value,
    ) -> Result<Vec<Command>, ControlError> {
        let var = self.variable_property(name)?;
        let value = var
            .coerce(value)
            .map_err(|message| ControlError::VariableType {
                variable: name.to_string(),
                message,
            })?;
        let mut commands = Vec::with_capacity(var.followers.len());
        for (id, param) in &var.followers {
            let converted = self.prepare(*id, param, value.clone())?;
            commands.push(Command {
                block: *id,
                param: param.clone(),
                value: converted,
            });
        }
        self.variable_property_mut(name).value = Some(value);
        Ok(commands)
    }

    pub(crate) fn variable(&self, name: &str) -> Option<Value> {
        self.variable_property(name).ok()?.value.clone()
    }

    pub(crate) fn variables(&self) -> Vec<(String, Value)> {
        let mut variables: Vec<_> = self
            .properties
            .iter()
            .filter_map(|(key, p)| match key {
                Key::Variable(name) => Some((name.clone(), p.value.clone()?)),
                Key::Param(..) => None,
            })
            .collect();
        variables.sort_by(|a, b| a.0.cmp(&b.0));
        variables
    }
}

/// What a [`Flowgraph`](crate::Flowgraph) shares with its handles.
#[derive(Default)]
pub(crate) struct Shared {
    stop: AtomicBool,
    state: Mutex<State>,
}

impl Shared {
    pub(crate) fn state(&self) -> MutexGuard<'_, State> {
        // A panic while holding the lock can't leave the state half
        // updated in a way that matters, so a poisoned lock is still
        // usable.
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Clears a pending stop request, returning whether there was one.
    pub(crate) fn take_stop(&self) -> bool {
        self.stop.swap(false, Ordering::SeqCst)
    }
}

/// Changes a running [`Flowgraph`](crate::Flowgraph) from anywhere: other
/// threads, callbacks, or blocks. Cheap to clone; every clone controls
/// the same flowgraph. See the [module docs](self).
///
/// Changes are checked when they are made, as far as possible: an
/// unknown block or variable, a param its catalog entry doesn't mark as
/// live, or a value of the wrong type is an error straight away. A block
/// without a catalog entry checks the value itself when the change is
/// applied; if it refuses, the error is kept for
/// [`Flowgraph::take_control_errors`](crate::Flowgraph::take_control_errors).
#[derive(Clone)]
pub struct Handle {
    shared: Arc<Shared>,
}

impl fmt::Debug for Handle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Handle").finish_non_exhaustive()
    }
}

impl Handle {
    pub(crate) fn new(shared: Arc<Shared>) -> Self {
        Self { shared }
    }

    /// Queues a change to param `param` of `block`.
    pub fn set_param(
        &self,
        block: impl Into<BlockRef>,
        param: &str,
        value: impl Into<Value>,
    ) -> Result<(), ControlError> {
        let mut state = self.shared.state();
        let (id, value) = state.check_param(&block.into(), param, value.into())?;
        state.pending.push(Command {
            block: id,
            param: param.to_string(),
            value,
        });
        Ok(())
    }

    /// Sets `target`, a param (`"amp:gain"`) or a live variable
    /// (`"volume"`): [`Handle::set_param`] or [`Handle::set_variable`].
    pub fn set(
        &self,
        target: impl IntoTarget,
        value: impl Into<Value>,
    ) -> Result<(), ControlError> {
        match target.into_target()? {
            Target::Param { block, param } => self.set_param(block, &param, value),
            Target::Variable(name) => self.set_variable(&name, value),
        }
    }

    /// The current value of `target`: [`Handle::param`] or
    /// [`Handle::variable`]. `None` for a param whose value isn't known
    /// yet; an unknown variable is an error.
    pub fn value(&self, target: impl IntoTarget) -> Result<Option<Value>, ControlError> {
        match target.into_target()? {
            Target::Param { block, param } => self.param(block, &param),
            Target::Variable(name) => self
                .variable(&name)
                .map(Some)
                .ok_or(ControlError::UnknownVariable(name)),
        }
    }

    /// Sets live variable `name` and queues a change to every param bound
    /// to it. The value is converted to the variable's type (an `i32`
    /// for an `f32` variable, or text in any case), and the new value is
    /// visible to [`Handle::variable`] at once.
    pub fn set_variable(&self, name: &str, value: impl Into<Value>) -> Result<(), ControlError> {
        let mut state = self.shared.state();
        let commands = state.update_variable(name, value.into())?;
        state.pending.extend(commands);
        Ok(())
    }

    /// The current value of live variable `name`.
    pub fn variable(&self, name: &str) -> Option<Value> {
        self.shared.state().variable(name)
    }

    /// The value live param `param` of `block` last took: the value the
    /// block accepted, not one still queued. `None` if it isn't known: a
    /// block without a catalog entry, before the param is first set.
    pub fn param(
        &self,
        block: impl Into<BlockRef>,
        param: &str,
    ) -> Result<Option<Value>, ControlError> {
        self.shared.state().param(&block.into(), param)
    }

    /// Records a new value for a param `block` sets itself (one marked
    /// [`ParamDescriptor::owned`](crate::catalog::ParamDescriptor::owned)
    /// in its catalog entry), so [`Handle::param`] reports it. Blocks
    /// call this on the handle from
    /// [`BuildContext::handle`](crate::catalog::BuildContext::handle).
    pub fn publish_param(
        &self,
        block: impl Into<BlockRef>,
        param: &str,
        value: impl Into<Value>,
    ) -> Result<(), ControlError> {
        self.shared
            .state()
            .publish(&block.into(), param, value.into())
    }

    /// Every live variable and its current value, sorted by name.
    pub fn variables(&self) -> Vec<(String, Value)> {
        self.shared.state().variables()
    }

    /// The block called `name`, if there is one.
    pub fn find(&self, name: &str) -> Option<BlockId> {
        self.shared.state().find(name)
    }

    /// Asks the flowgraph to stop. A running
    /// [`Flowgraph::run`](crate::Flowgraph::run) returns before its next
    /// round; if none is running, the next one returns straight away.
    /// Blocks are left as they are, so a later `run` carries on.
    pub fn stop(&self) {
        self.shared.stop.store(true, Ordering::SeqCst);
    }

    /// Records an error for
    /// [`Flowgraph::take_control_errors`](crate::Flowgraph::take_control_errors),
    /// for changes made by blocks, which have nowhere to return one.
    pub fn report_error(&self, error: ControlError) {
        self.shared.state().push_error(error);
    }
}
