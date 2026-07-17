//! The raw, deserializable shape of a spec file — the types `serde`
//! populates directly from JSON/TOML/XML, before [`super::instantiate`]
//! walks them into a running [`crate::Flowgraph`].

use serde::Deserialize;

/// The top-level shape of a flowgraph spec file, shared by all three
/// supported formats.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct FlowgraphSpec {
    /// Must equal [`super::LIBRARY_VERSION`].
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
/// must be one of [`crate::variable::DataType`]'s primitives; `value` is
/// parsed according to it.
#[derive(Debug, Deserialize)]
pub struct VariableSpec {
    pub id: String,
    #[serde(rename = "type")]
    pub data_type: String,
    pub value: String,
    /// `"safe"` (mutual exclusion, the default) or `"unsafe"` (lock-free
    /// atomic — see [`crate::variable::Access`]). Validated wherever a
    /// variable is declared; today it only has an observable effect if
    /// the variable is wired into a live [`crate::variable::SharedVar`]
    /// in code (not yet something a spec alone can do) — an ordinary
    /// `$name` param reference still just resolves to a one-time
    /// snapshot value regardless of this field.
    #[serde(default)]
    pub access: Option<String>,
}

/// Reserved for future per-scope configuration (e.g. a fuller threading
/// model). A scope or block may omit `settings` entirely, and any
/// fields present beyond the ones below are ignored rather than
/// rejected, so old specs stay loadable as this grows.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct Settings {
    /// Caps how many waiting messages a message-capable block's inbox
    /// holds before it starts dropping the oldest one (see
    /// [`crate::message`]). `None` (the default) is unbounded. Set on a
    /// [`BlockSpec`] to override the enclosing [`ScopeSpec`]'s value for
    /// just that block.
    #[serde(default)]
    pub message_buffer: Option<usize>,
}

/// Reserved for splitting richer information out of a scope's
/// `connections` (e.g. a named or grouped signal path spanning several
/// connections) without a breaking schema change. Loaded but currently
/// unused by [`super::registry::build_block`] or the scheduler.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct FlowSpec {
    pub id: String,
    #[serde(default)]
    pub description: Option<String>,
}

/// A scope: a named collection of variables, blocks, connections, and
/// nested child scopes. See the [`crate::spec`] module docs for how
/// visibility works across nesting and how a scope is instantiated with
/// a `scope_ref` block.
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
    /// Message connections — the same shape as `connections`, but wiring
    /// message outboxes to message inboxes instead of data ports (see
    /// [`crate::message`]). A separate connection space: `(from_block,
    /// from_port)` here addresses that block's message ports, entirely
    /// independent of its data port numbering in `connections`. Unlike
    /// `connections`, these are not spliced through `entry`/`exit`
    /// scope boundaries — only concrete blocks within this same scope
    /// instance can be wired together this way today.
    #[serde(default)]
    pub message_connections: Vec<MessageConnectionSpec>,
    #[serde(default)]
    pub flows: Vec<FlowSpec>,
    #[serde(default)]
    pub scopes: Vec<ScopeSpec>,
}

/// One block to construct, identified within its scope by `id`. `type`
/// is either a concrete block kind (see [`super::registry::build_block`]),
/// `"entry"` / `"exit"` (only valid inside a non-root [`ScopeSpec`]), or
/// `"scope_ref"` (see the [`crate::spec`] module docs).
#[derive(Debug, Deserialize)]
pub struct BlockSpec {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub params: Params,
    /// Per-block override of the enclosing scope's [`Settings`].
    #[serde(default)]
    pub settings: Settings,
}

/// Constructor parameters for every supported block kind, flattened into
/// one struct so the same shape deserializes uniformly from JSON, TOML,
/// and XML. Each block kind only reads the fields it needs; see
/// [`super::registry::build_block`] for which fields are required by
/// which kind.
///
/// `items_i32` / `items_f32` are literal arrays only. The scalar fields
/// are text: either a literal (`"0.5"`) parsed according to the field,
/// or `"$name"` referencing a visible [`VariableSpec`]. `scope` and
/// `variable_overrides` configure a `scope_ref` block (see the
/// [`crate::spec`] module docs).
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
    pub threshold: Option<String>,
    pub address: Option<String>,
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

/// One message edge, from message outbox `from_port` of block
/// `from_block` to message inbox `to_port` of block `to_block`. See
/// [`ScopeSpec::message_connections`].
#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct MessageConnectionSpec {
    pub from_block: String,
    #[serde(default)]
    pub from_port: usize,
    pub to_block: String,
    #[serde(default)]
    pub to_port: usize,
}
