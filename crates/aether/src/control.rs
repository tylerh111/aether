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

use std::any::Any;
use std::collections::HashMap;
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

use crate::catalog::ParamDescriptor;
use crate::flowgraph::{BlockId, Edit, EditError};
use crate::variable::{
    Access, AtomicBacked, DataType, Limits, SharedReader, SharedVar, Value, ValueType,
};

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
    /// The text isn't a valid [`Target`].
    InvalidTarget(String),
    /// The live variable isn't shared between threads: it has no
    /// [`Access`].
    NotShared(String),
    /// A hook subscribed to `target` failed (see [`Handle::subscribe`]).
    HookFailed { target: String, message: String },
    /// Hooks kept changing values for [`HOOK_DEPTH`] rounds in a row, so
    /// the changes they made last were applied without running hooks.
    HookLoop,
    /// `writer` may not change `target`. If the target is a param that
    /// follows a live variable, `follows` names it: the param changes only
    /// through that variable.
    NotPermitted {
        target: String,
        writer: Writer,
        allowed: Writers,
        follows: Option<String>,
    },
    /// A change to the graph itself (see [`Edit`]) failed. A queued edit
    /// that fails changes nothing.
    Edit(EditError),
}

impl From<EditError> for ControlError {
    fn from(e: EditError) -> Self {
        ControlError::Edit(e)
    }
}

impl fmt::Display for ControlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ControlError::UnknownBlock(b) => write!(f, "no block named '{b}'"),
            ControlError::Edit(e) => e.fmt(f),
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
            ControlError::InvalidTarget(message) => f.write_str(message),
            ControlError::NotShared(v) => write!(
                f,
                "live variable '{v}' isn't shared between threads; give it an access (\"safe\" or \"atomic\")"
            ),
            ControlError::HookFailed { target, message } => {
                write!(f, "a hook on '{target}' failed: {message}")
            }
            ControlError::HookLoop => write!(
                f,
                "hooks kept changing values for {HOOK_DEPTH} rounds in a row; the last changes ran no hooks"
            ),
            ControlError::NotPermitted {
                target,
                follows: Some(variable),
                ..
            } => write!(
                f,
                "'{target}' follows live variable '{variable}'; set the variable instead"
            ),
            ControlError::NotPermitted {
                target, allowed, ..
            } if *allowed == Writers::OWNER => write!(
                f,
                "'{target}' is set by its block; it can be read, but not set"
            ),
            ControlError::NotPermitted {
                target,
                writer,
                allowed,
                ..
            } if allowed.is_empty() => {
                write!(f, "'{target}' can't be set by {writer}; nothing may set it")
            }
            ControlError::NotPermitted {
                target,
                writer,
                allowed,
                ..
            } => write!(
                f,
                "'{target}' can't be set by {writer}; its writers are: {allowed}"
            ),
        }
    }
}

impl std::error::Error for ControlError {}

/// Who changes a live param or live variable. See [`Writers`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Writer {
    /// Code: [`Flowgraph::set`](crate::Flowgraph::set), a [`Handle`] from
    /// [`Flowgraph::handle`](crate::Flowgraph::handle), and the Python
    /// and C bindings.
    External,
    /// Blocks in the flowgraph, such as a `setter`, through the handle
    /// from [`BuildContext::handle`](crate::catalog::BuildContext::handle).
    Graph,
    /// The block a param belongs to, through
    /// [`Handle::publish_param`]. Params only.
    Owner,
    /// The live variable a param follows. Never declared: it's the only
    /// writer of a param while the param follows a variable.
    Follow,
}

impl Writer {
    /// The writers a declaration can name, in display order.
    pub const DECLARABLE: [Writer; 3] = [Writer::External, Writer::Graph, Writer::Owner];

    /// Its name in specs and attributes: `external`, `graph`, `owner`,
    /// or `follow`.
    pub const fn name(self) -> &'static str {
        match self {
            Writer::External => "external",
            Writer::Graph => "graph",
            Writer::Owner => "owner",
            Writer::Follow => "follow",
        }
    }

    const fn bit(self) -> u8 {
        1 << self as u8
    }
}

impl fmt::Display for Writer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl std::str::FromStr for Writer {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Writer::DECLARABLE
            .into_iter()
            .find(|w| w.name() == s)
            .ok_or_else(|| {
                format!("unknown writer '{s}' (expected one of: external, graph, owner)")
            })
    }
}

/// Which [`Writer`]s may change a live param or live variable.
///
/// A live param or variable is writable by code and by blocks in the
/// flowgraph ([`Writers::LIVE`]) unless it says otherwise: a param a
/// block sets itself is [`Writers::OWNER`], and a spec variable may list
/// its writers, as in `"writers": ["external"]`. Whatever its writers, a
/// param that follows a variable changes only through it. Anyone may
/// read any of them.
///
/// ```
/// use aether::control::{Writer, Writers};
///
/// let writers: Writers = "external".parse().unwrap();
/// assert!(writers.contains(Writer::External));
/// assert!(!writers.contains(Writer::Graph));
/// assert_eq!(Writers::LIVE.to_string(), "external, graph");
/// assert_eq!(Writers::parse_list(["graph", "external"]).unwrap(), Writers::LIVE);
/// ```
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Writers(u8);

impl Writers {
    /// No writers: the value is fixed once loaded.
    pub const NONE: Writers = Writers(0);
    pub const EXTERNAL: Writers = Writers(Writer::External.bit());
    pub const GRAPH: Writers = Writers(Writer::Graph.bit());
    pub const OWNER: Writers = Writers(Writer::Owner.bit());
    /// Code and blocks in the flowgraph: what `live` means.
    pub const LIVE: Writers = Writers(Writer::External.bit() | Writer::Graph.bit());

    pub const fn contains(self, writer: Writer) -> bool {
        self.0 & writer.bit() != 0
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub const fn union(self, other: Writers) -> Writers {
        Writers(self.0 | other.0)
    }

    pub const fn with(self, writer: Writer) -> Writers {
        Writers(self.0 | writer.bit())
    }

    /// The writers, in display order.
    pub fn iter(self) -> impl Iterator<Item = Writer> {
        Writer::DECLARABLE
            .into_iter()
            .filter(move |w| self.contains(*w))
    }

    /// Reads a list of writer names, such as a spec's `"writers"`.
    pub fn parse_list<S: AsRef<str>>(
        names: impl IntoIterator<Item = S>,
    ) -> Result<Writers, String> {
        names.into_iter().try_fold(Writers::NONE, |all, name| {
            Ok(all.with(name.as_ref().trim().parse()?))
        })
    }
}

impl std::ops::BitOr for Writers {
    type Output = Writers;

    fn bitor(self, other: Writers) -> Writers {
        self.union(other)
    }
}

impl From<Writer> for Writers {
    fn from(writer: Writer) -> Self {
        Writers::NONE.with(writer)
    }
}

impl fmt::Debug for Writers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

impl fmt::Display for Writers {
    /// The names, comma-separated, as in `external, graph`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<_> = self.iter().map(Writer::name).collect();
        f.write_str(&names.join(", "))
    }
}

impl std::str::FromStr for Writers {
    type Err = String;

    /// Reads comma-separated writer names.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Writers::parse_list(s.split(',').filter(|n| !n.trim().is_empty()))
    }
}

impl serde::Serialize for Writers {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.iter().map(Writer::name))
    }
}

/// A live variable to declare in code with
/// [`Flowgraph::declare_variable`](crate::Flowgraph::declare_variable):
/// the same settings a spec variable with `"live": true` has.
///
/// ```
/// use aether::control::{LiveVariable, Writers};
/// use aether::Flowgraph;
///
/// let mut fg = Flowgraph::new();
/// fg.declare_variable(
///     LiveVariable::new("ceiling", 0.7_f32)
///         .at_least(0.0)
///         .at_most(1.0)
///         .writers(Writers::EXTERNAL),
/// )
/// .unwrap();
/// assert!(fg.set("ceiling", 2.0_f32).is_err());
/// ```
#[derive(Debug, Clone)]
pub struct LiveVariable {
    name: String,
    value: Value,
    data_type: Option<DataType>,
    limits: Limits,
    writers: Writers,
    access: Option<Access>,
}

impl LiveVariable {
    /// A live variable whose type is `value`'s, writable by code and by
    /// blocks in the flowgraph.
    pub fn new(name: impl Into<String>, value: impl Into<Value>) -> Self {
        Self {
            name: name.into(),
            value: value.into(),
            data_type: None,
            limits: Limits::default(),
            writers: Writers::LIVE,
            access: None,
        }
    }

    /// Shares the value with other threads, which read it with
    /// [`Handle::shared`]: under a lock ([`Access::Safe`]), or with one
    /// atomic load ([`Access::Atomic`], for `i32`, `f32`, `usize`, and
    /// `bool`). Without it, the value is read through the flowgraph.
    pub fn access(mut self, access: Access) -> Self {
        self.access = Some(access);
        self
    }

    /// Gives the variable a type other than its value's, such as `path`
    /// for a string value. The value is converted to it.
    pub fn data_type(mut self, data_type: DataType) -> Self {
        self.data_type = Some(data_type);
        self
    }

    pub fn at_least(mut self, min: f64) -> Self {
        self.limits.min = Some(min);
        self
    }

    pub fn at_most(mut self, max: f64) -> Self {
        self.limits.max = Some(max);
        self
    }

    pub fn one_of<S: Into<String>>(mut self, choices: impl IntoIterator<Item = S>) -> Self {
        self.limits = self.limits.one_of(choices);
        self
    }

    pub fn limits(mut self, limits: Limits) -> Self {
        self.limits = limits;
        self
    }

    /// Who may set it. [`Writer::Owner`] is for params only, and is
    /// ignored here.
    pub fn writers(mut self, writers: Writers) -> Self {
        self.writers = writers;
        self
    }
}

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

/// How many rounds of hooks one step between scheduler rounds runs at
/// most: a hook's changes run hooks of their own, up to this depth, so a
/// cycle of hooks can't loop forever (see [`ControlError::HookLoop`]).
pub const HOOK_DEPTH: usize = 8;

/// A change a hook hears about (see [`Handle::subscribe`]): the live
/// param or live variable that changed, and its new value.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    /// What changed. A param is named by its block's name.
    pub target: Target,
    pub value: Value,
}

/// Names a subscription, for [`Handle::unsubscribe`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SubscriptionId(u64);

impl SubscriptionId {
    /// The id as a number, for language bindings.
    pub fn as_u64(self) -> u64 {
        self.0
    }

    pub fn from_u64(id: u64) -> Self {
        SubscriptionId(id)
    }
}

/// A block that finished, for a hook from [`Handle::on_finished`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finished {
    /// The block's name.
    pub block: String,
    pub id: BlockId,
}

type Hook = dyn FnMut(&Change, &Handle) -> Result<(), ControlError> + Send;
type FinishedHook = dyn FnMut(&Finished, &Handle) -> Result<(), ControlError> + Send;

enum HookFn {
    Change(Box<Hook>),
    Finished(Box<FinishedHook>),
}

struct Subscription {
    id: SubscriptionId,
    key: Key,
    /// Whose changes the hook's handle makes.
    writer: Writer,
    hook: Arc<Mutex<HookFn>>,
}

/// Something a hook hears about.
enum Event {
    Change(Change),
    Finished(Finished),
}

/// One queued param change.
pub(crate) struct Command {
    pub(crate) block: BlockId,
    pub(crate) param: String,
    pub(crate) value: Value,
}

/// One queued change: to a param, or to the graph.
pub(crate) enum Pending {
    Param(Command),
    Edit(Edit),
}

/// Where a block is in its life, as the registry sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Status {
    /// Its id is taken by an [`Edit`] that hasn't been applied yet.
    Reserved,
    Live,
    Removed,
}

/// What the registry tracks a property by.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Key {
    /// A param of a block.
    Param(BlockId, String),
    /// A live variable, by name.
    Variable(String),
    /// A block finishing (hooks only).
    Finished(BlockId),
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
    /// Who may set it, besides the variable it follows.
    writers: Writers,
    /// The current value, if known: every declared live param and every
    /// variable starts known; other params once they're set.
    value: Option<Value>,
    /// The variable it follows, if any (params only).
    follows: Option<String>,
    /// The params that follow it, in the order they were bound
    /// (variables only).
    followers: Vec<(BlockId, String)>,
    /// Its value, shared with other threads, if it has an access
    /// (variables only).
    shared: Option<SharedSlot>,
}

/// A live variable's value, shared with other threads.
struct SharedSlot {
    /// The `SharedVar<T>` for the variable's type.
    var: Box<dyn Any + Send + Sync>,
    /// Stores a new value, already of the variable's type.
    write: Box<dyn Fn(&Value) + Send + Sync>,
}

impl SharedSlot {
    fn new(data_type: DataType, value: &Value, access: Access) -> Result<Self, String> {
        fn slot<T: ValueType + Clone + Send + Sync + 'static>(var: SharedVar<T>) -> SharedSlot {
            let writer = var.clone();
            SharedSlot {
                var: Box::new(var),
                write: Box::new(move |value| {
                    if let Ok(v) = T::from_value(value) {
                        writer.set(v);
                    }
                }),
            }
        }
        fn safe<T: ValueType + Clone + Send + Sync + 'static>(
            value: &Value,
        ) -> Result<SharedSlot, String> {
            Ok(slot(SharedVar::safe(T::from_value(value)?)))
        }
        fn atomic<T: ValueType + AtomicBacked + Clone>(
            value: &Value,
        ) -> Result<SharedSlot, String> {
            Ok(slot(SharedVar::atomic(T::from_value(value)?)))
        }
        use DataType as T;
        match (data_type.representation(), access) {
            (T::I32, Access::Atomic) => atomic::<i32>(value),
            (T::F32, Access::Atomic) => atomic::<f32>(value),
            (T::Usize, Access::Atomic) => atomic::<usize>(value),
            (T::Bool, Access::Atomic) => atomic::<bool>(value),
            (t, Access::Atomic) => Err(format!(
                "a {t} has no atomic form (atomic works for i32, f32, usize, and bool); use \"safe\""
            )),
            (T::I32, Access::Safe) => safe::<i32>(value),
            (T::F32, Access::Safe) => safe::<f32>(value),
            (T::Usize, Access::Safe) => safe::<usize>(value),
            (T::Bool, Access::Safe) => safe::<bool>(value),
            (T::String | T::Path, Access::Safe) => safe::<String>(value),
            (T::F32List, Access::Safe) => safe::<Vec<f32>>(value),
            (T::I32List, Access::Safe) => safe::<Vec<i32>>(value),
        }
    }
}

impl Property {
    /// A param of a block that declares none: anyone may set it, and
    /// the block checks the value.
    fn undeclared() -> Self {
        Property {
            writers: Writers::LIVE.with(Writer::Owner),
            ..Property::default()
        }
    }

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
    pending: Vec<Pending>,
    errors: Vec<ControlError>,
    /// The errors not yet sent on the `errors` channel, as text.
    unpublished: Vec<String>,
    names: HashMap<String, BlockId>,
    labels: Vec<String>,
    status: Vec<Status>,
    /// Whether each block declares its params (catalog blocks and blocks
    /// added with
    /// [`Flowgraph::add_tunable`](crate::Flowgraph::add_tunable)). Only
    /// a declared live param can change; a block that declares nothing
    /// checks each change itself.
    declares: Vec<bool>,
    properties: HashMap<Key, Property>,
    subscriptions: Vec<Subscription>,
    next_subscription: u64,
    /// Changes some hook is subscribed to, not yet heard.
    changes: Vec<(Key, Option<Value>)>,
}

impl State {
    /// Registers block `id`, with its declared params, if it declares
    /// them, and the starting value of each live one.
    pub(crate) fn register(
        &mut self,
        name: String,
        declared: Option<&[ParamDescriptor]>,
        values: Vec<(&'static str, Value)>,
    ) -> BlockId {
        let id = self
            .reserve(name, false)
            .expect("not unique, so can't clash");
        self.declare(id, declared, values);
        id
    }

    /// Takes the next block id for a block called `name`. A `unique`
    /// name must not belong to another block; otherwise the name finds
    /// the first block that took it.
    pub(crate) fn reserve(&mut self, name: String, unique: bool) -> Result<BlockId, EditError> {
        if unique && self.names.contains_key(&name) {
            return Err(EditError::DuplicateName(name));
        }
        let id = BlockId(self.labels.len());
        self.names.entry(name.clone()).or_insert(id);
        self.labels.push(name);
        self.declares.push(false);
        self.status.push(Status::Reserved);
        Ok(id)
    }

    /// Gives up a reserved id whose block was never added.
    pub(crate) fn release(&mut self, id: BlockId) {
        if self.status[id.0] == Status::Reserved {
            self.forget_name(id);
            self.status[id.0] = Status::Removed;
        }
    }

    fn forget_name(&mut self, id: BlockId) {
        let label = &self.labels[id.0];
        if self.names.get(label) == Some(&id) {
            self.names.remove(label);
        }
    }

    /// Records block `id`'s declared params, if it declares them, and the
    /// starting value of each live one, and marks it live.
    pub(crate) fn declare(
        &mut self,
        id: BlockId,
        declared: Option<&[ParamDescriptor]>,
        values: Vec<(&'static str, Value)>,
    ) {
        self.status[id.0] = Status::Live;
        self.declares[id.0] = declared.is_some();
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
                    writers: p.writable_by(),
                    value,
                    ..Property::default()
                },
            );
        }
    }

    /// Forgets block `id`: its name, params, bindings and hooks, and any
    /// change still queued for it. Its id is never reused.
    pub(crate) fn remove_block(&mut self, id: BlockId) {
        self.forget_name(id);
        self.status[id.0] = Status::Removed;
        self.forget_params(id);
        self.subscriptions.retain(|s| match &s.key {
            Key::Param(b, _) | Key::Finished(b) => *b != id,
            Key::Variable(_) => true,
        });
        self.pending.retain(|p| match p {
            Pending::Param(c) => c.block != id,
            Pending::Edit(_) => true,
        });
    }

    /// Drops block `id`'s params and their bindings. Returns the
    /// variable each bound param followed.
    fn forget_params(&mut self, id: BlockId) -> Vec<(String, String)> {
        let mut followed = Vec::new();
        self.properties.retain(|key, p| match key {
            Key::Param(b, param) if *b == id => {
                if let Some(v) = p.follows.take() {
                    followed.push((param.clone(), v));
                }
                false
            }
            _ => true,
        });
        for p in self.properties.values_mut() {
            p.followers.retain(|(b, _)| *b != id);
        }
        followed
    }

    /// Re-registers block `id` for its replacement, which declares
    /// `declared`. Each param that followed a variable follows it again
    /// if the replacement has a param by that name that can follow one;
    /// returns those params with the variable's current value, to apply.
    pub(crate) fn replace_block(
        &mut self,
        id: BlockId,
        declared: Option<&[ParamDescriptor]>,
        values: Vec<(&'static str, Value)>,
    ) -> Vec<Command> {
        let followed = self.forget_params(id);
        self.declare(id, declared, values);
        let mut commands = Vec::new();
        for (param, variable) in followed {
            if self.declares[id.0] && self.param_property(id, &param).is_none() {
                continue;
            }
            if let Ok((_, value)) = self.bind(&variable, &BlockRef::Id(id), &param) {
                commands.push(Command {
                    block: id,
                    param,
                    value,
                });
            }
        }
        commands
    }

    /// Notes that block `id` finished, for the hooks subscribed to that.
    pub(crate) fn finished(&mut self, id: BlockId) {
        let key = Key::Finished(id);
        if self.subscriptions.iter().any(|s| s.key == key) {
            self.changes.push((key, None));
        }
    }

    /// Whether block `id` is in the flowgraph (or about to be).
    pub(crate) fn exists(&self, id: BlockId) -> bool {
        self.status.get(id.0).is_some_and(|s| *s != Status::Removed)
    }

    /// Every block's name and id, for blocks that are in the flowgraph,
    /// in id order. A name that belongs to an earlier block is skipped.
    pub(crate) fn blocks(&self) -> Vec<(String, BlockId)> {
        let mut blocks: Vec<_> = self
            .names
            .iter()
            .filter(|(_, id)| self.status[id.0] == Status::Live)
            .map(|(name, id)| (name.clone(), *id))
            .collect();
        blocks.sort_by_key(|(_, id)| *id);
        blocks
    }

    /// Queues an edit.
    pub(crate) fn push_edit(&mut self, edit: Edit) {
        self.pending.push(Pending::Edit(edit));
    }

    /// The live param `param` of block `id`, if the registry knows it.
    fn param_property(&self, id: BlockId, param: &str) -> Option<&Property> {
        self.properties.get(&Key::param(id, param))
    }

    /// Records the value a block accepted.
    pub(crate) fn commit(&mut self, id: BlockId, param: &str, value: Value) {
        let key = Key::param(id, param);
        self.record(&key, &value);
        self.properties
            .entry(key)
            .or_insert_with(Property::undeclared)
            .value = Some(value);
    }

    /// Notes a change for the hooks subscribed to it, if there are any.
    fn record(&mut self, key: &Key, value: &Value) {
        if self.subscriptions.iter().any(|s| s.key == *key) {
            self.changes.push((key.clone(), Some(value.clone())));
        }
    }

    /// Subscribes `hook` to `target`'s changes.
    pub(crate) fn subscribe(
        &mut self,
        target: Target,
        writer: Writer,
        hook: Box<Hook>,
    ) -> Result<SubscriptionId, ControlError> {
        let hook = HookFn::Change(hook);
        let key = match target {
            Target::Variable(name) => {
                self.variable_property(&name)?;
                Key::Variable(name)
            }
            Target::Param { block, param } => {
                let id = self.resolve(&block)?;
                if self.declares[id.index()] && self.param_property(id, &param).is_none() {
                    return Err(ControlError::NotTunable {
                        block: self.label(id).to_string(),
                        param,
                    });
                }
                Key::Param(id, param)
            }
        };
        Ok(self.add_subscription(key, writer, hook))
    }

    /// Subscribes `hook` to block `block` finishing.
    pub(crate) fn on_finished(
        &mut self,
        block: &BlockRef,
        writer: Writer,
        hook: Box<FinishedHook>,
    ) -> Result<SubscriptionId, ControlError> {
        let id = self.resolve(block)?;
        Ok(self.add_subscription(Key::Finished(id), writer, HookFn::Finished(hook)))
    }

    fn add_subscription(&mut self, key: Key, writer: Writer, hook: HookFn) -> SubscriptionId {
        self.next_subscription += 1;
        let id = SubscriptionId(self.next_subscription);
        self.subscriptions.push(Subscription {
            id,
            key,
            writer,
            hook: Arc::new(Mutex::new(hook)),
        });
        id
    }

    pub(crate) fn unsubscribe(&mut self, id: SubscriptionId) -> bool {
        let before = self.subscriptions.len();
        self.subscriptions.retain(|s| s.id != id);
        self.subscriptions.len() != before
    }

    pub(crate) fn clear_subscriptions(&mut self) {
        self.subscriptions.clear();
        self.changes.clear();
    }

    /// Takes the changes not yet heard, each with the hooks to run for it.
    #[allow(clippy::type_complexity)]
    fn take_changes(&mut self) -> Vec<(Event, Vec<(Writer, Arc<Mutex<HookFn>>)>)> {
        let changes = std::mem::take(&mut self.changes);
        changes
            .into_iter()
            .map(|(key, value)| {
                let hooks = self
                    .subscriptions
                    .iter()
                    .filter(|s| s.key == key)
                    .map(|s| (s.writer, s.hook.clone()))
                    .collect();
                let event = match (key, value) {
                    (Key::Variable(name), Some(value)) => Event::Change(Change {
                        target: Target::Variable(name),
                        value,
                    }),
                    (Key::Param(id, param), Some(value)) => Event::Change(Change {
                        target: Target::param(self.label(id), param),
                        value,
                    }),
                    (Key::Finished(id), _) => Event::Finished(Finished {
                        block: self.label(id).to_string(),
                        id,
                    }),
                    (_, None) => unreachable!("a change always has a value"),
                };
                (event, hooks)
            })
            .collect()
    }

    pub(crate) fn has_changes(&self) -> bool {
        !self.changes.is_empty()
    }

    pub(crate) fn drop_changes(&mut self) {
        self.changes.clear();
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
                .ok_or_else(|| invalid("only a param the block owns can be published".into()))?;
            let value = p.coerce(value).map_err(invalid)?;
            self.check_writable(id, param, Writer::Owner)?;
            value
        } else {
            value
        };
        self.commit(id, param, value);
        Ok(())
    }

    pub(crate) fn label(&self, id: BlockId) -> &str {
        &self.labels[id.index()]
    }

    pub(crate) fn resolve(&self, block: &BlockRef) -> Result<BlockId, ControlError> {
        match block {
            BlockRef::Id(id) if self.exists(*id) => Ok(*id),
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

    pub(crate) fn take_pending(&mut self) -> Vec<Pending> {
        std::mem::take(&mut self.pending)
    }

    pub(crate) fn push_error(&mut self, error: ControlError) {
        self.unpublished.push(error.to_string());
        self.errors.push(error);
    }

    pub(crate) fn take_unpublished(&mut self) -> Vec<String> {
        std::mem::take(&mut self.unpublished)
    }

    pub(crate) fn take_errors(&mut self) -> Vec<ControlError> {
        std::mem::take(&mut self.errors)
    }

    pub(crate) fn find(&self, name: &str) -> Option<BlockId> {
        self.names.get(name).copied()
    }

    /// Refuses a change to param `param` of `id` by `writer`, unless
    /// `writer` is one of its writers and it follows no variable.
    fn check_writable(&self, id: BlockId, param: &str, writer: Writer) -> Result<(), ControlError> {
        let Some(p) = self.param_property(id, param) else {
            return Ok(());
        };
        if p.follows.is_none() && p.writers.contains(writer) {
            return Ok(());
        }
        Err(ControlError::NotPermitted {
            target: format!("{}:{param}", self.label(id)),
            writer,
            allowed: p.writers,
            follows: p.follows.clone(),
        })
    }

    /// Resolves and checks a change made directly to a param (not
    /// through a variable) without applying it. A param that follows a
    /// variable, or that the block owns, can't be set this way.
    pub(crate) fn check_param(
        &self,
        block: &BlockRef,
        param: &str,
        value: Value,
        writer: Writer,
    ) -> Result<(BlockId, Value), ControlError> {
        let id = self.resolve(block)?;
        let value = self.prepare(id, param, value)?;
        self.check_writable(id, param, writer)?;
        Ok((id, value))
    }

    pub(crate) fn declare_variable(&mut self, variable: LiveVariable) -> Result<(), ControlError> {
        let LiveVariable {
            name,
            value,
            data_type,
            limits,
            writers,
            access,
        } = variable;
        let key = Key::Variable(name.clone());
        if self.properties.contains_key(&key) {
            return Err(ControlError::DuplicateVariable(name));
        }
        let mut property = Property {
            data_type: Some(data_type.unwrap_or(value.data_type()).representation()),
            limits,
            writers: Writers(writers.0 & !Writer::Owner.bit()),
            ..Property::default()
        };
        let value = property
            .coerce(value)
            .map_err(|message| ControlError::VariableType {
                variable: name.clone(),
                message,
            })?;
        if let Some(access) = access {
            let data_type = property.data_type.expect("set above");
            let slot = SharedSlot::new(data_type, &value, access).map_err(|message| {
                ControlError::VariableType {
                    variable: name.clone(),
                    message,
                }
            })?;
            property.shared = Some(slot);
        }
        property.value = Some(value);
        self.properties.insert(key, property);
        Ok(())
    }

    /// A reader for live variable `name`'s shared value.
    pub(crate) fn shared<T: ValueType + 'static>(
        &self,
        name: &str,
    ) -> Result<SharedReader<T>, ControlError> {
        let var = self.variable_property(name)?;
        let slot = var
            .shared
            .as_ref()
            .ok_or_else(|| ControlError::NotShared(name.to_string()))?;
        let data_type = var.data_type.expect("a variable's type is always known");
        slot.var
            .downcast_ref::<SharedVar<T>>()
            .map(|v| SharedReader::new(v.clone()))
            .ok_or_else(|| ControlError::VariableType {
                variable: name.to_string(),
                message: format!(
                    "it's a {data_type}, so it can't be read as a {}",
                    T::DATA_TYPE
                ),
            })
    }

    /// Who may set live variable `name`.
    pub(crate) fn variable_writers(&self, name: &str) -> Result<Writers, ControlError> {
        Ok(self.variable_property(name)?.writers)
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
        if let Some(p) = self.param_property(id, param) {
            // Following sets the param the way code would, so it must be
            // one that code or the graph may set.
            let settable =
                p.writers.contains(Writer::External) || p.writers.contains(Writer::Graph);
            if !settable || p.follows.as_deref().is_some_and(|v| v != variable) {
                return Err(ControlError::NotPermitted {
                    target: format!("{}:{param}", self.label(id)),
                    writer: Writer::Follow,
                    allowed: p.writers,
                    follows: p.follows.clone(),
                });
            }
        }
        let var = self.variable_property_mut(variable);
        if !var.followers.iter().any(|(b, p)| *b == id && p == param) {
            var.followers.push((id, param.to_string()));
        }
        self.properties
            .entry(Key::param(id, param))
            .or_insert_with(Property::undeclared)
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
        writer: Writer,
    ) -> Result<Vec<Command>, ControlError> {
        let var = self.variable_property(name)?;
        if !var.writers.contains(writer) {
            return Err(ControlError::NotPermitted {
                target: name.to_string(),
                writer,
                allowed: var.writers,
                follows: None,
            });
        }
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
        self.record(&Key::Variable(name.to_string()), &value);
        let var = self.variable_property_mut(name);
        if let Some(slot) = &var.shared {
            (slot.write)(&value);
        }
        var.value = Some(value);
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
                Key::Param(..) | Key::Finished(_) => None,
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
    /// Wakes a run waiting for something to do (see
    /// [`Flowgraph::run_until_stopped`](crate::Flowgraph::run_until_stopped)).
    wake: Condvar,
    /// Wakes the planes of a run (see [`crate::plane`]).
    pub(crate) signal: Arc<crate::plane::Signal>,
}

impl Shared {
    pub(crate) fn state(&self) -> MutexGuard<'_, State> {
        // A panic while holding the lock can't leave the state half
        // updated in a way that matters, so a poisoned lock is still
        // usable.
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Runs the hooks for every change not yet heard, once each, with the
    /// state unlocked so hooks can make changes of their own (which are
    /// queued). Returns whether there were any.
    pub(crate) fn run_hooks(self: &Arc<Self>) -> bool {
        let changes = self.state().take_changes();
        let any = !changes.is_empty();
        for (event, hooks) in changes {
            for (writer, hook) in hooks {
                let handle = Handle::new(self.clone()).as_writer(writer);
                let mut hook = hook.lock().unwrap_or_else(|e| e.into_inner());
                let (result, target) = match (&mut *hook, &event) {
                    (HookFn::Change(hook), Event::Change(change)) => {
                        (hook(change, &handle), change.target.to_string())
                    }
                    (HookFn::Finished(hook), Event::Finished(finished)) => {
                        (hook(finished, &handle), finished.block.clone())
                    }
                    _ => unreachable!("a hook only hears the events it subscribed to"),
                };
                if let Err(e) = result {
                    let error = match e {
                        e @ ControlError::HookFailed { .. } => e,
                        other => ControlError::HookFailed {
                            target,
                            message: other.to_string(),
                        },
                    };
                    self.state().push_error(error);
                }
            }
        }
        any
    }

    /// Clears a pending stop request, returning whether there was one.
    pub(crate) fn take_stop(&self) -> bool {
        self.stop.swap(false, Ordering::SeqCst)
    }

    /// Waits until a change is queued, a stop is asked for, or `timeout`
    /// passes, whichever comes first.
    pub(crate) fn wait(&self, timeout: Duration) {
        let state = self.state();
        if !state.pending.is_empty() || self.stop.load(Ordering::SeqCst) {
            return;
        }
        let _ = self.wake.wait_timeout(state, timeout);
    }

    /// Wakes a waiting run.
    pub(crate) fn wake(&self) {
        self.wake.notify_all();
        self.signal.notify();
    }

    /// Whether a stop was asked for, without clearing it.
    pub(crate) fn stop_requested(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    /// Whether the planes must pause so the flowgraph can settle: a stop
    /// was asked for, or changes, hooks or errors are waiting.
    pub(crate) fn needs_settle(&self) -> bool {
        if self.stop_requested() {
            return true;
        }
        let state = self.state();
        !state.pending.is_empty() || state.has_changes() || !state.unpublished.is_empty()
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
    writer: Writer,
}

impl fmt::Debug for Handle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Handle").finish_non_exhaustive()
    }
}

impl Handle {
    pub(crate) fn new(shared: Arc<Shared>) -> Self {
        Self {
            shared,
            writer: Writer::External,
        }
    }

    /// The same handle, making its changes as `writer`.
    pub(crate) fn as_writer(&self, writer: Writer) -> Self {
        Self {
            shared: self.shared.clone(),
            writer,
        }
    }

    /// Who this handle's changes come from: [`Writer::External`] for a
    /// handle from [`Flowgraph::handle`](crate::Flowgraph::handle), and
    /// [`Writer::Graph`] for one a block got from
    /// [`BuildContext::handle`](crate::catalog::BuildContext::handle).
    pub fn writer(&self) -> Writer {
        self.writer
    }

    /// Who may set live variable `name`.
    pub fn variable_writers(&self, name: &str) -> Result<Writers, ControlError> {
        self.shared.state().variable_writers(name)
    }

    /// Queues a change to param `param` of `block`.
    pub fn set_param(
        &self,
        block: impl Into<BlockRef>,
        param: &str,
        value: impl Into<Value>,
    ) -> Result<(), ControlError> {
        let mut state = self.shared.state();
        let (id, value) = state.check_param(&block.into(), param, value.into(), self.writer)?;
        state.pending.push(Pending::Param(Command {
            block: id,
            param: param.to_string(),
            value,
        }));
        self.shared.wake();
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
        let commands = state.update_variable(name, value.into(), self.writer)?;
        state
            .pending
            .extend(commands.into_iter().map(Pending::Param));
        self.shared.wake();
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

    /// Runs `hook` after every change to `target`, a live param or live
    /// variable, with the change and a handle for making changes of its
    /// own. Returns an id for [`Handle::unsubscribe`].
    ///
    /// Hooks run on the thread that runs the flowgraph, between rounds,
    /// once per change, after the change is applied: a param's hook when
    /// its block accepts the new value, a variable's when it's set. So no
    /// change is missed, and no block sees a value change in the middle
    /// of `work()`. A change made directly on the flowgraph (such as
    /// [`Flowgraph::set`](crate::Flowgraph::set)) runs its hooks before
    /// the call returns.
    ///
    /// Changes a hook makes through its handle are queued like any
    /// other, and applied straight after it, in the same step between
    /// rounds; their own hooks run too, up to [`HOOK_DEPTH`] rounds deep.
    /// A hook that returns an error, and a chain of hooks that runs too
    /// deep, are reported through
    /// [`Flowgraph::take_control_errors`](crate::Flowgraph::take_control_errors).
    ///
    /// The handle a hook is given makes changes as the subscribing
    /// handle does (see [`Handle::writer`]). Use it rather than a
    /// handle the hook captures: a hook kept by the flowgraph that holds
    /// a handle of its own keeps the flowgraph's shared state alive until
    /// it's unsubscribed or the flowgraph is dropped.
    ///
    /// ```
    /// use std::sync::{Arc, Mutex};
    /// use aether::blocks::Scale;
    /// use aether::control::Change;
    /// use aether::Flowgraph;
    ///
    /// let mut fg = Flowgraph::new();
    /// fg.add_kind("scale", "amp", &aether::spec::Params::new().with("gain", "1"), None).unwrap();
    /// let heard = Arc::new(Mutex::new(Vec::new()));
    /// let log = heard.clone();
    /// fg.handle()
    ///     .subscribe("amp:gain", move |change: &Change, _| {
    ///         log.lock().unwrap().push(change.value.clone());
    ///         Ok(())
    ///     })
    ///     .unwrap();
    /// fg.set("amp:gain", 2).unwrap();
    /// assert_eq!(*heard.lock().unwrap(), [aether::variable::Value::F32(2.0)]);
    /// ```
    pub fn subscribe(
        &self,
        target: impl IntoTarget,
        hook: impl FnMut(&Change, &Handle) -> Result<(), ControlError> + Send + 'static,
    ) -> Result<SubscriptionId, ControlError> {
        let target = target.into_target()?;
        self.shared
            .state()
            .subscribe(target, self.writer, Box::new(hook))
    }

    /// Stops a hook from [`Handle::subscribe`]. Returns whether it was
    /// still subscribed.
    pub fn unsubscribe(&self, id: SubscriptionId) -> bool {
        self.shared.state().unsubscribe(id)
    }

    /// A reader for live variable `name`, if it has an [`Access`]: any
    /// thread can read the variable's current value with it directly,
    /// under a lock or with one atomic load, without the flowgraph's own
    /// lock. `T` is the variable's type as Rust holds it (`String` for a
    /// `path`).
    ///
    /// ```
    /// use aether::control::LiveVariable;
    /// use aether::variable::Access;
    /// use aether::Flowgraph;
    ///
    /// let mut fg = Flowgraph::new();
    /// fg.declare_variable(LiveVariable::new("volume", 0.5_f32).access(Access::Atomic))
    ///     .unwrap();
    /// let volume = fg.handle().shared::<f32>("volume").unwrap();
    /// fg.set("volume", 0.8_f32).unwrap();
    /// assert_eq!(std::thread::spawn(move || volume.get()).join().unwrap(), 0.8);
    /// ```
    pub fn shared<T: ValueType + 'static>(
        &self,
        name: &str,
    ) -> Result<SharedReader<T>, ControlError> {
        self.shared.state().shared(name)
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
        self.shared.wake();
    }

    /// An empty [`Edit`], to fill with changes to the graph and queue
    /// with [`Handle::apply`].
    pub fn edit(&self) -> Edit {
        Edit::new(&self.shared)
    }

    /// Queues `edit`, for the scheduler to apply between rounds, all
    /// together or not at all. An edit that fails changes nothing; its
    /// error is kept for
    /// [`Flowgraph::take_control_errors`](crate::Flowgraph::take_control_errors).
    pub fn apply(&self, edit: Edit) {
        if edit.is_empty() {
            return;
        }
        self.shared.state().push_edit(edit);
        self.shared.wake();
    }

    /// Queues adding a block of catalog kind `kind` called `name`; see
    /// [`Edit::add_kind`]. Returns its id straight away, for connecting
    /// it.
    pub fn add_kind(
        &self,
        kind: &str,
        name: &str,
        params: &crate::spec::Params,
    ) -> Result<BlockId, ControlError> {
        let mut edit = self.edit();
        let id = edit.add_kind(kind, name, params)?;
        self.apply(edit);
        Ok(id)
    }

    /// Queues adding the block `make` builds; see [`Edit::add_with`].
    pub fn add_with<B: crate::Block>(
        &self,
        name: &str,
        make: impl FnOnce() -> B + Send + 'static,
    ) -> Result<BlockId, ControlError> {
        let mut edit = self.edit();
        let id = edit.add_with(name, make)?;
        self.apply(edit);
        Ok(id)
    }

    /// Queues replacing `block` with a new block of catalog kind `kind`;
    /// see [`Edit::replace_kind`].
    pub fn replace_kind(
        &self,
        block: impl Into<BlockRef>,
        kind: &str,
        params: &crate::spec::Params,
    ) -> Result<(), ControlError> {
        let mut edit = self.edit();
        edit.replace_kind(block, kind, params)?;
        self.apply(edit);
        Ok(())
    }

    /// Queues replacing `block` with the block `make` builds; see
    /// [`Edit::replace_with`].
    pub fn replace_with<B: crate::Block>(
        &self,
        block: impl Into<BlockRef>,
        make: impl FnOnce() -> B + Send + 'static,
    ) {
        let mut edit = self.edit();
        edit.replace_with(block, make);
        self.apply(edit);
    }

    /// Queues removing `block`; see [`Edit::remove`].
    pub fn remove(&self, block: impl Into<BlockRef>) {
        let mut edit = self.edit();
        edit.remove(block);
        self.apply(edit);
    }

    /// Queues connecting output `src_port` of `src` to input
    /// `dst_port` of `dst`.
    pub fn connect(
        &self,
        src: impl Into<BlockRef>,
        src_port: usize,
        dst: impl Into<BlockRef>,
        dst_port: usize,
    ) {
        let mut edit = self.edit();
        edit.connect(src, src_port, dst, dst_port);
        self.apply(edit);
    }

    /// Queues disconnecting output `src_port` of `src` from input
    /// `dst_port` of `dst`.
    pub fn disconnect(
        &self,
        src: impl Into<BlockRef>,
        src_port: usize,
        dst: impl Into<BlockRef>,
        dst_port: usize,
    ) {
        let mut edit = self.edit();
        edit.disconnect(src, src_port, dst, dst_port);
        self.apply(edit);
    }

    /// Queues connecting emitter `src_port` of `src` to listener
    /// `dst_port` of `dst`.
    pub fn connect_message(
        &self,
        src: impl Into<BlockRef>,
        src_port: usize,
        dst: impl Into<BlockRef>,
        dst_port: usize,
    ) {
        let mut edit = self.edit();
        edit.connect_message(src, src_port, dst, dst_port);
        self.apply(edit);
    }

    /// Queues disconnecting emitter `src_port` of `src` from listener
    /// `dst_port` of `dst`.
    pub fn disconnect_message(
        &self,
        src: impl Into<BlockRef>,
        src_port: usize,
        dst: impl Into<BlockRef>,
        dst_port: usize,
    ) {
        let mut edit = self.edit();
        edit.disconnect_message(src, src_port, dst, dst_port);
        self.apply(edit);
    }

    /// Queues making listener `port` of `dst` also hear what `filters`
    /// admit; see [`Flowgraph::listen`](crate::Flowgraph::listen).
    pub fn listen(
        &self,
        dst: impl Into<BlockRef>,
        port: impl Into<crate::filter::PortRef>,
        filters: impl IntoIterator<Item = crate::filter::Filter>,
    ) {
        let mut edit = self.edit();
        edit.listen(dst, port, filters);
        self.apply(edit);
    }

    /// Queues taking away what listener `port` of `dst` was made to
    /// hear; see [`Flowgraph::unlisten`](crate::Flowgraph::unlisten).
    pub fn unlisten(&self, dst: impl Into<BlockRef>, port: impl Into<crate::filter::PortRef>) {
        let mut edit = self.edit();
        edit.unlisten(dst, port);
        self.apply(edit);
    }

    /// Runs `hook` each time `block` finishes: when its `work` returns
    /// [`WorkStatus::Done`](crate::WorkStatus::Done). Like the hooks of
    /// [`Handle::subscribe`], it runs between rounds on the thread running
    /// the flowgraph, and the changes it makes through its handle are
    /// applied straight after it, so a hook can replace a source that ran
    /// out before anything downstream of it is lost:
    ///
    /// ```
    /// use aether::blocks::{VectorSink, VectorSource};
    /// use aether::Flowgraph;
    ///
    /// let mut fg = Flowgraph::new();
    /// let src = fg.add(VectorSource::new("src", vec![1.0_f32, 2.0]));
    /// let dst = fg.add(VectorSink::<f32>::new("dst"));
    /// fg.connect(src, 0, dst, 0).unwrap();
    ///
    /// // When the first source runs out, swap in a second, once.
    /// let mut swapped = false;
    /// fg.handle()
    ///     .on_finished("src", move |_, handle| {
    ///         if !std::mem::replace(&mut swapped, true) {
    ///             handle.replace_with("src", || VectorSource::new("src", vec![3.0_f32]));
    ///         }
    ///         Ok(())
    ///     })
    ///     .unwrap();
    ///
    /// fg.run();
    /// assert_eq!(fg.get::<VectorSink<f32>>(dst).unwrap().data(), &[1.0, 2.0, 3.0]);
    /// ```
    pub fn on_finished(
        &self,
        block: impl Into<BlockRef>,
        hook: impl FnMut(&Finished, &Handle) -> Result<(), ControlError> + Send + 'static,
    ) -> Result<SubscriptionId, ControlError> {
        self.shared
            .state()
            .on_finished(&block.into(), self.writer, Box::new(hook))
    }

    /// Records an error for
    /// [`Flowgraph::take_control_errors`](crate::Flowgraph::take_control_errors),
    /// for changes made by blocks, which have nowhere to return one.
    pub fn report_error(&self, error: ControlError) {
        self.shared.state().push_error(error);
    }
}
