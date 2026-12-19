//! The raw, deserializable shape of a spec file — the types `serde`
//! populates directly from JSON/TOML/XML, before [`super::instantiate`]
//! walks them into a running [`crate::Flowgraph`].

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::params::{Params, ScalarText};
use crate::variable::Value;

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

/// The top-level shape of a flowgraph spec file, shared by all three
/// supported formats.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct FlowgraphSpec {
    /// Must equal [`super::LIBRARY_VERSION`].
    pub version: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    /// The global scope: every top-level block, variable, connection,
    /// and nested scope definition lives here.
    pub scope: ScopeSpec,
}

/// Whether a block or connection is part of the flowgraph, decided when
/// the spec is loaded: `true`, `false`, `"$name"` (a `bool` variable),
/// or any of those with a leading `!` to negate it (`"!$use_file"`).
///
/// Written as a plain boolean when it is a literal, so `"enabled": false`
/// and `"enabled": "false"` load the same.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Condition(pub String);

impl Condition {
    /// Evaluates the condition, looking `$name` variables up with
    /// `lookup`. Fails on anything that isn't a boolean literal or a
    /// visible `bool` variable.
    pub fn evaluate(&self, lookup: impl Fn(&str) -> Option<Value>) -> Result<bool, String> {
        let text = self.0.trim();
        let (negate, rest) = match text.strip_prefix('!') {
            Some(rest) => (true, rest.trim_start()),
            None => (false, text),
        };
        let value = match rest {
            "true" => true,
            "false" => false,
            _ => match rest.strip_prefix('$') {
                Some(name) => match lookup(name) {
                    Some(Value::Bool(b)) => b,
                    Some(other) => {
                        return Err(format!(
                            "variable '${name}' is a {}, but a condition needs a bool",
                            other.data_type()
                        ));
                    }
                    None => return Err(format!("unknown variable '${name}'")),
                },
                None => {
                    return Err(format!(
                        "'{text}' is not a condition (expected true, false, or $name, optionally negated with !)"
                    ));
                }
            },
        };
        Ok(value != negate)
    }
}

impl Serialize for Condition {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self.0.as_str() {
            "true" => s.serialize_bool(true),
            "false" => s.serialize_bool(false),
            other => s.serialize_str(other),
        }
    }
}

impl<'de> Deserialize<'de> for Condition {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        ScalarText::deserialize(d).map(|ScalarText(text)| Condition(text))
    }
}

/// One variable to declare, identified within its scope by `id`. `type`
/// must be one of [`crate::variable::DataType`]'s primitives; `value` is
/// parsed according to it.
///
/// The fields match `#[param(...)]` in the `aether-derive` crate, which
/// declares a block's params the same way: `id`, `type`, `value`,
/// `live`, `writers`, `doc`, `at_least`, `at_most`, and `one_of`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
pub struct VariableSpec {
    pub id: String,
    #[serde(rename = "type")]
    pub data_type: String,
    pub value: String,
    /// Makes the variable changeable while the flowgraph runs (see
    /// [`crate::control`]). Every param that references it with `$name`
    /// follows it, so each must be a live param. Without this, a `$name`
    /// reference is resolved once, when the spec loads.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub live: bool,
    /// Who may set a live variable while it runs: `"external"` (code)
    /// and `"graph"` (setter blocks). Both, if left out (see
    /// [`crate::control::Writers`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub writers: Option<Vec<String>>,
    /// For a live variable, shares its value between threads, so code
    /// can read it directly with
    /// [`LoadedFlowgraph::shared`](crate::spec::LoadedFlowgraph::shared):
    /// `"safe"` (under a lock, any type) or `"atomic"` (lock-free, for
    /// `i32`, `f32`, `usize`, and `bool`; `"unsafe"` is the older name).
    /// See [`crate::variable::Access`]. On a variable that isn't live, it's
    /// checked but has no effect.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub access: Option<String>,
    /// What the variable is for, for people reading the spec and for
    /// front ends.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub doc: String,
    /// The smallest allowed number (or every number, in a list).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at_least: Option<f64>,
    /// The largest allowed number (or every number, in a list).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at_most: Option<f64>,
    /// The allowed strings, or empty for any.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub one_of: Vec<String>,
}

impl VariableSpec {
    /// The variable's limits.
    pub fn limits(&self) -> crate::variable::Limits {
        crate::variable::Limits {
            min: self.at_least,
            max: self.at_most,
            choices: self.one_of.clone(),
        }
    }
}

/// Reserved for future per-scope configuration (e.g. a fuller threading
/// model). A scope or block may omit `settings` entirely, and any
/// fields present beyond the ones below are ignored rather than
/// rejected, so old specs stay loadable as this grows.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct Settings {
    /// Caps how many waiting messages a message-capable block's inbox
    /// holds before it starts dropping the oldest one (see
    /// [`crate::message`]). `None` (the default) is unbounded. Set on a
    /// [`BlockSpec`] to override the enclosing [`ScopeSpec`]'s value for
    /// just that block.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_buffer: Option<usize>,
}

/// Reserved for splitting richer information out of a scope's
/// `connections` (e.g. a named or grouped signal path spanning several
/// connections) without a breaking schema change. Loaded but currently
/// unused by the loader or the scheduler.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct FlowSpec {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// A scope: a named collection of variables, blocks, connections, and
/// nested child scopes. See the [`crate::spec`] module docs for how
/// visibility works across nesting and how a scope is instantiated with
/// a `scope_ref` block.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct ScopeSpec {
    #[serde(alias = "name")]
    pub id: String,
    #[serde(default, skip_serializing_if = "is_default")]
    pub settings: Settings,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variables: Vec<VariableSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocks: Vec<BlockSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub connections: Vec<ConnectionSpec>,
    /// Message connections — the same shape as `connections`, but wiring
    /// message outboxes to message inboxes instead of data ports (see
    /// [`crate::message`]). A separate connection space: `(from_block,
    /// from_port)` here addresses that block's message ports, entirely
    /// independent of its data port numbering in `connections`. Unlike
    /// `connections`, these are not spliced through `entry`/`exit`
    /// scope boundaries — only concrete blocks within this same scope
    /// instance can be wired together this way today.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub message_connections: Vec<MessageConnectionSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub flows: Vec<FlowSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scopes: Vec<ScopeSpec>,
}

/// One block to construct, identified within its scope by `id`. `type`
/// is either a concrete block kind (see [`crate::catalog`]),
/// `"entry"` / `"exit"` (only valid inside a non-root [`ScopeSpec`]),
/// `"scope_ref"` (see the [`crate::spec`] module docs), or `"$name"`: a
/// `string` variable holding one of those, resolved when the spec loads.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct BlockSpec {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "Params::is_empty")]
    pub params: Params,
    /// Per-block override of the enclosing scope's [`Settings`].
    #[serde(default, skip_serializing_if = "is_default")]
    pub settings: Settings,
    /// Leave the block out when this is false. Every connection to or
    /// from a left-out block is left out too. Not allowed on `entry` /
    /// `exit` blocks, which would renumber the scope's ports.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<Condition>,
}

/// Overrides the *value* (not the declared type) of one of a scope's own
/// variables, for one `scope_ref` instantiation.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct VariableOverrideSpec {
    pub id: String,
    pub value: String,
}

/// One edge, from output port `from_port` of block `from_block` to input
/// port `to_port` of block `to_block`. If either endpoint is a
/// `scope_ref` block, the port indices select its Nth exit / entry (in
/// declaration order) instead. `from_block` may appear in more than one
/// connection: every one of them receives a copy of what it produces.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct ConnectionSpec {
    pub from_block: String,
    #[serde(default)]
    pub from_port: usize,
    pub to_block: String,
    #[serde(default)]
    pub to_port: usize,
    /// Leave the connection out when this is false. A connection to or
    /// from a left-out block is left out whatever this says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<Condition>,
}

/// One message edge, from message outbox `from_port` of block
/// `from_block` to message inbox `to_port` of block `to_block`. See
/// [`ScopeSpec::message_connections`].
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct MessageConnectionSpec {
    pub from_block: String,
    #[serde(default)]
    pub from_port: usize,
    pub to_block: String,
    #[serde(default)]
    pub to_port: usize,
    /// Leave the connection out when this is false. A connection to or
    /// from a left-out block is left out whatever this says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<Condition>,
}
