//! Loading a [`crate::Flowgraph`] from a data file (JSON, TOML, or XML)
//! instead of building it in code.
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
//! values, and the params each takes, are described by [`crate::catalog`].
//! Param values may be strings or plain numbers/booleans (`"0.5"` and
//! `0.5` load the same), and a param the kind doesn't declare is an error.
//!
//! [`parse`] / [`parse_file`] read a spec without building it, and
//! [`serialize`] / [`write_file`] write one back out in any of the three
//! formats, so tools can edit specs and convert between formats.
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
//! block's spec-file `id` to its runtime [`BlockId`](crate::flowgraph::BlockId)
//! so you can pull results back out by name after
//! [`LoadedFlowgraph::run`]:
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

mod error;
mod instantiate;
mod loaded;
mod params;
mod registry;
mod schema;

use std::path::Path;

pub use error::LoadError;
pub use loaded::LoadedFlowgraph;
pub use params::{ParamValue, Params, VARIABLE_OVERRIDES};
pub use schema::{
    BlockSpec, ChannelPolicies, ChannelSpec, Condition, ConnectionSpec, Count, FilterSpec,
    FlowSpec, FlowgraphSpec, InlineFilterSpec, ListenPolicies, ListenSpec, MessageConnectionSpec,
    PolicySpec, PortSpec, ScopeSpec, Settings, VariableOverrideSpec, VariableSpec,
};

/// This build of Aether's own crate version; a spec's `version` field
/// must match it exactly (see [`LoadError::VersionMismatch`]).
pub const LIBRARY_VERSION: &str = env!("CARGO_PKG_VERSION");

/// The `type` of a scope's virtual input boundary block.
pub const ENTRY_KIND: &str = "entry";
/// The `type` of a scope's virtual output boundary block.
pub const EXIT_KIND: &str = "exit";
/// The `type` of a block that instantiates a scope definition.
pub const SCOPE_REF_KIND: &str = "scope_ref";
/// The `scope_ref` param naming the scope to instantiate.
pub const SCOPE_PARAM: &str = "scope";

/// The XML root element name used when writing a spec.
const XML_ROOT: &str = "flowgraph";

/// A spec file format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpecFormat {
    Json,
    Toml,
    Xml,
}

impl SpecFormat {
    /// Every format, in display order.
    pub const ALL: [SpecFormat; 3] = [SpecFormat::Json, SpecFormat::Toml, SpecFormat::Xml];

    /// The format matching `path`'s extension (`.json`, `.toml`, `.xml`).
    pub fn from_path(path: impl AsRef<Path>) -> Result<Self, LoadError> {
        match path.as_ref().extension().and_then(|ext| ext.to_str()) {
            Some("json") => Ok(SpecFormat::Json),
            Some("toml") => Ok(SpecFormat::Toml),
            Some("xml") => Ok(SpecFormat::Xml),
            other => Err(LoadError::UnsupportedExtension(
                other.unwrap_or("<none>").to_string(),
            )),
        }
    }

    /// The file extension, without the dot.
    pub fn extension(&self) -> &'static str {
        match self {
            SpecFormat::Json => "json",
            SpecFormat::Toml => "toml",
            SpecFormat::Xml => "xml",
        }
    }
}

/// Parses a spec without building it, so it can be inspected or edited.
pub fn parse(input: &str, format: SpecFormat) -> Result<FlowgraphSpec, LoadError> {
    let parsed = match format {
        SpecFormat::Json => serde_json::from_str(input).map_err(|e| e.to_string()),
        SpecFormat::Toml => toml::from_str(input).map_err(|e| e.to_string()),
        SpecFormat::Xml => quick_xml::de::from_str(input).map_err(|e| e.to_string()),
    };
    parsed.map_err(LoadError::Parse)
}

/// Reads and parses a spec file without building it, picking the format
/// from the file's extension.
pub fn parse_file(path: impl AsRef<Path>) -> Result<FlowgraphSpec, LoadError> {
    let path = path.as_ref();
    let format = SpecFormat::from_path(path)?;
    let content = std::fs::read_to_string(path).map_err(|e| LoadError::Io(e.to_string()))?;
    parse(&content, format)
}

/// Writes `spec` out as text in `format`. [`parse`] reads it back to an
/// equal spec.
pub fn serialize(spec: &FlowgraphSpec, format: SpecFormat) -> Result<String, LoadError> {
    let written = match format {
        SpecFormat::Json => serde_json::to_string_pretty(spec).map_err(|e| e.to_string()),
        SpecFormat::Toml => toml::to_string_pretty(spec).map_err(|e| e.to_string()),
        SpecFormat::Xml => to_xml(spec),
    };
    written.map_err(LoadError::Parse)
}

fn to_xml(spec: &FlowgraphSpec) -> Result<String, String> {
    let mut out = String::new();
    let mut ser = quick_xml::se::Serializer::with_root(&mut out, Some(XML_ROOT))
        .map_err(|e| e.to_string())?;
    ser.indent(' ', 2);
    params::with_lists_as_text(|| serde::Serialize::serialize(spec, ser))
        .map_err(|e| e.to_string())?;
    Ok(out)
}

/// Writes `spec` to `path`, picking the format from the file's extension.
pub fn write_file(spec: &FlowgraphSpec, path: impl AsRef<Path>) -> Result<(), LoadError> {
    let path = path.as_ref();
    let text = serialize(spec, SpecFormat::from_path(path)?)?;
    std::fs::write(path, text).map_err(|e| LoadError::Io(e.to_string()))
}

/// Choices made when a spec is loaded rather than written into it.
///
/// ```
/// let spec = r#"{
///     "version": "0.0.0",
///     "name": "gain",
///     "scope": {
///         "id": "global",
///         "variables": [{ "id": "gain", "type": "f32", "value": "1.0" }],
///         "blocks": [
///             { "id": "src", "type": "vector_source_f32", "params": { "items_f32": [1.0, 2.0] } },
///             { "id": "amp", "type": "scale", "params": { "gain": "$gain" } },
///             { "id": "dst", "type": "vector_sink_f32" }
///         ],
///         "connections": [
///             { "from_block": "src", "to_block": "amp" },
///             { "from_block": "amp", "to_block": "dst" }
///         ]
///     }
/// }"#;
/// let options = aether::spec::LoadOptions::new().variable("gain", 3.0);
/// let parsed = aether::spec::parse(spec, aether::spec::SpecFormat::Json).unwrap();
/// let mut loaded = aether::spec::build_with(parsed, &options).unwrap();
/// loaded.run();
/// let dst = loaded.get::<aether::blocks::VectorSink<f32>>("dst").unwrap();
/// assert_eq!(dst.data(), &[3.0, 6.0]);
/// ```
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LoadOptions {
    variables: Vec<(String, String)>,
}

impl LoadOptions {
    /// No choices: the spec loads exactly as written.
    pub fn new() -> Self {
        Self::default()
    }

    /// Gives variable `id` the value `value` (parsed as the variable's
    /// declared type) instead of the one in the spec. Use the dotted path
    /// for a variable inside a scope instance (`"stage.factor"`). The
    /// variable must exist, or loading fails with
    /// [`LoadError::UnknownVariableOverride`].
    pub fn variable(mut self, id: impl Into<String>, value: impl ToString) -> Self {
        self.set_variable(id, value);
        self
    }

    /// [`LoadOptions::variable`] on an existing set of options.
    pub fn set_variable(&mut self, id: impl Into<String>, value: impl ToString) {
        let id = id.into();
        let value = value.to_string();
        match self.variables.iter_mut().find(|(k, _)| *k == id) {
            Some((_, v)) => *v = value,
            None => self.variables.push((id, value)),
        }
    }

    /// Every variable value set, in the order they were first set.
    pub fn variables(&self) -> impl Iterator<Item = (&str, &str)> {
        self.variables.iter().map(|(k, v)| (k.as_str(), v.as_str()))
    }
}

/// Builds an already-parsed spec into a [`LoadedFlowgraph`].
pub fn build(spec: FlowgraphSpec) -> Result<LoadedFlowgraph, LoadError> {
    build_with(spec, &LoadOptions::default())
}

/// Builds an already-parsed spec with load-time choices (see
/// [`LoadOptions`]).
pub fn build_with(
    spec: FlowgraphSpec,
    options: &LoadOptions,
) -> Result<LoadedFlowgraph, LoadError> {
    instantiate::build(spec, options)
}

/// Parses a JSON flowgraph spec and builds it into a [`LoadedFlowgraph`].
pub fn from_json(input: &str) -> Result<LoadedFlowgraph, LoadError> {
    build(parse(input, SpecFormat::Json)?)
}

/// Parses a TOML flowgraph spec and builds it into a [`LoadedFlowgraph`].
pub fn from_toml(input: &str) -> Result<LoadedFlowgraph, LoadError> {
    build(parse(input, SpecFormat::Toml)?)
}

/// Parses an XML flowgraph spec and builds it into a [`LoadedFlowgraph`].
pub fn from_xml(input: &str) -> Result<LoadedFlowgraph, LoadError> {
    build(parse(input, SpecFormat::Xml)?)
}

/// Reads a spec file and builds it into a [`LoadedFlowgraph`], picking
/// the format from the file's extension (`.json`, `.toml`, or `.xml`).
pub fn from_file(path: impl AsRef<Path>) -> Result<LoadedFlowgraph, LoadError> {
    build(parse_file(path)?)
}

/// [`from_file`] with load-time choices (see [`LoadOptions`]).
pub fn from_file_with(
    path: impl AsRef<Path>,
    options: &LoadOptions,
) -> Result<LoadedFlowgraph, LoadError> {
    build_with(parse_file(path)?, options)
}
