//! Loading a [`Flowgraph`] from a data file (JSON, TOML, or XML) instead
//! of building it in code.
//!
//! A spec file has a small header plus a single root [`ScopeSpec`]:
//!
//! ```json
//! {
//!   "version": "0.0.0",
//!   "name": "vector_pipeline",
//!   "description": "doubles a list of integers",
//!   "author": "you",
//!   "scope": {
//!     "id": "global",
//!     "blocks": [
//!       { "id": "src", "type": "vector_source_i32", "params": { "items_i32": [1, 2, 3] } },
//!       { "id": "dst", "type": "vector_sink_i32" }
//!     ],
//!     "connections": [
//!       { "from_block": "src", "to_block": "dst" }
//!     ]
//!   }
//! }
//! ```
//!
//! `version` must match this build of Aether's own crate version (see
//! [`LoadError::VersionMismatch`]); `name` is required, `description` /
//! `author` / `license` are not.
//!
//! Only blocks that can be fully described by data — not the closure-based
//! [`crate::blocks::Map`] — can be loaded this way. The supported `type`
//! values are listed on [`build_block`].
//!
//! `from_port` / `to_port` default to `0`, which covers every sample
//! block with a single input/output; blocks with more than one, like
//! [`crate::blocks::Add`], use them to pick which. An output may appear
//! as `from_block` in more than one connection — every one of them
//! receives a copy of everything it produces.
//!
//! A scope can declare named [`variable::Variable`](crate::variable::Variable)s
//! with an explicit primitive [`DataType`](crate::variable::DataType), and
//! scalar block params can reference one by name with a `$` prefix
//! instead of embedding a literal:
//!
//! ```json
//! {
//!   "variables": [
//!     { "id": "gain_var", "type": "f32", "value": "0.5" }
//!   ],
//!   "blocks": [
//!     { "id": "src", "type": "vector_source_f32", "params": { "items_f32": [1.0, 2.0] } },
//!     { "id": "gain", "type": "scale", "params": { "gain": "$gain_var" } },
//!     { "id": "dst", "type": "vector_sink_f32" }
//!   ],
//!   "connections": [
//!     { "from_block": "src", "to_block": "gain" },
//!     { "from_block": "gain", "to_block": "dst" }
//!   ]
//! }
//! ```
//!
//! # Scopes
//!
//! Every [`ScopeSpec`] — the root `scope`, or one nested in a `scopes`
//! list — has an `id` (aliased to `name`), a `settings` object (reserved
//! for future per-scope configuration; currently always empty), its own
//! `variables`, `blocks`, `connections`, a recursive `scopes` list of
//! child scope definitions, and a `flows` list (reserved for splitting
//! richer information out of `connections`; currently unused).
//!
//! A scope's `blocks` can instantiate any scope visible to it — one
//! defined in its own `scopes`, or in an ancestor's — any number of
//! times with a `scope_ref` block naming it. Each instantiation gets
//! fresh copies of the scope's blocks and its own set of variables,
//! seeded by (but never sharing storage with) the variables visible at
//! the reference site; a `scope_ref` may override any of the scope's
//! variable *values* (not its declared type) via
//! `params.variable_overrides`.
//!
//! Variable lookup (`$name`) and `scope_ref` lookup both walk outward
//! through enclosing scopes — a block can use a variable (or reference a
//! scope) declared anywhere above it, with a closer declaration shadowing
//! a farther one of the same name. **Blocks are not inherited this way**:
//! a scope's `connections` can only address blocks declared in that same
//! scope (or one of its own `scope_ref`s) — never a block declared in an
//! enclosing scope.
//!
//! Within a scope, `entry` and `exit` blocks mark where data crosses the
//! scope boundary — one input port and one output port of the scope,
//! respectively, in the order they're declared. They are *virtual*: they
//! are never constructed as real blocks and add no runtime overhead.
//! Each `entry`/`exit` must have exactly one internal connection (an
//! entry's single outgoing edge, an exit's single incoming edge) to a
//! concrete block — data cannot skip the boundary by connecting an
//! outside block straight to an inside one, and an entry cannot connect
//! straight through to an exit. Connections outside the scope address
//! its ports the same way they address any other block's: `from_port` /
//! `to_port` select the `scope_ref`'s Nth exit / entry.
//!
//! ```json
//! {
//!   "version": "0.0.0",
//!   "name": "doubler",
//!   "scope": {
//!     "id": "global",
//!     "scopes": [
//!       {
//!         "id": "double_it",
//!         "variables": [{ "id": "factor", "type": "f32", "value": "2.0" }],
//!         "blocks": [
//!           { "id": "in", "type": "entry" },
//!           { "id": "mul", "type": "scale", "params": { "gain": "$factor" } },
//!           { "id": "out", "type": "exit" }
//!         ],
//!         "connections": [
//!           { "from_block": "in", "to_block": "mul" },
//!           { "from_block": "mul", "to_block": "out" }
//!         ]
//!       }
//!     ],
//!     "blocks": [
//!       { "id": "src", "type": "vector_source_f32", "params": { "items_f32": [1.0, 2.0] } },
//!       { "id": "stage", "type": "scope_ref", "params": { "scope": "double_it" } },
//!       { "id": "dst", "type": "vector_sink_f32" }
//!     ],
//!     "connections": [
//!       { "from_block": "src", "to_block": "stage" },
//!       { "from_block": "stage", "to_block": "dst" }
//!     ]
//!   }
//! }
//! ```
//!
//! Blocks and variables nested inside a scope instance are still
//! reachable from a [`LoadedFlowgraph`] with a dotted path, e.g.
//! `loaded.get::<VectorSink<f32>>("stage.capture")` or
//! `loaded.variable("stage.factor")`.
//!
//! [`from_json`], [`from_toml`], [`from_xml`], and [`from_file`] all
//! return a [`LoadedFlowgraph`], which keeps the mapping from each
//! block's spec-file `id` to its runtime [`BlockId`] so you can pull
//! results back out by name after [`LoadedFlowgraph::run`]:
//!
//! ```
//! use aether::blocks::VectorSink;
//!
//! let spec = r#"{
//!     "version": "0.0.0",
//!     "name": "vector_pipeline",
//!     "scope": {
//!         "id": "global",
//!         "blocks": [
//!             { "id": "src", "type": "vector_source_i32", "params": { "items_i32": [1, 2, 3] } },
//!             { "id": "dst", "type": "vector_sink_i32" }
//!         ],
//!         "connections": [{ "from_block": "src", "to_block": "dst" }]
//!     }
//! }"#;
//!
//! let mut loaded = aether::spec::from_json(spec).unwrap();
//! loaded.run();
//! assert_eq!(loaded.get::<VectorSink<i32>>("dst").unwrap().data(), &[1, 2, 3]);
//! ```

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::Path;

use serde::Deserialize;

use crate::blocks::{Add, MovingAverage, PrintSink, Scale, SignalSource, VectorSink, VectorSource};
use crate::flowgraph::{BlockId, ConnectError};
use crate::variable::{DataType, Value, Variable};
use crate::{Block, Flowgraph};

/// This build of Aether's own crate version; a spec's `version` field
/// must match it exactly (see [`LoadError::VersionMismatch`]).
pub const LIBRARY_VERSION: &str = env!("CARGO_PKG_VERSION");

/// The top-level shape of a flowgraph spec file, shared by all three
/// supported formats.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct FlowgraphSpec {
    /// Must equal [`LIBRARY_VERSION`].
    pub version: String,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub license: Option<String>,
    /// The global scope: every top-level block, variable, connection,
    /// and nested scope definition lives here.
    pub scope: ScopeSpec,
}

/// One variable to declare, identified within its scope by `id`. `type`
/// must be one of [`DataType`]'s primitives; `value` is parsed according
/// to it.
#[derive(Debug, Deserialize)]
pub struct VariableSpec {
    pub id: String,
    #[serde(rename = "type")]
    pub data_type: String,
    pub value: String,
}

/// Reserved for future per-scope configuration (e.g. a threading model
/// or buffer sizes). Has no fields today; a scope may omit `settings`
/// entirely, and any fields present are ignored rather than rejected, so
/// old specs stay loadable as this grows.
#[derive(Debug, Default, Deserialize)]
pub struct Settings {}

/// Reserved for splitting richer information out of a scope's
/// `connections` (e.g. a named or grouped signal path spanning several
/// connections) without a breaking schema change. Loaded but currently
/// unused by [`build_block`] or the scheduler.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct FlowSpec {
    pub id: String,
    #[serde(default)]
    pub description: Option<String>,
}

/// A scope: a named collection of variables, blocks, connections, and
/// nested child scopes. See the module docs for how visibility works
/// across nesting and how a scope is instantiated with a `scope_ref`
/// block.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ScopeSpec {
    #[serde(alias = "name")]
    pub id: String,
    #[serde(default)]
    pub settings: Settings,
    #[serde(default)]
    pub variables: Vec<VariableSpec>,
    #[serde(default)]
    pub blocks: Vec<BlockSpec>,
    #[serde(default)]
    pub connections: Vec<ConnectionSpec>,
    #[serde(default)]
    pub flows: Vec<FlowSpec>,
    #[serde(default)]
    pub scopes: Vec<ScopeSpec>,
}

/// One block to construct, identified within its scope by `id`. `type`
/// is either a concrete block kind (see [`build_block`]), `"entry"` /
/// `"exit"` (only valid inside a non-root [`ScopeSpec`]), or
/// `"scope_ref"` (see the module docs).
#[derive(Debug, Deserialize)]
pub struct BlockSpec {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub params: Params,
}

/// Constructor parameters for every supported block kind, flattened into
/// one struct so the same shape deserializes uniformly from JSON, TOML,
/// and XML. Each block kind only reads the fields it needs; see
/// [`build_block`] for which fields are required by which kind.
///
/// `items_i32` / `items_f32` are literal arrays only. The scalar fields
/// are text: either a literal (`"0.5"`) parsed according to the field,
/// or `"$name"` referencing a visible [`VariableSpec`]. `scope` and
/// `variable_overrides` configure a `scope_ref` block (see the module
/// docs).
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct Params {
    pub items_i32: Option<Vec<i32>>,
    pub items_f32: Option<Vec<f32>>,
    pub frequency_hz: Option<String>,
    pub sample_rate_hz: Option<String>,
    pub amplitude: Option<String>,
    pub num_samples: Option<String>,
    pub gain: Option<String>,
    pub window: Option<String>,
    pub scope: Option<String>,
    #[serde(default)]
    pub variable_overrides: Vec<VariableOverrideSpec>,
}

/// Overrides the *value* (not the declared type) of one of a scope's own
/// variables, for one `scope_ref` instantiation.
#[derive(Debug, Deserialize)]
pub struct VariableOverrideSpec {
    pub id: String,
    pub value: String,
}

/// One edge, from output port `from_port` of block `from_block` to input
/// port `to_port` of block `to_block`. If either endpoint is a
/// `scope_ref` block, the port indices select its Nth exit / entry (in
/// declaration order) instead. `from_block` may appear in more than one
/// connection: every one of them receives a copy of what it produces.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ConnectionSpec {
    pub from_block: String,
    #[serde(default)]
    pub from_port: usize,
    pub to_block: String,
    #[serde(default)]
    pub to_port: usize,
}

/// A [`Flowgraph`] built from a spec file, its header metadata, and the
/// mapping from each block's (possibly dotted, for scope-nested blocks)
/// spec-file `id` to its runtime [`BlockId`] so results can be retrieved
/// by the same name used in the file.
#[derive(Debug)]
pub struct LoadedFlowgraph {
    pub flowgraph: Flowgraph,
    pub name: String,
    pub description: Option<String>,
    pub author: Option<String>,
    pub license: Option<String>,
    block_ids: HashMap<String, BlockId>,
    variables: HashMap<String, Value>,
}

impl LoadedFlowgraph {
    /// Runs the underlying flowgraph to completion. Shorthand for
    /// `self.flowgraph.run()`.
    pub fn run(&mut self) {
        self.flowgraph.run();
    }

    /// The runtime [`BlockId`] of the block that was declared with the
    /// given spec-file `id`, if any. For a block nested inside a scope
    /// instance, `id` is the dotted path, e.g. `"stage.capture"`.
    pub fn block_id(&self, id: &str) -> Option<BlockId> {
        self.block_ids.get(id).copied()
    }

    /// The resolved value of the variable declared with the given
    /// spec-file `id`, if any. For a variable declared inside a scope
    /// instance, `id` is the dotted path, e.g. `"stage.factor"`.
    pub fn variable(&self, id: &str) -> Option<&Value> {
        self.variables.get(id)
    }

    /// Recovers a shared reference to the concrete block declared with
    /// the given spec-file `id`, if `T` matches the type it was
    /// constructed as.
    pub fn get<T: Block>(&self, id: &str) -> Option<&T> {
        self.flowgraph.get::<T>(self.block_id(id)?)
    }

    /// Recovers a mutable reference to the concrete block declared with
    /// the given spec-file `id`, if `T` matches the type it was
    /// constructed as.
    pub fn get_mut<T: Block>(&mut self, id: &str) -> Option<&mut T> {
        let block_id = self.block_id(id)?;
        self.flowgraph.get_mut::<T>(block_id)
    }
}

/// Everything that can go wrong turning a spec file into a running
/// [`Flowgraph`].
#[derive(Debug)]
pub enum LoadError {
    /// The file contents were not valid JSON/TOML/XML, or didn't match
    /// the expected spec shape.
    Parse(String),
    /// The spec file could not be read from disk.
    Io(String),
    /// [`from_file`] couldn't tell which format to parse from the file
    /// extension.
    UnsupportedExtension(String),
    /// The spec's `version` didn't match [`LIBRARY_VERSION`].
    VersionMismatch { expected: String, found: String },
    /// A block's `type` didn't match any of the kinds [`build_block`]
    /// knows how to construct.
    UnknownBlockKind { id: String, kind: String },
    /// A block was missing a `params` field its `type` requires.
    MissingParam { id: String, param: &'static str },
    /// A block's param text wasn't a valid literal for the field's type.
    InvalidParamValue {
        id: String,
        param: &'static str,
        message: String,
    },
    /// Two blocks at the same nesting level used the same `id`.
    DuplicateBlockId(String),
    /// A connection referenced a block `id` that no `blocks` entry at
    /// that nesting level defined.
    UnknownBlockId(String),
    /// [`Flowgraph::connect`] rejected a connection (e.g. a type
    /// mismatch between the two ports).
    Connect(ConnectError),
    /// A variable's `type` wasn't one of [`DataType`]'s primitives.
    InvalidVariableType { id: String, message: String },
    /// A variable's `value` wasn't a valid literal for its declared
    /// `type`.
    InvalidVariableValue { id: String, message: String },
    /// Two variables at the same nesting level used the same `id`.
    DuplicateVariableId(String),
    /// A block param referenced (`$name`) a variable not visible from
    /// that block (not declared in its scope or any enclosing one).
    UnknownVariable {
        id: String,
        param: &'static str,
        name: String,
    },
    /// A block param referenced a variable whose declared type doesn't
    /// match what the param expects.
    VariableTypeMismatch {
        id: String,
        param: &'static str,
        name: String,
        expected: &'static str,
        found: &'static str,
    },
    /// A scope, `scope_ref`, or `entry`/`exit` block violated the rules
    /// described in the module docs (unknown/duplicate/cyclic scope,
    /// entry/exit outside a scope, an entry/exit with zero or more than
    /// one internal connection, an entry connected directly to an exit,
    /// an out-of-range `scope_ref` port, or an unknown
    /// `variable_overrides` id).
    Scope { context: String, message: String },
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoadError::Parse(msg) => write!(f, "failed to parse flowgraph spec: {msg}"),
            LoadError::Io(msg) => write!(f, "failed to read flowgraph spec file: {msg}"),
            LoadError::UnsupportedExtension(ext) => {
                write!(
                    f,
                    "can't tell spec format from file extension '{ext}' (expected .json, .toml, or .xml)"
                )
            }
            LoadError::VersionMismatch { expected, found } => write!(
                f,
                "spec version '{found}' does not match this build of aether ('{expected}')"
            ),
            LoadError::UnknownBlockKind { id, kind } => {
                write!(f, "block '{id}' has unknown type '{kind}'")
            }
            LoadError::MissingParam { id, param } => {
                write!(f, "block '{id}' is missing required param '{param}'")
            }
            LoadError::InvalidParamValue { id, param, message } => {
                write!(f, "block '{id}' param '{param}' is invalid: {message}")
            }
            LoadError::DuplicateBlockId(id) => write!(f, "duplicate block id '{id}'"),
            LoadError::UnknownBlockId(id) => {
                write!(f, "connection refers to unknown block id '{id}'")
            }
            LoadError::Connect(e) => write!(f, "{e}"),
            LoadError::InvalidVariableType { id, message } => {
                write!(f, "variable '{id}' has invalid type: {message}")
            }
            LoadError::InvalidVariableValue { id, message } => {
                write!(f, "variable '{id}' has invalid value: {message}")
            }
            LoadError::DuplicateVariableId(id) => write!(f, "duplicate variable id '{id}'"),
            LoadError::UnknownVariable { id, param, name } => {
                write!(
                    f,
                    "block '{id}' param '{param}' references unknown variable '${name}'"
                )
            }
            LoadError::VariableTypeMismatch {
                id,
                param,
                name,
                expected,
                found,
            } => write!(
                f,
                "block '{id}' param '{param}' expects a {expected}, but variable '${name}' is a {found}"
            ),
            LoadError::Scope { context, message } => write!(f, "'{context}': {message}"),
        }
    }
}

impl std::error::Error for LoadError {}

impl From<ConnectError> for LoadError {
    fn from(e: ConnectError) -> Self {
        LoadError::Connect(e)
    }
}

/// Parses a JSON flowgraph spec and builds it into a [`LoadedFlowgraph`].
pub fn from_json(input: &str) -> Result<LoadedFlowgraph, LoadError> {
    let spec: FlowgraphSpec =
        serde_json::from_str(input).map_err(|e| LoadError::Parse(e.to_string()))?;
    build(spec)
}

/// Parses a TOML flowgraph spec and builds it into a [`LoadedFlowgraph`].
pub fn from_toml(input: &str) -> Result<LoadedFlowgraph, LoadError> {
    let spec: FlowgraphSpec = toml::from_str(input).map_err(|e| LoadError::Parse(e.to_string()))?;
    build(spec)
}

/// Parses an XML flowgraph spec and builds it into a [`LoadedFlowgraph`].
pub fn from_xml(input: &str) -> Result<LoadedFlowgraph, LoadError> {
    let spec: FlowgraphSpec =
        quick_xml::de::from_str(input).map_err(|e| LoadError::Parse(e.to_string()))?;
    build(spec)
}

/// Reads a spec file and builds it into a [`LoadedFlowgraph`], picking
/// the format from the file's extension (`.json`, `.toml`, or `.xml`).
pub fn from_file(path: impl AsRef<Path>) -> Result<LoadedFlowgraph, LoadError> {
    let path = path.as_ref();
    let content = std::fs::read_to_string(path).map_err(|e| LoadError::Io(e.to_string()))?;
    match path.extension().and_then(|ext| ext.to_str()) {
        Some("json") => from_json(&content),
        Some("toml") => from_toml(&content),
        Some("xml") => from_xml(&content),
        other => Err(LoadError::UnsupportedExtension(
            other.unwrap_or("<none>").to_string(),
        )),
    }
}

/// Where a scope instance's virtual entry/exit ports resolved to, in
/// declaration order: `entries[i]` is the concrete `(block, port)` that
/// the scope's `i`th `entry` block's single internal connection feeds,
/// and `exits[i]` is the concrete `(block, port)` that feeds the scope's
/// `i`th `exit` block.
struct BoundaryPorts {
    entries: Vec<(BlockId, usize)>,
    exits: Vec<(BlockId, usize)>,
}

/// A connection endpoint after resolving its block id against the
/// current nesting level: either a concrete block/port, or this level's
/// own entry (as a source) / exit (as a destination) boundary block,
/// still to be spliced in by the caller once the *outside* endpoint is
/// known.
enum Endpoint {
    Concrete(BlockId, usize),
    Boundary(String),
}

/// One level of the lexical environment used to resolve `$variable`
/// references and `scope_ref` targets: a scope's own resolved variables
/// and its own directly-nested scope definitions. [`lookup_variable`]
/// and [`lookup_scope`] walk this stack from the innermost (last) frame
/// outward, so a closer declaration shadows a farther one of the same
/// name. Blocks are deliberately *not* part of this environment — they
/// are resolved purely locally, per scope instance (see
/// [`instantiate_body`]).
struct Frame<'a> {
    variables: HashMap<String, Value>,
    scopes: HashMap<String, &'a ScopeSpec>,
}

fn lookup_variable<'a>(env: &'a [Frame<'a>], name: &str) -> Option<&'a Value> {
    env.iter().rev().find_map(|frame| frame.variables.get(name))
}

fn lookup_scope<'a>(env: &[Frame<'a>], name: &str) -> Option<&'a ScopeSpec> {
    env.iter()
        .rev()
        .find_map(|frame| frame.scopes.get(name).copied())
}

fn namespaced(namespace: &str, id: &str) -> String {
    if namespace.is_empty() {
        id.to_string()
    } else {
        format!("{namespace}.{id}")
    }
}

fn build(spec: FlowgraphSpec) -> Result<LoadedFlowgraph, LoadError> {
    if spec.version != LIBRARY_VERSION {
        return Err(LoadError::VersionMismatch {
            expected: LIBRARY_VERSION.to_string(),
            found: spec.version,
        });
    }

    let mut fg = Flowgraph::new();
    let mut flat_ids: HashMap<String, BlockId> = HashMap::new();
    let mut flat_variables: HashMap<String, Value> = HashMap::new();
    let mut env: Vec<Frame> = Vec::new();
    let mut stack: Vec<*const ScopeSpec> = Vec::new();

    instantiate(
        "",
        false,
        &spec.scope,
        &HashMap::new(),
        &mut env,
        &mut stack,
        &mut fg,
        &mut flat_ids,
        &mut flat_variables,
    )?;

    Ok(LoadedFlowgraph {
        flowgraph: fg,
        name: spec.name,
        description: spec.description,
        author: spec.author,
        license: spec.license,
        block_ids: flat_ids,
        variables: flat_variables,
    })
}

/// Resolves `scope`'s own variables (applying `overrides`) and its own
/// directly-nested scope definitions into a new [`Frame`], without
/// touching `env` yet — so a failure here needs no cleanup.
fn build_frame<'a>(
    namespace: &str,
    scope: &'a ScopeSpec,
    overrides: &HashMap<String, String>,
    flat_variables: &mut HashMap<String, Value>,
) -> Result<Frame<'a>, LoadError> {
    let mut used_overrides: HashSet<&str> = HashSet::new();
    let mut variables: HashMap<String, Value> = HashMap::new();
    for var_spec in &scope.variables {
        let text = match overrides.get(&var_spec.id) {
            Some(v) => {
                used_overrides.insert(var_spec.id.as_str());
                v.as_str()
            }
            None => var_spec.value.as_str(),
        };
        let data_type: DataType =
            var_spec
                .data_type
                .parse()
                .map_err(|message| LoadError::InvalidVariableType {
                    id: namespaced(namespace, &var_spec.id),
                    message,
                })?;
        let value =
            Value::parse(data_type, text).map_err(|message| LoadError::InvalidVariableValue {
                id: namespaced(namespace, &var_spec.id),
                message,
            })?;
        let variable = Variable {
            id: var_spec.id.clone(),
            value,
        };
        flat_variables.insert(namespaced(namespace, &variable.id), variable.value.clone());
        if variables
            .insert(variable.id.clone(), variable.value)
            .is_some()
        {
            return Err(LoadError::DuplicateVariableId(namespaced(
                namespace,
                &variable.id,
            )));
        }
    }
    for key in overrides.keys() {
        if !used_overrides.contains(key.as_str()) {
            return Err(LoadError::Scope {
                context: namespace.to_string(),
                message: format!(
                    "variable override '{key}' does not match any variable declared in this scope"
                ),
            });
        }
    }

    let mut scopes: HashMap<String, &'a ScopeSpec> = HashMap::new();
    for child in &scope.scopes {
        if scopes.insert(child.id.clone(), child).is_some() {
            return Err(LoadError::Scope {
                context: namespaced(namespace, &child.id),
                message: "duplicate scope id".to_string(),
            });
        }
    }

    Ok(Frame { variables, scopes })
}

/// Instantiates one graph level — the root scope (`namespace == ""`,
/// `allow_boundary == false`) or one scope instance (`namespace` is the
/// dotted path to it, `allow_boundary == true`) — into `fg`, recursing
/// into `scope_ref` blocks as needed. Returns where this level's own
/// `entry`/`exit` blocks resolved to, for the caller to splice in.
///
/// Pushes `scope`'s own [`Frame`] onto `env` for the duration of the
/// call (popped again before returning, on every path) so that
/// [`instantiate_body`] — and any nested scope instance it recurses
/// into — can resolve `$variable` references and `scope_ref` targets
/// outward through enclosing scopes.
#[allow(clippy::too_many_arguments)]
fn instantiate<'a>(
    namespace: &str,
    allow_boundary: bool,
    scope: &'a ScopeSpec,
    overrides: &HashMap<String, String>,
    env: &mut Vec<Frame<'a>>,
    stack: &mut Vec<*const ScopeSpec>,
    fg: &mut Flowgraph,
    flat_ids: &mut HashMap<String, BlockId>,
    flat_variables: &mut HashMap<String, Value>,
) -> Result<BoundaryPorts, LoadError> {
    let frame = build_frame(namespace, scope, overrides, flat_variables)?;
    env.push(frame);
    let result = instantiate_body(
        namespace,
        allow_boundary,
        scope,
        env,
        stack,
        fg,
        flat_ids,
        flat_variables,
    );
    env.pop();
    result
}

/// Classifies and constructs `scope`'s own blocks and wires its own
/// connections. Blocks are resolved purely locally (`ids` / `refs` /
/// `entry_order` / `exit_order` below never see anything outside this
/// call) — only variable and scope-definition lookups (via `env`) reach
/// outward, per the module docs.
#[allow(clippy::too_many_arguments)]
fn instantiate_body<'a>(
    namespace: &str,
    allow_boundary: bool,
    scope: &'a ScopeSpec,
    env: &mut Vec<Frame<'a>>,
    stack: &mut Vec<*const ScopeSpec>,
    fg: &mut Flowgraph,
    flat_ids: &mut HashMap<String, BlockId>,
    flat_variables: &mut HashMap<String, Value>,
) -> Result<BoundaryPorts, LoadError> {
    let mut ids: HashMap<String, BlockId> = HashMap::new();
    let mut refs: HashMap<String, BoundaryPorts> = HashMap::new();
    let mut entry_order: Vec<String> = Vec::new();
    let mut exit_order: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    for block_spec in &scope.blocks {
        if !seen.insert(block_spec.id.clone()) {
            return Err(LoadError::DuplicateBlockId(namespaced(
                namespace,
                &block_spec.id,
            )));
        }

        match block_spec.kind.as_str() {
            "entry" | "exit" if !allow_boundary => {
                return Err(LoadError::Scope {
                    context: namespaced(namespace, &block_spec.id),
                    message: format!("'{}' blocks are only valid inside a scope", block_spec.kind),
                });
            }
            "entry" => entry_order.push(block_spec.id.clone()),
            "exit" => exit_order.push(block_spec.id.clone()),
            "scope_ref" => {
                let scope_name =
                    block_spec
                        .params
                        .scope
                        .clone()
                        .ok_or_else(|| LoadError::MissingParam {
                            id: namespaced(namespace, &block_spec.id),
                            param: "scope",
                        })?;
                let child_namespace = namespaced(namespace, &block_spec.id);
                let target = lookup_scope(env, &scope_name).ok_or_else(|| LoadError::Scope {
                    context: child_namespace.clone(),
                    message: format!("unknown scope '{scope_name}'"),
                })?;
                let target_ptr: *const ScopeSpec = target;
                if stack.contains(&target_ptr) {
                    return Err(LoadError::Scope {
                        context: child_namespace,
                        message: format!("scope cycle detected referencing '{scope_name}'"),
                    });
                }

                let mut child_overrides = HashMap::new();
                for ov in &block_spec.params.variable_overrides {
                    child_overrides.insert(ov.id.clone(), ov.value.clone());
                }

                stack.push(target_ptr);
                let boundary = instantiate(
                    &child_namespace,
                    true,
                    target,
                    &child_overrides,
                    env,
                    stack,
                    fg,
                    flat_ids,
                    flat_variables,
                )?;
                stack.pop();

                refs.insert(block_spec.id.clone(), boundary);
            }
            _ => {
                let full_id = namespaced(namespace, &block_spec.id);
                let block = build_block(block_spec, &full_id, env)?;
                let handle = fg.add_boxed(block);
                ids.insert(block_spec.id.clone(), handle);
                flat_ids.insert(full_id, handle);
            }
        }
    }

    // Wire up this level's own connections, splicing entry/exit
    // boundary blocks into the concrete endpoint they lead to rather
    // than materializing them.
    let mut entry_targets: HashMap<String, (BlockId, usize)> = HashMap::new();
    let mut exit_sources: HashMap<String, (BlockId, usize)> = HashMap::new();

    for conn in &scope.connections {
        let src = resolve_as_source(
            namespace,
            &conn.from_block,
            conn.from_port,
            &ids,
            &refs,
            &entry_order,
            &exit_order,
        )?;
        let dst = resolve_as_dest(
            namespace,
            &conn.to_block,
            conn.to_port,
            &ids,
            &refs,
            &entry_order,
            &exit_order,
        )?;

        match (src, dst) {
            (Endpoint::Concrete(sb, sp), Endpoint::Concrete(db, dp)) => {
                fg.connect(sb, sp, db, dp)?;
            }
            (Endpoint::Boundary(entry_id), Endpoint::Concrete(db, dp)) => {
                if entry_targets.insert(entry_id.clone(), (db, dp)).is_some() {
                    return Err(LoadError::Scope {
                        context: namespaced(namespace, &entry_id),
                        message: format!(
                            "entry block '{entry_id}' has more than one internal connection"
                        ),
                    });
                }
            }
            (Endpoint::Concrete(sb, sp), Endpoint::Boundary(exit_id)) => {
                if exit_sources.insert(exit_id.clone(), (sb, sp)).is_some() {
                    return Err(LoadError::Scope {
                        context: namespaced(namespace, &exit_id),
                        message: format!(
                            "exit block '{exit_id}' has more than one internal connection"
                        ),
                    });
                }
            }
            (Endpoint::Boundary(entry_id), Endpoint::Boundary(_)) => {
                return Err(LoadError::Scope {
                    context: namespaced(namespace, &entry_id),
                    message: "an entry block cannot connect directly to an exit block; route through at least one concrete block".to_string(),
                });
            }
        }
    }

    let mut entries = Vec::with_capacity(entry_order.len());
    for id in &entry_order {
        let target = entry_targets.remove(id).ok_or_else(|| LoadError::Scope {
            context: namespaced(namespace, id),
            message: format!("entry block '{id}' has no internal connection"),
        })?;
        entries.push(target);
    }

    let mut exits = Vec::with_capacity(exit_order.len());
    for id in &exit_order {
        let source = exit_sources.remove(id).ok_or_else(|| LoadError::Scope {
            context: namespaced(namespace, id),
            message: format!("exit block '{id}' has no internal connection"),
        })?;
        exits.push(source);
    }

    Ok(BoundaryPorts { entries, exits })
}

#[allow(clippy::too_many_arguments)]
fn resolve_as_source(
    namespace: &str,
    block_id: &str,
    port: usize,
    ids: &HashMap<String, BlockId>,
    refs: &HashMap<String, BoundaryPorts>,
    entry_order: &[String],
    exit_order: &[String],
) -> Result<Endpoint, LoadError> {
    if let Some(&bid) = ids.get(block_id) {
        return Ok(Endpoint::Concrete(bid, port));
    }
    if let Some(boundary) = refs.get(block_id) {
        let &(bid, p) = boundary.exits.get(port).ok_or_else(|| LoadError::Scope {
            context: namespaced(namespace, block_id),
            message: format!(
                "scope has {} exit port(s), but a connection used from_port {port}",
                boundary.exits.len()
            ),
        })?;
        return Ok(Endpoint::Concrete(bid, p));
    }
    if entry_order.iter().any(|id| id == block_id) {
        return Ok(Endpoint::Boundary(block_id.to_string()));
    }
    if exit_order.iter().any(|id| id == block_id) {
        return Err(LoadError::Scope {
            context: namespaced(namespace, block_id),
            message: format!("exit block '{block_id}' cannot be used as a connection source"),
        });
    }
    Err(LoadError::UnknownBlockId(namespaced(namespace, block_id)))
}

#[allow(clippy::too_many_arguments)]
fn resolve_as_dest(
    namespace: &str,
    block_id: &str,
    port: usize,
    ids: &HashMap<String, BlockId>,
    refs: &HashMap<String, BoundaryPorts>,
    entry_order: &[String],
    exit_order: &[String],
) -> Result<Endpoint, LoadError> {
    if let Some(&bid) = ids.get(block_id) {
        return Ok(Endpoint::Concrete(bid, port));
    }
    if let Some(boundary) = refs.get(block_id) {
        let &(bid, p) = boundary.entries.get(port).ok_or_else(|| LoadError::Scope {
            context: namespaced(namespace, block_id),
            message: format!(
                "scope has {} entry port(s), but a connection used to_port {port}",
                boundary.entries.len()
            ),
        })?;
        return Ok(Endpoint::Concrete(bid, p));
    }
    if exit_order.iter().any(|id| id == block_id) {
        return Ok(Endpoint::Boundary(block_id.to_string()));
    }
    if entry_order.iter().any(|id| id == block_id) {
        return Err(LoadError::Scope {
            context: namespaced(namespace, block_id),
            message: format!("entry block '{block_id}' cannot be used as a connection destination"),
        });
    }
    Err(LoadError::UnknownBlockId(namespaced(namespace, block_id)))
}

/// A scalar param type that can be produced either by parsing a literal
/// string or by narrowing a [`Value`] pulled from a referenced variable.
trait FromParamText: Sized {
    const TYPE_NAME: &'static str;
    fn from_literal(text: &str) -> Result<Self, String>;
    fn from_value(value: &Value) -> Option<Self>;
}

impl FromParamText for f32 {
    const TYPE_NAME: &'static str = "f32";

    fn from_literal(text: &str) -> Result<Self, String> {
        text.parse()
            .map_err(|e: std::num::ParseFloatError| e.to_string())
    }

    fn from_value(value: &Value) -> Option<Self> {
        value.as_f32()
    }
}

impl FromParamText for usize {
    const TYPE_NAME: &'static str = "usize";

    fn from_literal(text: &str) -> Result<Self, String> {
        text.parse()
            .map_err(|e: std::num::ParseIntError| e.to_string())
    }

    fn from_value(value: &Value) -> Option<Self> {
        match value.as_i32() {
            Some(v) if v >= 0 => Some(v as usize),
            _ => None,
        }
    }
}

/// Resolves a scalar param: `raw` is either a plain literal (parsed with
/// `T::from_literal`) or `$name`, which looks `name` up in `env` (see
/// [`lookup_variable`]) and narrows it to `T` (failing if the variable's
/// declared type doesn't match).
fn resolve<T: FromParamText>(
    block_id: &str,
    param: &'static str,
    raw: &Option<String>,
    env: &[Frame],
) -> Result<T, LoadError> {
    let text = raw.as_deref().ok_or_else(|| LoadError::MissingParam {
        id: block_id.to_string(),
        param,
    })?;

    if let Some(name) = text.strip_prefix('$') {
        let value = lookup_variable(env, name).ok_or_else(|| LoadError::UnknownVariable {
            id: block_id.to_string(),
            param,
            name: name.to_string(),
        })?;
        T::from_value(value).ok_or_else(|| LoadError::VariableTypeMismatch {
            id: block_id.to_string(),
            param,
            name: name.to_string(),
            expected: T::TYPE_NAME,
            found: value.data_type().name(),
        })
    } else {
        T::from_literal(text).map_err(|message| LoadError::InvalidParamValue {
            id: block_id.to_string(),
            param,
            message,
        })
    }
}

/// Constructs a single concrete block from its spec (never called for
/// `"entry"` / `"exit"` / `"scope_ref"`, which [`instantiate_body`]
/// handles itself).
///
/// | `type`               | required params                                              |
/// |-----------------------|--------------------------------------------------------------|
/// | `vector_source_i32`   | `items_i32`                                                   |
/// | `vector_source_f32`   | `items_f32`                                                   |
/// | `signal_source`       | `frequency_hz`, `sample_rate_hz`, `amplitude`, `num_samples`  |
/// | `scale`                | `gain`                                                        |
/// | `moving_average`       | `window`                                                      |
/// | `add`                  | none                                                           |
/// | `vector_sink_i32`      | none                                                           |
/// | `vector_sink_f32`      | none                                                           |
/// | `print_sink_i32`       | none                                                           |
/// | `print_sink_f32`       | none                                                           |
///
/// `frequency_hz`, `sample_rate_hz`, `amplitude`, `gain`, `num_samples`,
/// and `window` may each be a literal or a `$name` reference resolved
/// via `env`. `full_id` (the block's dotted path) is used only for error
/// messages; the block's own runtime name is still its plain `spec.id`.
fn build_block(
    spec: &BlockSpec,
    full_id: &str,
    env: &[Frame],
) -> Result<Box<dyn Block>, LoadError> {
    let p = &spec.params;
    let missing = |param: &'static str| LoadError::MissingParam {
        id: full_id.to_string(),
        param,
    };

    let block: Box<dyn Block> = match spec.kind.as_str() {
        "vector_source_i32" => Box::new(VectorSource::new(
            spec.id.clone(),
            p.items_i32.clone().ok_or_else(|| missing("items_i32"))?,
        )),
        "vector_source_f32" => Box::new(VectorSource::new(
            spec.id.clone(),
            p.items_f32.clone().ok_or_else(|| missing("items_f32"))?,
        )),
        "signal_source" => Box::new(SignalSource::new(
            spec.id.clone(),
            resolve::<f32>(full_id, "frequency_hz", &p.frequency_hz, env)?,
            resolve::<f32>(full_id, "sample_rate_hz", &p.sample_rate_hz, env)?,
            resolve::<f32>(full_id, "amplitude", &p.amplitude, env)?,
            resolve::<usize>(full_id, "num_samples", &p.num_samples, env)?,
        )),
        "scale" => Box::new(Scale::new(
            spec.id.clone(),
            resolve::<f32>(full_id, "gain", &p.gain, env)?,
        )),
        "moving_average" => Box::new(MovingAverage::new(
            spec.id.clone(),
            resolve::<usize>(full_id, "window", &p.window, env)?,
        )),
        "add" => Box::new(Add::new(spec.id.clone())),
        "vector_sink_i32" => Box::new(VectorSink::<i32>::new(spec.id.clone())),
        "vector_sink_f32" => Box::new(VectorSink::<f32>::new(spec.id.clone())),
        "print_sink_i32" => Box::new(PrintSink::<i32>::new(spec.id.clone())),
        "print_sink_f32" => Box::new(PrintSink::<f32>::new(spec.id.clone())),
        other => {
            return Err(LoadError::UnknownBlockKind {
                id: full_id.to_string(),
                kind: other.to_string(),
            });
        }
    };
    Ok(block)
}

#[cfg(test)]
mod tests {
    use crate::blocks::VectorSink;

    fn signal_pipeline_json() -> String {
        format!(
            r#"{{
              "version": "{v}",
              "name": "signal_pipeline",
              "scope": {{
                "id": "global",
                "variables": [
                  {{ "id": "sample_rate", "type": "f32", "value": "100.0" }},
                  {{ "id": "gain_var", "type": "f32", "value": "0.5" }}
                ],
                "blocks": [
                  {{ "id": "tone", "type": "signal_source",
                    "params": {{ "frequency_hz": "5.0", "sample_rate_hz": "$sample_rate", "amplitude": "1.0", "num_samples": "20" }} }},
                  {{ "id": "gain", "type": "scale", "params": {{ "gain": "$gain_var" }} }},
                  {{ "id": "smooth", "type": "moving_average", "params": {{ "window": "4" }} }},
                  {{ "id": "capture", "type": "vector_sink_f32" }}
                ],
                "connections": [
                  {{ "from_block": "tone", "to_block": "gain" }},
                  {{ "from_block": "gain", "to_block": "smooth" }},
                  {{ "from_block": "smooth", "to_block": "capture" }}
                ]
              }}
            }}"#,
            v = super::LIBRARY_VERSION
        )
    }

    fn signal_pipeline_toml() -> String {
        format!(
            r#"
            version = "{v}"
            name = "signal_pipeline"

            [scope]
            id = "global"

            [[scope.variables]]
            id = "sample_rate"
            type = "f32"
            value = "100.0"

            [[scope.variables]]
            id = "gain_var"
            type = "f32"
            value = "0.5"

            [[scope.blocks]]
            id = "tone"
            type = "signal_source"
            [scope.blocks.params]
            frequency_hz = "5.0"
            sample_rate_hz = "$sample_rate"
            amplitude = "1.0"
            num_samples = "20"

            [[scope.blocks]]
            id = "gain"
            type = "scale"
            [scope.blocks.params]
            gain = "$gain_var"

            [[scope.blocks]]
            id = "smooth"
            type = "moving_average"
            [scope.blocks.params]
            window = "4"

            [[scope.blocks]]
            id = "capture"
            type = "vector_sink_f32"

            [[scope.connections]]
            from_block = "tone"
            to_block = "gain"

            [[scope.connections]]
            from_block = "gain"
            to_block = "smooth"

            [[scope.connections]]
            from_block = "smooth"
            to_block = "capture"
            "#,
            v = super::LIBRARY_VERSION
        )
    }

    fn signal_pipeline_xml() -> String {
        format!(
            r#"
            <flowgraph>
              <version>{v}</version>
              <name>signal_pipeline</name>
              <scope>
                <id>global</id>
                <variables>
                  <id>sample_rate</id>
                  <type>f32</type>
                  <value>100.0</value>
                </variables>
                <variables>
                  <id>gain_var</id>
                  <type>f32</type>
                  <value>0.5</value>
                </variables>
                <blocks>
                  <id>tone</id>
                  <type>signal_source</type>
                  <params>
                    <frequency_hz>5.0</frequency_hz>
                    <sample_rate_hz>$sample_rate</sample_rate_hz>
                    <amplitude>1.0</amplitude>
                    <num_samples>20</num_samples>
                  </params>
                </blocks>
                <blocks>
                  <id>gain</id>
                  <type>scale</type>
                  <params><gain>$gain_var</gain></params>
                </blocks>
                <blocks>
                  <id>smooth</id>
                  <type>moving_average</type>
                  <params><window>4</window></params>
                </blocks>
                <blocks>
                  <id>capture</id>
                  <type>vector_sink_f32</type>
                </blocks>
                <connections><from_block>tone</from_block><to_block>gain</to_block></connections>
                <connections><from_block>gain</from_block><to_block>smooth</to_block></connections>
                <connections><from_block>smooth</from_block><to_block>capture</to_block></connections>
              </scope>
            </flowgraph>
            "#,
            v = super::LIBRARY_VERSION
        )
    }

    fn assert_signal_pipeline_output(mut loaded: super::LoadedFlowgraph) {
        assert_eq!(loaded.name, "signal_pipeline");
        loaded.run();
        let data = loaded.get::<VectorSink<f32>>("capture").unwrap().data();
        assert_eq!(data.len(), 20);
        assert!((data[0] - 0.0).abs() < 1e-4);
        assert!((data[6] - 0.4639).abs() < 1e-3);
    }

    #[test]
    fn signal_pipeline_from_json() {
        assert_signal_pipeline_output(super::from_json(&signal_pipeline_json()).unwrap());
    }

    #[test]
    fn signal_pipeline_from_toml() {
        assert_signal_pipeline_output(super::from_toml(&signal_pipeline_toml()).unwrap());
    }

    #[test]
    fn signal_pipeline_from_xml() {
        assert_signal_pipeline_output(super::from_xml(&signal_pipeline_xml()).unwrap());
    }

    fn vector_pipeline_json() -> String {
        format!(
            r#"{{
              "version": "{v}",
              "name": "vector_pipeline",
              "scope": {{
                "id": "global",
                "blocks": [
                  {{ "id": "src", "type": "vector_source_i32", "params": {{ "items_i32": [1, 2, 3, 4, 5] }} }},
                  {{ "id": "dst", "type": "vector_sink_i32" }}
                ],
                "connections": [{{ "from_block": "src", "to_block": "dst" }}]
              }}
            }}"#,
            v = super::LIBRARY_VERSION
        )
    }

    fn vector_pipeline_toml() -> String {
        format!(
            r#"
            version = "{v}"
            name = "vector_pipeline"

            [scope]
            id = "global"

            [[scope.blocks]]
            id = "src"
            type = "vector_source_i32"
            [scope.blocks.params]
            items_i32 = [1, 2, 3, 4, 5]

            [[scope.blocks]]
            id = "dst"
            type = "vector_sink_i32"

            [[scope.connections]]
            from_block = "src"
            to_block = "dst"
            "#,
            v = super::LIBRARY_VERSION
        )
    }

    fn vector_pipeline_xml() -> String {
        format!(
            r#"
            <flowgraph>
              <version>{v}</version>
              <name>vector_pipeline</name>
              <scope>
                <id>global</id>
                <blocks>
                  <id>src</id>
                  <type>vector_source_i32</type>
                  <params>
                    <items_i32>1</items_i32>
                    <items_i32>2</items_i32>
                    <items_i32>3</items_i32>
                    <items_i32>4</items_i32>
                    <items_i32>5</items_i32>
                  </params>
                </blocks>
                <blocks>
                  <id>dst</id>
                  <type>vector_sink_i32</type>
                </blocks>
                <connections><from_block>src</from_block><to_block>dst</to_block></connections>
              </scope>
            </flowgraph>
            "#,
            v = super::LIBRARY_VERSION
        )
    }

    fn assert_vector_pipeline_output(mut loaded: super::LoadedFlowgraph) {
        loaded.run();
        assert_eq!(
            loaded.get::<VectorSink<i32>>("dst").unwrap().data(),
            &[1, 2, 3, 4, 5]
        );
    }

    #[test]
    fn vector_pipeline_with_array_param_from_json() {
        assert_vector_pipeline_output(super::from_json(&vector_pipeline_json()).unwrap());
    }

    #[test]
    fn vector_pipeline_with_array_param_from_toml() {
        assert_vector_pipeline_output(super::from_toml(&vector_pipeline_toml()).unwrap());
    }

    #[test]
    fn vector_pipeline_with_array_param_from_xml() {
        assert_vector_pipeline_output(super::from_xml(&vector_pipeline_xml()).unwrap());
    }

    fn wrap(scope_json: &str) -> String {
        format!(
            r#"{{"version":"{v}","name":"t","scope":{scope_json}}}"#,
            v = super::LIBRARY_VERSION
        )
    }

    #[test]
    fn version_mismatch_is_reported() {
        let spec = r#"{"version":"999.999.999","name":"t","scope":{"id":"global"}}"#;
        let err = super::from_json(spec).unwrap_err();
        assert!(matches!(err, super::LoadError::VersionMismatch { .. }));
    }

    #[test]
    fn scope_id_alias_name_is_accepted() {
        let spec = wrap(r#"{"name":"global","blocks":[],"connections":[]}"#);
        super::from_json(&spec).unwrap();
    }

    #[test]
    fn unknown_block_kind_is_reported() {
        let spec = wrap(
            r#"{"id":"global","blocks":[{"id":"a","type":"not_a_real_block"}],"connections":[]}"#,
        );
        let err = super::from_json(&spec).unwrap_err();
        assert!(matches!(err, super::LoadError::UnknownBlockKind { .. }));
    }

    #[test]
    fn missing_param_is_reported() {
        let spec = wrap(
            r#"{"id":"global","blocks":[{"id":"a","type":"scale","params":{}}],"connections":[]}"#,
        );
        let err = super::from_json(&spec).unwrap_err();
        assert!(matches!(err, super::LoadError::MissingParam { .. }));
    }

    #[test]
    fn duplicate_block_id_is_reported() {
        let spec = wrap(
            r#"{"id":"global","blocks":[
                {"id":"a","type":"vector_sink_i32"},
                {"id":"a","type":"vector_sink_f32"}
            ],"connections":[]}"#,
        );
        let err = super::from_json(&spec).unwrap_err();
        assert!(matches!(err, super::LoadError::DuplicateBlockId(_)));
    }

    #[test]
    fn unknown_connection_endpoint_is_reported() {
        let spec = wrap(
            r#"{"id":"global","blocks":[{"id":"a","type":"vector_sink_i32"}],
                "connections":[{"from_block":"ghost","to_block":"a"}]}"#,
        );
        let err = super::from_json(&spec).unwrap_err();
        assert!(matches!(err, super::LoadError::UnknownBlockId(_)));
    }

    #[test]
    fn connect_type_mismatch_is_reported() {
        let spec = wrap(
            r#"{"id":"global","blocks":[
                {"id":"a","type":"vector_source_i32","params":{"items_i32":[1]}},
                {"id":"b","type":"vector_sink_f32"}
            ],"connections":[{"from_block":"a","to_block":"b"}]}"#,
        );
        let err = super::from_json(&spec).unwrap_err();
        assert!(matches!(err, super::LoadError::Connect(_)));
    }

    #[test]
    fn unsupported_extension_is_reported() {
        let dir = std::env::temp_dir();
        let path = dir.join("aether_spec_test_file.yaml");
        std::fs::write(&path, "name: t").unwrap();
        let err = super::from_file(&path).unwrap_err();
        std::fs::remove_file(&path).ok();
        assert!(matches!(err, super::LoadError::UnsupportedExtension(_)));
    }

    #[test]
    fn variable_is_resolved_into_referencing_param() {
        let mut loaded = super::from_json(&signal_pipeline_json()).unwrap();
        assert_eq!(
            loaded.variable("sample_rate"),
            Some(&crate::variable::Value::F32(100.0))
        );
        loaded.run();
        let data = loaded.get::<VectorSink<f32>>("capture").unwrap().data();
        assert!(data.iter().all(|v| v.abs() <= 0.5 + 1e-6));
    }

    #[test]
    fn unknown_variable_reference_is_reported() {
        let spec = wrap(
            r#"{"id":"global","blocks":[
                {"id":"a","type":"scale","params":{"gain":"$ghost"}}
            ],"connections":[]}"#,
        );
        let err = super::from_json(&spec).unwrap_err();
        assert!(matches!(err, super::LoadError::UnknownVariable { .. }));
    }

    #[test]
    fn variable_type_mismatch_is_reported() {
        let spec = wrap(
            r#"{
                "id": "global",
                "variables": [{ "id": "name", "type": "string", "value": "hello" }],
                "blocks": [{"id":"a","type":"scale","params":{"gain":"$name"}}],
                "connections": []
            }"#,
        );
        let err = super::from_json(&spec).unwrap_err();
        assert!(matches!(err, super::LoadError::VariableTypeMismatch { .. }));
    }

    #[test]
    fn duplicate_variable_id_is_reported() {
        let spec = wrap(
            r#"{
                "id": "global",
                "variables": [
                    { "id": "v", "type": "f32", "value": "1.0" },
                    { "id": "v", "type": "i32", "value": "2" }
                ],
                "blocks": [],
                "connections": []
            }"#,
        );
        let err = super::from_json(&spec).unwrap_err();
        assert!(matches!(err, super::LoadError::DuplicateVariableId(_)));
    }

    #[test]
    fn invalid_variable_type_is_reported() {
        let spec = wrap(
            r#"{
                "id": "global",
                "variables": [{ "id": "v", "type": "not_a_type", "value": "1" }],
                "blocks": [],
                "connections": []
            }"#,
        );
        let err = super::from_json(&spec).unwrap_err();
        assert!(matches!(err, super::LoadError::InvalidVariableType { .. }));
    }

    #[test]
    fn invalid_variable_value_is_reported() {
        let spec = wrap(
            r#"{
                "id": "global",
                "variables": [{ "id": "v", "type": "i32", "value": "not_a_number" }],
                "blocks": [],
                "connections": []
            }"#,
        );
        let err = super::from_json(&spec).unwrap_err();
        assert!(matches!(err, super::LoadError::InvalidVariableValue { .. }));
    }

    #[test]
    fn invalid_param_literal_is_reported() {
        let spec = wrap(
            r#"{"id":"global","blocks":[
                {"id":"a","type":"scale","params":{"gain":"not_a_number"}}
            ],"connections":[]}"#,
        );
        let err = super::from_json(&spec).unwrap_err();
        assert!(matches!(err, super::LoadError::InvalidParamValue { .. }));
    }

    // --- Multiple inputs / fan-out ------------------------------------

    #[test]
    fn add_block_sums_two_inputs() {
        let spec = wrap(
            r#"{
                "id": "global",
                "blocks": [
                    {"id":"x","type":"vector_source_f32","params":{"items_f32":[1.0,2.0,3.0]}},
                    {"id":"y","type":"vector_source_f32","params":{"items_f32":[10.0,20.0,30.0]}},
                    {"id":"sum","type":"add"},
                    {"id":"dst","type":"vector_sink_f32"}
                ],
                "connections": [
                    {"from_block":"x","to_block":"sum","to_port":0},
                    {"from_block":"y","to_block":"sum","to_port":1},
                    {"from_block":"sum","to_block":"dst"}
                ]
            }"#,
        );
        let mut loaded = super::from_json(&spec).unwrap();
        loaded.run();
        assert_eq!(
            loaded.get::<VectorSink<f32>>("dst").unwrap().data(),
            &[11.0, 22.0, 33.0]
        );
    }

    #[test]
    fn one_output_fans_out_to_two_connections() {
        let spec = wrap(
            r#"{
                "id": "global",
                "blocks": [
                    {"id":"src","type":"vector_source_i32","params":{"items_i32":[1,2,3]}},
                    {"id":"a","type":"vector_sink_i32"},
                    {"id":"b","type":"vector_sink_i32"}
                ],
                "connections": [
                    {"from_block":"src","to_block":"a"},
                    {"from_block":"src","to_block":"b"}
                ]
            }"#,
        );
        let mut loaded = super::from_json(&spec).unwrap();
        loaded.run();
        assert_eq!(
            loaded.get::<VectorSink<i32>>("a").unwrap().data(),
            &[1, 2, 3]
        );
        assert_eq!(
            loaded.get::<VectorSink<i32>>("b").unwrap().data(),
            &[1, 2, 3]
        );
    }

    // --- Scopes: nesting, visibility, and reuse -----------------------

    #[test]
    fn scope_is_instantiated_twice_with_independent_overrides() {
        let spec = wrap(
            r#"{
              "id": "global",
              "scopes": [{
                "id": "double_it",
                "variables": [{ "id": "factor", "type": "f32", "value": "2.0" }],
                "blocks": [
                  { "id": "in", "type": "entry" },
                  { "id": "mul", "type": "scale", "params": { "gain": "$factor" } },
                  { "id": "out", "type": "exit" }
                ],
                "connections": [
                  { "from_block": "in", "to_block": "mul" },
                  { "from_block": "mul", "to_block": "out" }
                ]
              }],
              "blocks": [
                { "id": "src", "type": "vector_source_f32", "params": { "items_f32": [1.0, 2.0, 3.0] } },
                { "id": "stage1", "type": "scope_ref", "params": { "scope": "double_it" } },
                { "id": "stage2", "type": "scope_ref", "params": {
                    "scope": "double_it",
                    "variable_overrides": [{ "id": "factor", "value": "10.0" }]
                } },
                { "id": "dst", "type": "vector_sink_f32" }
              ],
              "connections": [
                { "from_block": "src", "to_block": "stage1" },
                { "from_block": "stage1", "to_block": "stage2" },
                { "from_block": "stage2", "to_block": "dst" }
              ]
            }"#,
        );
        let mut loaded = super::from_json(&spec).unwrap();

        assert!(loaded.block_id("stage1.in").is_none());
        assert!(loaded.block_id("stage1.out").is_none());
        assert_eq!(
            loaded.variable("stage1.factor"),
            Some(&crate::variable::Value::F32(2.0))
        );
        assert_eq!(
            loaded.variable("stage2.factor"),
            Some(&crate::variable::Value::F32(10.0))
        );

        loaded.run();
        // [1,2,3] -> x2 (stage1) -> [2,4,6] -> x10 (stage2, overridden) -> [20,40,60]
        assert_eq!(
            loaded.get::<VectorSink<f32>>("dst").unwrap().data(),
            &[20.0, 40.0, 60.0]
        );
    }

    #[test]
    fn nested_scope_sees_ancestor_variable_two_levels_up() {
        // "amp" is declared on the global scope; the deeply-nested
        // "leaf" scope's block references it via `$amp` despite never
        // declaring it itself, and despite the intermediate "middle"
        // scope in between declaring nothing at all. "leaf" is itself
        // only declared inside "middle" (not globally), so resolving it
        // also proves scope-definition lookup walks outward the same
        // way variable lookup does.
        let spec = wrap(
            r#"{
              "id": "global",
              "variables": [{ "id": "amp", "type": "f32", "value": "3.0" }],
              "scopes": [{
                "id": "middle",
                "scopes": [{
                  "id": "leaf",
                  "blocks": [
                    { "id": "in", "type": "entry" },
                    { "id": "mul", "type": "scale", "params": { "gain": "$amp" } },
                    { "id": "out", "type": "exit" }
                  ],
                  "connections": [
                    { "from_block": "in", "to_block": "mul" },
                    { "from_block": "mul", "to_block": "out" }
                  ]
                }],
                "blocks": [
                  { "id": "inner", "type": "scope_ref", "params": { "scope": "leaf" } }
                ],
                "connections": []
              }],
              "blocks": [
                { "id": "outer_src", "type": "vector_source_f32", "params": { "items_f32": [1.0] } },
                { "id": "stage", "type": "scope_ref", "params": { "scope": "middle" } }
              ],
              "connections": []
            }"#,
        );
        // "middle" never wires "inner"'s entry/exit into anything of its
        // own, which is fine -- a scope_ref need not be connected. The
        // spec loading successfully at all proves both lookups worked.
        let loaded = super::from_json(&spec).unwrap();
        assert_eq!(
            loaded.variable("amp"),
            Some(&crate::variable::Value::F32(3.0))
        );
        // "leaf" is nested two levels deep: global -> stage(middle) ->
        // inner(leaf) -> mul.
        assert!(loaded.block_id("stage.inner.mul").is_some());
    }

    #[test]
    fn scope_cannot_reference_ancestor_block_directly() {
        let spec = wrap(
            r#"{
              "id": "global",
              "scopes": [{
                "id": "s",
                "blocks": [
                  { "id": "in", "type": "entry" },
                  { "id": "out", "type": "exit" }
                ],
                "connections": [
                  { "from_block": "in", "to_block": "outer_src" },
                  { "from_block": "outer_src", "to_block": "out" }
                ]
              }],
              "blocks": [
                { "id": "outer_src", "type": "vector_source_f32", "params": { "items_f32": [1.0] } },
                { "id": "stage", "type": "scope_ref", "params": { "scope": "s" } }
              ],
              "connections": []
            }"#,
        );
        let err = super::from_json(&spec).unwrap_err();
        assert!(matches!(err, super::LoadError::UnknownBlockId(_)));
    }

    #[test]
    fn shadowed_variable_uses_closest_declaration() {
        let spec = wrap(
            r#"{
              "id": "global",
              "variables": [{ "id": "gain_var", "type": "f32", "value": "1.0" }],
              "scopes": [{
                "id": "s",
                "variables": [{ "id": "gain_var", "type": "f32", "value": "9.0" }],
                "blocks": [
                  { "id": "in", "type": "entry" },
                  { "id": "mul", "type": "scale", "params": { "gain": "$gain_var" } },
                  { "id": "out", "type": "exit" }
                ],
                "connections": [
                  { "from_block": "in", "to_block": "mul" },
                  { "from_block": "mul", "to_block": "out" }
                ]
              }],
              "blocks": [
                { "id": "src", "type": "vector_source_f32", "params": { "items_f32": [2.0] } },
                { "id": "stage", "type": "scope_ref", "params": { "scope": "s" } },
                { "id": "dst", "type": "vector_sink_f32" }
              ],
              "connections": [
                { "from_block": "src", "to_block": "stage" },
                { "from_block": "stage", "to_block": "dst" }
              ]
            }"#,
        );
        let mut loaded = super::from_json(&spec).unwrap();
        loaded.run();
        // Uses the scope's own gain_var (9.0), not the global one (1.0).
        assert_eq!(
            loaded.get::<VectorSink<f32>>("dst").unwrap().data(),
            &[18.0]
        );
    }

    #[test]
    fn duplicate_scope_id_is_reported() {
        let spec = wrap(
            r#"{
                "id": "global",
                "scopes": [
                    {"id":"s","blocks":[],"connections":[]},
                    {"id":"s","blocks":[],"connections":[]}
                ],
                "blocks": [],
                "connections": []
            }"#,
        );
        let err = super::from_json(&spec).unwrap_err();
        assert!(matches!(err, super::LoadError::Scope { .. }));
    }

    #[test]
    fn unknown_scope_reference_is_reported() {
        let spec = wrap(
            r#"{"id":"global","blocks":[
                {"id":"a","type":"scope_ref","params":{"scope":"ghost"}}
            ],"connections":[]}"#,
        );
        let err = super::from_json(&spec).unwrap_err();
        assert!(matches!(err, super::LoadError::Scope { .. }));
    }

    #[test]
    fn scope_ref_missing_scope_param_is_reported() {
        let spec =
            wrap(r#"{"id":"global","blocks":[{"id":"a","type":"scope_ref"}],"connections":[]}"#);
        let err = super::from_json(&spec).unwrap_err();
        assert!(matches!(err, super::LoadError::MissingParam { .. }));
    }

    #[test]
    fn scope_cycle_is_reported() {
        let spec = wrap(
            r#"{
                "id": "global",
                "scopes": [
                    { "id": "a", "blocks": [{"id":"ref_b","type":"scope_ref","params":{"scope":"b"}}], "connections": [] },
                    { "id": "b", "blocks": [{"id":"ref_a","type":"scope_ref","params":{"scope":"a"}}], "connections": [] }
                ],
                "blocks": [{"id":"top","type":"scope_ref","params":{"scope":"a"}}],
                "connections": []
            }"#,
        );
        let err = super::from_json(&spec).unwrap_err();
        assert!(matches!(err, super::LoadError::Scope { .. }));
    }

    #[test]
    fn entry_outside_scope_is_reported() {
        let spec =
            wrap(r#"{"id":"global","blocks":[{"id":"in","type":"entry"}],"connections":[]}"#);
        let err = super::from_json(&spec).unwrap_err();
        assert!(matches!(err, super::LoadError::Scope { .. }));
    }

    #[test]
    fn unconnected_entry_is_reported() {
        let spec = wrap(
            r#"{
                "id": "global",
                "scopes": [{
                    "id": "s",
                    "blocks": [
                        {"id":"in","type":"entry"},
                        {"id":"out","type":"exit"},
                        {"id":"mid","type":"vector_sink_f32"}
                    ],
                    "connections": []
                }],
                "blocks": [{"id":"ref","type":"scope_ref","params":{"scope":"s"}}],
                "connections": []
            }"#,
        );
        let err = super::from_json(&spec).unwrap_err();
        assert!(matches!(err, super::LoadError::Scope { .. }));
    }

    #[test]
    fn ambiguous_entry_is_reported() {
        let spec = wrap(
            r#"{
                "id": "global",
                "scopes": [{
                    "id": "s",
                    "blocks": [
                        {"id":"in","type":"entry"},
                        {"id":"a","type":"vector_sink_f32"},
                        {"id":"b","type":"vector_sink_f32"},
                        {"id":"out","type":"exit"}
                    ],
                    "connections": [
                        {"from_block":"in","to_block":"a"},
                        {"from_block":"in","to_block":"b"}
                    ]
                }],
                "blocks": [{"id":"ref","type":"scope_ref","params":{"scope":"s"}}],
                "connections": []
            }"#,
        );
        let err = super::from_json(&spec).unwrap_err();
        assert!(matches!(err, super::LoadError::Scope { .. }));
    }

    #[test]
    fn entry_directly_to_exit_is_reported() {
        let spec = wrap(
            r#"{
                "id": "global",
                "scopes": [{
                    "id": "s",
                    "blocks": [{"id":"in","type":"entry"}, {"id":"out","type":"exit"}],
                    "connections": [{"from_block":"in","to_block":"out"}]
                }],
                "blocks": [{"id":"ref","type":"scope_ref","params":{"scope":"s"}}],
                "connections": []
            }"#,
        );
        let err = super::from_json(&spec).unwrap_err();
        assert!(matches!(err, super::LoadError::Scope { .. }));
    }

    #[test]
    fn unknown_variable_override_is_reported() {
        let spec = wrap(
            r#"{
              "id": "global",
              "scopes": [{
                "id": "s",
                "variables": [{ "id": "factor", "type": "f32", "value": "2.0" }],
                "blocks": [],
                "connections": []
              }],
              "blocks": [{"id":"ref","type":"scope_ref","params":{
                "scope":"s",
                "variable_overrides":[{"id":"ghost","value":"1.0"}]
              }}],
              "connections": []
            }"#,
        );
        let err = super::from_json(&spec).unwrap_err();
        assert!(matches!(err, super::LoadError::Scope { .. }));
    }

    #[test]
    fn out_of_range_scope_ref_port_is_reported() {
        let spec = wrap(
            r#"{
              "id": "global",
              "scopes": [{
                "id": "s",
                "blocks": [
                  { "id": "in", "type": "entry" },
                  { "id": "mul", "type": "scale", "params": { "gain": "1.0" } },
                  { "id": "out", "type": "exit" }
                ],
                "connections": [
                  { "from_block": "in", "to_block": "mul" },
                  { "from_block": "mul", "to_block": "out" }
                ]
              }],
              "blocks": [
                { "id": "src", "type": "vector_source_f32", "params": { "items_f32": [1.0] } },
                { "id": "stage", "type": "scope_ref", "params": { "scope": "s" } }
              ],
              "connections": [
                { "from_block": "src", "from_port": 0, "to_block": "stage", "to_port": 1 }
              ]
            }"#,
        );
        let err = super::from_json(&spec).unwrap_err();
        assert!(matches!(err, super::LoadError::Scope { .. }));
    }
}
