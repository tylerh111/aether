//! The block catalog: a machine-readable description of every block
//! kind that a spec file (and so the GUI) can create.
//!
//! Each [`BlockDescriptor`] records a kind's name, category, docs, the
//! params it accepts (with their [`DataType`], default, and docs), and
//! its typed data and message ports. It also holds the function that
//! builds the block. The spec loader builds every block through
//! [`find`], so a descriptor can't drift from what actually loads:
//! adding a block kind means adding one entry to `builtin.rs`, and
//! every consumer (spec files, `aether-studio`, anything reading
//! [`to_json`]) picks it up automatically.
//!
//! ```
//! let scale = aether::catalog::find("scale").unwrap();
//! assert_eq!(scale.category(), aether::catalog::Category::Transform);
//! assert_eq!(scale.params()[0].name(), "gain");
//! assert_eq!(scale.inputs()[0].type_name(), "f32");
//! assert_eq!(aether::catalog::short_type_name("alloc::vec::Vec<alloc::string::String>"), "Vec<String>");
//! ```
//!
//! The structural kinds `entry`, `exit`, and `scope_ref` are part of the
//! spec language rather than real blocks, so they are described
//! separately by [`STRUCTURAL_KINDS`].

mod builtin;
mod context;

use std::any::type_name;
use std::sync::OnceLock;

use serde::Serialize;

use crate::Block;
use crate::control::{ParamError, Writer, Writers};
use crate::spec::{LoadError, Params};
use crate::variable::{DataType, Limits, Value, limits};

pub use context::BuildContext;
pub(crate) use context::Control;

/// Which role a block kind plays in a flowgraph.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    /// No inputs; produces data.
    Source,
    /// Has inputs and outputs.
    Transform,
    /// No outputs; consumes data or messages.
    Sink,
}

impl Category {
    /// Every category, in display order.
    pub const ALL: [Category; 3] = [Category::Source, Category::Transform, Category::Sink];

    /// A human-readable name.
    pub fn label(&self) -> &'static str {
        match self {
            Category::Source => "Sources",
            Category::Transform => "Transforms",
            Category::Sink => "Sinks",
        }
    }
}

/// One param a block kind accepts.
///
/// A param has a [`DataType`], the same set of types variables have, so
/// a `$name` reference can feed any param. It may also carry constraints
/// ([`ParamDescriptor::at_least`], [`ParamDescriptor::at_most`],
/// [`ParamDescriptor::one_of`]), which are checked wherever a value
/// arrives: in a spec, at load time, and when it changes while running.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ParamDescriptor {
    name: &'static str,
    #[serde(rename = "type")]
    data_type: DataType,
    required: bool,
    default: &'static str,
    doc: &'static str,
    live: bool,
    /// Who may set it while running; empty unless live.
    #[serde(skip_serializing_if = "no_writers")]
    writers: Writers,
    #[serde(skip_serializing_if = "Option::is_none")]
    min: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max: Option<f64>,
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    choices: &'static [&'static str],
}

impl ParamDescriptor {
    /// A param that must be given. `suggested` is the value a front end
    /// pre-fills when it creates a new block of this kind.
    pub const fn required(
        name: &'static str,
        data_type: DataType,
        suggested: &'static str,
        doc: &'static str,
    ) -> Self {
        Self {
            name,
            data_type,
            required: true,
            default: suggested,
            doc,
            live: false,
            writers: Writers::NONE,
            min: None,
            max: None,
            choices: &[],
        }
    }

    /// A param that falls back to `default` when it is left out.
    pub const fn optional(
        name: &'static str,
        data_type: DataType,
        default: &'static str,
        doc: &'static str,
    ) -> Self {
        let mut p = Self::required(name, data_type, default, doc);
        p.required = false;
        p
    }

    pub fn name(&self) -> &'static str {
        self.name
    }

    pub fn data_type(&self) -> DataType {
        self.data_type
    }

    pub fn is_required(&self) -> bool {
        self.required
    }

    /// For an optional param, the value used when it is left out. For a
    /// required param, a suggested starting value.
    pub fn default(&self) -> &'static str {
        self.default
    }

    pub fn doc(&self) -> &'static str {
        self.doc
    }

    /// Marks the param as changeable while the block runs, by code and
    /// by blocks in the flowgraph ([`Writers::LIVE`]). The block's
    /// [`crate::Block::set_param`] must accept it; the catalog tests
    /// check that it does, and that it refuses every param not marked
    /// live.
    pub const fn live(self) -> Self {
        self.writers(Writers::LIVE)
    }

    /// Whether the param can change while the block runs (see
    /// [`crate::control`]): whether it has any writers.
    pub fn is_live(&self) -> bool {
        self.live
    }

    /// Marks a live param as one the block changes itself (an automatic
    /// gain, say): [`Writers::OWNER`]. Its current value can be read
    /// while running, but not set from outside or bound to a variable.
    /// The block publishes each new value with
    /// [`Handle::publish_param`](crate::control::Handle::publish_param).
    pub const fn owned(self) -> Self {
        self.writers(Writers::OWNER)
    }

    /// Whether the block changes this param itself (see
    /// [`ParamDescriptor::owned`]).
    pub fn is_owned(&self) -> bool {
        self.writers.contains(Writer::Owner)
    }

    /// Marks the param as live, settable by exactly `writers`; for
    /// example [`Writers::EXTERNAL`] for a param only code may change.
    /// [`ParamDescriptor::live`] and [`ParamDescriptor::owned`] are
    /// shorthand for the common sets. A param whose writers include
    /// [`Writer::External`] or [`Writer::Graph`] must be accepted by the
    /// block's [`crate::Block::set_param`], and only such a param can
    /// follow a variable.
    pub const fn writers(mut self, writers: Writers) -> Self {
        self.live = !writers.is_empty();
        self.writers = writers;
        self
    }

    /// Who may set the param while running; empty unless it's live.
    pub fn writable_by(&self) -> Writers {
        self.writers
    }

    /// Whether code or blocks in the flowgraph may set it: whether the
    /// block's [`crate::Block::set_param`] must accept it.
    pub fn is_settable(&self) -> bool {
        self.writers.contains(Writer::External) || self.writers.contains(Writer::Graph)
    }

    /// Requires a number (or every number in a list) to be at least
    /// `min`.
    pub const fn at_least(mut self, min: f64) -> Self {
        self.min = Some(min);
        self
    }

    /// Requires a number (or every number in a list) to be at most
    /// `max`.
    pub const fn at_most(mut self, max: f64) -> Self {
        self.max = Some(max);
        self
    }

    /// Requires a string to be one of `choices`.
    pub const fn one_of(mut self, choices: &'static [&'static str]) -> Self {
        self.choices = choices;
        self
    }

    /// The smallest allowed number, if there is a limit.
    pub fn min(&self) -> Option<f64> {
        self.min
    }

    /// The largest allowed number, if there is a limit.
    pub fn max(&self) -> Option<f64> {
        self.max
    }

    /// The allowed strings, or empty for any.
    pub fn choices(&self) -> &'static [&'static str] {
        self.choices
    }

    /// The constraints as short text, such as `≥ 1` or `one of: a, b`,
    /// or empty if there are none.
    pub fn constraint_text(&self) -> String {
        limits::text(self.min, self.max, self.choices)
    }

    /// The constraints as [`Limits`].
    pub fn limits(&self) -> Limits {
        Limits {
            min: self.min,
            max: self.max,
            choices: self.choices.iter().map(|c| c.to_string()).collect(),
        }
    }

    /// Checks `value`, already of this param's type, against the
    /// constraints.
    pub fn check(&self, value: &Value) -> Result<(), String> {
        limits::check(self.min, self.max, self.choices, value)
    }

    /// Converts `value` to this param's type (see [`Value::coerce`]) and
    /// checks it against the constraints.
    pub fn coerce(&self, value: &Value) -> Result<Value, String> {
        let value = value.coerce(self.data_type)?;
        self.check(&value)?;
        Ok(value)
    }

    /// Parses `text` as this param's type and checks it against the
    /// constraints. A `$name` variable reference is not a literal and is
    /// not accepted here.
    pub fn parse(&self, text: &str) -> Result<Value, String> {
        let value = Value::parse(self.data_type, text)?;
        self.check(&value)?;
        Ok(value)
    }

    /// [`ParamDescriptor::parse`], keeping only whether it succeeded.
    pub fn validate_literal(&self, text: &str) -> Result<(), String> {
        self.parse(text).map(drop)
    }
}

/// One port of a block kind: its item (or message) type, an optional
/// label, and its channel if it isn't its flow's default (`data` or
/// `messages`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PortDescriptor {
    #[serde(rename = "type")]
    type_name: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    label: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    channel: Option<&'static str>,
}

impl PortDescriptor {
    /// A port carrying `T`.
    pub fn of<T: 'static>(label: Option<&'static str>) -> Self {
        Self {
            type_name: type_name::<T>(),
            label,
            channel: None,
        }
    }

    /// The port, on `channel` instead of its flow's default.
    pub fn on(mut self, channel: &'static str) -> Self {
        self.channel = Some(channel);
        self
    }

    /// The channel the port is on, if not its flow's default.
    pub fn channel(&self) -> Option<&'static str> {
        self.channel
    }

    /// The item (or message) type's full name, exactly as the runtime
    /// port reports it with [`crate::InputPort::type_name`]. Two ports can
    /// be connected only if these are equal.
    pub fn type_name(&self) -> &'static str {
        self.type_name
    }

    /// The type name without module paths (`String`, `Vec<f32>`), for
    /// display.
    pub fn short_type_name(&self) -> String {
        short_type_name(self.type_name)
    }

    pub fn label(&self) -> Option<&'static str> {
        self.label
    }
}

/// Shortens a full type path (`alloc::vec::Vec<alloc::string::String>`)
/// to the name a user would write (`Vec<String>`).
pub fn short_type_name(full: &str) -> String {
    let mut out = String::new();
    let mut segment = String::new();
    for ch in full.chars() {
        if ch.is_alphanumeric() || ch == '_' {
            segment.push(ch);
        } else if ch == ':' {
            segment.clear();
        } else {
            out.push_str(&segment);
            segment.clear();
            out.push(ch);
        }
    }
    out.push_str(&segment);
    out
}

/// The function that builds a block from its resolved params.
pub type BuildFn = fn(&BuildContext) -> Result<Box<dyn Block>, LoadError>;

/// Everything known about one block kind. See the [module docs](self).
#[derive(Clone, Serialize)]
pub struct BlockDescriptor {
    kind: &'static str,
    category: Category,
    summary: &'static str,
    params: Vec<ParamDescriptor>,
    inputs: Vec<PortDescriptor>,
    outputs: Vec<PortDescriptor>,
    listeners: Vec<PortDescriptor>,
    emitters: Vec<PortDescriptor>,
    /// Whether building the block touches the outside world (opens a
    /// file, connects a socket). Such kinds can't be built just to
    /// inspect them.
    opens_resources: bool,
    #[serde(skip)]
    build: BuildFn,
}

impl std::fmt::Debug for BlockDescriptor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BlockDescriptor")
            .field("kind", &self.kind)
            .field("category", &self.category)
            .field("params", &self.params)
            .field("inputs", &self.inputs)
            .field("outputs", &self.outputs)
            .field("listeners", &self.listeners)
            .field("emitters", &self.emitters)
            .finish_non_exhaustive()
    }
}

impl BlockDescriptor {
    /// Starts describing a block kind. Add params and ports with the
    /// builder methods, then [`BlockDescriptor::build_with`].
    pub fn new(kind: &'static str, category: Category, summary: &'static str) -> Self {
        Self {
            kind,
            category,
            summary,
            params: Vec::new(),
            inputs: Vec::new(),
            outputs: Vec::new(),
            listeners: Vec::new(),
            emitters: Vec::new(),
            opens_resources: false,
            build: |ctx| {
                Err(LoadError::BlockIo {
                    id: ctx.full_id().to_string(),
                    message: "block kind has no build function".to_string(),
                })
            },
        }
    }

    /// Adds every param in `params`, in order: for example the list a
    /// block's `#[derive(Params)]` generates.
    pub fn with_params(mut self, params: impl IntoIterator<Item = ParamDescriptor>) -> Self {
        self.params.extend(params);
        self
    }

    pub fn param(mut self, param: ParamDescriptor) -> Self {
        self.params.push(param);
        self
    }

    pub fn input<T: 'static>(mut self) -> Self {
        self.inputs.push(PortDescriptor::of::<T>(None));
        self
    }

    pub fn input_labeled<T: 'static>(mut self, label: &'static str) -> Self {
        self.inputs.push(PortDescriptor::of::<T>(Some(label)));
        self
    }

    pub fn output<T: 'static>(mut self) -> Self {
        self.outputs.push(PortDescriptor::of::<T>(None));
        self
    }

    pub fn output_labeled<T: 'static>(mut self, label: &'static str) -> Self {
        self.outputs.push(PortDescriptor::of::<T>(Some(label)));
        self
    }

    pub fn listener<M: 'static>(mut self) -> Self {
        self.listeners.push(PortDescriptor::of::<M>(None));
        self
    }

    pub fn emitter<M: 'static>(mut self) -> Self {
        self.emitters.push(PortDescriptor::of::<M>(None));
        self
    }

    /// A listener on indirect channel `channel` instead of `messages`.
    pub fn listener_on<M: 'static>(mut self, channel: &'static str) -> Self {
        self.listeners
            .push(PortDescriptor::of::<M>(None).on(channel));
        self
    }

    /// An emitter on indirect channel `channel` instead of `messages`.
    pub fn emitter_on<M: 'static>(mut self, channel: &'static str) -> Self {
        self.emitters
            .push(PortDescriptor::of::<M>(None).on(channel));
        self
    }

    /// Marks the kind as touching the outside world when built.
    pub fn opens_resources(mut self) -> Self {
        self.opens_resources = true;
        self
    }

    pub fn build_with(mut self, build: BuildFn) -> Self {
        self.build = build;
        self
    }

    /// The `type` string used in spec files.
    pub fn kind(&self) -> &'static str {
        self.kind
    }

    pub fn category(&self) -> Category {
        self.category
    }

    /// A one-line description.
    pub fn summary(&self) -> &'static str {
        self.summary
    }

    pub fn params(&self) -> &[ParamDescriptor] {
        &self.params
    }

    /// The param called `name`, if this kind accepts one.
    pub fn param_named(&self, name: &str) -> Option<&ParamDescriptor> {
        self.params.iter().find(|p| p.name == name)
    }

    pub fn inputs(&self) -> &[PortDescriptor] {
        &self.inputs
    }

    pub fn outputs(&self) -> &[PortDescriptor] {
        &self.outputs
    }

    pub fn listeners(&self) -> &[PortDescriptor] {
        &self.listeners
    }

    pub fn emitters(&self) -> &[PortDescriptor] {
        &self.emitters
    }

    pub fn is_opens_resources(&self) -> bool {
        self.opens_resources
    }

    /// Builds a block of this kind. Spec loading calls this; you
    /// normally don't need to.
    pub fn build(&self, ctx: &BuildContext) -> Result<Box<dyn Block>, LoadError> {
        (self.build)(ctx)
    }

    /// Builds a block of this kind called `name` from `params`, outside
    /// any spec file: the entry point for code (and language bindings)
    /// that create catalog blocks directly. A param the kind doesn't
    /// declare is rejected with [`LoadError::UnknownParam`]. There are no
    /// variables, so a `$name` value is a [`LoadError::UnknownVariable`].
    ///
    /// ```
    /// use aether::spec::Params;
    ///
    /// let scale = aether::catalog::find("scale").unwrap();
    /// let block = scale.instantiate("gain", &Params::new().with("gain", "0.5"), None).unwrap();
    /// assert_eq!(block.name(), "gain");
    /// assert!(scale.instantiate("gain", &Params::new().with("gian", "0.5"), None).is_err());
    /// ```
    pub fn instantiate(
        &self,
        name: &str,
        params: &Params,
        message_capacity: Option<usize>,
    ) -> Result<Box<dyn Block>, LoadError> {
        self.instantiate_with(name, name, params, &|_| None, message_capacity, None)
            .map(|built| built.block)
    }

    /// [`BlockDescriptor::instantiate`] with a dotted `full_id` for error
    /// messages and a `lookup` for `$name` variables. Also returns the
    /// starting value of every live param, for the flowgraph's registry.
    pub(crate) fn instantiate_with(
        &self,
        name: &str,
        full_id: &str,
        params: &Params,
        lookup: &dyn Fn(&str) -> Option<Value>,
        message_capacity: Option<usize>,
        control: Option<Control<'_>>,
    ) -> Result<Built<'_>, LoadError> {
        if let Some((param, _)) = params.iter().find(|(p, _)| self.param_named(p).is_none()) {
            return Err(LoadError::UnknownParam {
                id: full_id.to_string(),
                kind: self.kind.to_string(),
                param: param.to_string(),
            });
        }
        let mut ctx = BuildContext::new(name, full_id, self, params, lookup, message_capacity);
        if let Some(control) = control {
            ctx = ctx.with_control(control);
        }
        let block = self.build(&ctx)?;
        // The build succeeded, so every param it read resolves.
        let live = self
            .params
            .iter()
            .filter(|p| p.is_live())
            .filter_map(|p| Some((p.name(), ctx.value(p.name()).ok()?)))
            .collect();
        Ok(Built {
            block,
            descriptor: self,
            live,
        })
    }
}

/// A block that declares its params, so a flowgraph can check changes
/// to them and report their values (see
/// [`Flowgraph::add_tunable`](crate::Flowgraph::add_tunable)), and a
/// catalog entry can list them ([`BlockDescriptor::with_params`]).
///
/// Implement it with `#[derive(BlockParams)]` from the `aether-derive`
/// crate, then forward [`Block::set_param`] to
/// [`BlockParams::apply_param`]:
///
/// ```ignore
/// fn set_param(&mut self, name: &str, value: &Value) -> Result<(), ParamError> {
///     self.apply_param(name, value)
/// }
/// ```
pub trait BlockParams {
    /// Every param the block has, in order.
    fn param_descriptors() -> Vec<ParamDescriptor>
    where
        Self: Sized;

    /// The current value of param `name`, or `None` if there's no such
    /// param.
    fn param_value(&self, name: &str) -> Option<Value>;

    /// Changes live param `name`: converts `value` to the param's type,
    /// checks it against the param's limits, and stores it. Refuses a
    /// param that isn't live (or is owned) with [`ParamError::Unknown`].
    fn apply_param(&mut self, name: &str, value: &Value) -> Result<(), ParamError>;

    /// Sets every param from `ctx`, for a catalog entry's build function.
    fn read_params(&mut self, ctx: &BuildContext) -> Result<(), LoadError>;
}

/// A block built from a catalog entry, with what the flowgraph's
/// registry needs to know about it.
pub(crate) struct Built<'a> {
    pub(crate) block: Box<dyn Block>,
    pub(crate) descriptor: &'a BlockDescriptor,
    /// The starting value of each live param.
    pub(crate) live: Vec<(&'static str, Value)>,
}

/// Every block kind a spec file can use, in display order.
pub fn blocks() -> &'static [BlockDescriptor] {
    static CATALOG: OnceLock<Vec<BlockDescriptor>> = OnceLock::new();
    CATALOG.get_or_init(builtin::descriptors)
}

/// The descriptor for block kind `kind`, if there is one.
pub fn find(kind: &str) -> Option<&'static BlockDescriptor> {
    blocks().iter().find(|d| d.kind == kind)
}

/// Builds a block of kind `kind` called `name`; see
/// [`BlockDescriptor::instantiate`]. An unknown kind is a
/// [`LoadError::UnknownBlockKind`].
pub fn instantiate(
    kind: &str,
    name: &str,
    params: &Params,
    message_capacity: Option<usize>,
) -> Result<Box<dyn Block>, LoadError> {
    find(kind)
        .ok_or_else(|| LoadError::UnknownBlockKind {
            id: name.to_string(),
            kind: kind.to_string(),
        })?
        .instantiate(name, params, message_capacity)
}

/// A spec-language construct that is not a real block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct StructuralKind {
    pub kind: &'static str,
    pub summary: &'static str,
}

/// The `entry`, `exit`, and `scope_ref` kinds. See the [`crate::spec`]
/// module docs for how they work.
pub const STRUCTURAL_KINDS: [StructuralKind; 3] = [
    StructuralKind {
        kind: crate::spec::ENTRY_KIND,
        summary: "Where data enters a scope. Becomes one input port of every scope_ref to it.",
    },
    StructuralKind {
        kind: crate::spec::EXIT_KIND,
        summary: "Where data leaves a scope. Becomes one output port of every scope_ref to it.",
    },
    StructuralKind {
        kind: crate::spec::SCOPE_REF_KIND,
        summary: "Instantiates a scope definition, with optional variable overrides.",
    },
];

/// The whole catalog as JSON: every block kind and the structural kinds.
/// Useful for front ends that aren't written in Rust.
pub fn to_json() -> String {
    #[derive(Serialize)]
    struct Catalog {
        version: &'static str,
        blocks: &'static [BlockDescriptor],
        structural: &'static [StructuralKind],
        variable_types: Vec<&'static str>,
    }
    serde_json::to_string_pretty(&Catalog {
        version: crate::spec::LIBRARY_VERSION,
        blocks: blocks(),
        structural: &STRUCTURAL_KINDS,
        variable_types: DataType::ALL.iter().map(DataType::name).collect(),
    })
    .expect("catalog is always serializable")
}

fn no_writers(writers: &Writers) -> bool {
    writers.is_empty()
}
