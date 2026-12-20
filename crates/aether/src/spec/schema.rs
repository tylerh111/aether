//! The raw, deserializable shape of a spec file — the types `serde`
//! populates directly from JSON/TOML/XML, before [`super::instantiate`]
//! walks them into a running [`crate::Flowgraph`].

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use std::collections::BTreeMap;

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
    /// Caps how many waiting messages a message-capable block's listener
    /// holds before it starts dropping the oldest one (see
    /// [`crate::indirect`]). `None` (the default) is unbounded. Set on a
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
    /// Overrides of channels' planes and policies, by channel name (see
    /// [`crate::channel`]). Only the root scope may have them.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub channels: BTreeMap<String, ChannelSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variables: Vec<VariableSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocks: Vec<BlockSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub connections: Vec<ConnectionSpec>,
    /// Message connections — the same shape as `connections`, but wiring
    /// emitters to listeners instead of direct ports (see
    /// [`crate::indirect`]). A separate connection space: `(from_block,
    /// from_port)` here addresses that block's message ports, entirely
    /// independent of its direct port numbering in `connections`. Unlike
    /// `connections`, these are not spliced through `entry`/`exit`
    /// scope boundaries — only concrete blocks within this same scope
    /// instance can be wired together this way today.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub message_connections: Vec<MessageConnectionSpec>,
    /// What listeners hear: filters routing emitters to each listener
    /// (see [`crate::filter`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub listen: Vec<ListenSpec>,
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

/// One message edge, from emitter `from_port` of block
/// `from_block` to listener `to_port` of block `to_block`. See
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

/// Routes emitters to listener `port` of `block` with `filters` (any of
/// them); see [`crate::Flowgraph::listen`].
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
pub struct ListenSpec {
    pub block: String,
    /// The listener, by index or name. Defaults to the first.
    #[serde(default)]
    pub port: PortSpec,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub filters: Vec<FilterSpec>,
    /// Policies for this listener alone, winning over its channel's.
    #[serde(default, skip_serializing_if = "is_default")]
    pub policies: ListenPolicies,
    /// Leave the entry out when this is false.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<Condition>,
}

/// A port, by index or name.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum PortSpec {
    Index(usize),
    Name(String),
}

impl<'de> Deserialize<'de> for PortSpec {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let ScalarText(text) = ScalarText::deserialize(d)?;
        Ok(match text.trim().parse::<usize>() {
            Ok(i) => PortSpec::Index(i),
            Err(_) => PortSpec::Name(text),
        })
    }
}

impl Default for PortSpec {
    fn default() -> Self {
        PortSpec::Index(0)
    }
}

/// A listener's own policies.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
pub struct ListenPolicies {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loss: Option<PolicySpec>,
}

/// A policy by name (`"lossless"`), or by kind with params
/// (`{ "kind": "drop_oldest", "params": { "capacity": 16 } }`).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum PolicySpec {
    Name(String),
    Kind {
        kind: String,
        #[serde(default, skip_serializing_if = "Params::is_empty")]
        params: Params,
    },
}

impl<'de> Deserialize<'de> for PolicySpec {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        use serde_json::Value;
        let Loose(value) = Loose::deserialize(d)?;
        match value {
            Value::String(name) => Ok(PolicySpec::Name(name)),
            Value::Object(mut map) => {
                let kind = match map.remove("kind") {
                    Some(Value::String(kind)) => kind,
                    _ => return Err(D::Error::custom("a policy map needs a 'kind'")),
                };
                let params = match map.remove("params") {
                    None => Params::new(),
                    Some(v) => serde_json::from_value(v).map_err(D::Error::custom)?,
                };
                if let Some(key) = map.keys().next() {
                    return Err(D::Error::custom(format!(
                        "a policy has 'kind' and 'params', not '{key}'"
                    )));
                }
                Ok(PolicySpec::Kind { kind, params })
            }
            other => Err(D::Error::custom(format!(
                "a policy is a name or a map, not {other}"
            ))),
        }
    }
}

impl PolicySpec {
    /// The policy's registered name and its params.
    pub fn parts(&self) -> (&str, Params) {
        match self {
            PolicySpec::Name(name) => (name, Params::new()),
            PolicySpec::Kind { kind, params } => (kind, params.clone()),
        }
    }
}

/// An override of one channel, under the root scope's `channels`: its
/// plane, its policies, or both.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ChannelSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plane: Option<String>,
    #[serde(default, skip_serializing_if = "is_default")]
    pub policies: ChannelPolicies,
}

/// The policies a [`ChannelSpec`] overrides; see
/// [`crate::channel::policy`].
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ChannelPolicies {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lifecycle: Option<PolicySpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loss: Option<PolicySpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub execution: Option<PolicySpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unrouted: Option<PolicySpec>,
}

impl ChannelSpec {
    /// The [`Override`](crate::channel::Override) it describes, with each
    /// policy built from the registry. Fails on an unknown policy or bad
    /// params.
    pub fn to_override(&self) -> Result<crate::channel::Override, String> {
        use crate::channel::policy;
        let mut o = crate::channel::Override::new();
        o.plane = self.plane.clone();
        let p = &self.policies;
        if let Some(spec) = &p.lifecycle {
            let (kind, params) = spec.parts();
            o.lifecycle = Some(policy::lifecycle(kind, &params)?);
        }
        if let Some(spec) = &p.loss {
            let (kind, params) = spec.parts();
            o.loss = Some(policy::loss(kind, &params)?);
        }
        if let Some(spec) = &p.execution {
            let (kind, params) = spec.parts();
            o.execution = Some(policy::execution(kind, &params)?);
        }
        if let Some(spec) = &p.unrouted {
            let (kind, params) = spec.parts();
            o.unrouted = Some(policy::unrouted(kind, &params)?);
        }
        Ok(o)
    }
}

/// One filter: a named one (`"upstream"`), or one written out. See
/// [`crate::filter`].
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum FilterSpec {
    Name(String),
    Inline(Box<InlineFilterSpec>),
}

impl<'de> Deserialize<'de> for FilterSpec {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let Loose(value) = Loose::deserialize(d)?;
        FilterSpec::from_value(value).map_err(serde::de::Error::custom)
    }
}

impl FilterSpec {
    /// The [`Filter`](crate::filter::Filter) it describes, with block and
    /// scope ids taken as full paths. Fails on an unknown named filter or
    /// type.
    pub fn to_filter(&self) -> Result<crate::filter::Filter, String> {
        super::instantiate::filter("", self)
    }

    /// From a loosely read value (see [`Loose`]): text names a filter, a
    /// map writes one out. A single value where a list goes is a list of
    /// one, as XML writes it.
    fn from_value(value: serde_json::Value) -> Result<Self, String> {
        use serde_json::Value;
        let mut map = match value {
            Value::String(name) => return Ok(FilterSpec::Name(name)),
            Value::Object(map) => map,
            other => return Err(format!("a filter is a name or a map, not {other}")),
        };
        for list in ["from", "ports", "types", "any", "all"] {
            if let Some(v) = map.get_mut(list)
                && !v.is_array()
            {
                *v = Value::Array(vec![v.take()]);
            }
        }
        let nested = |v: Option<Value>| -> Result<Vec<FilterSpec>, String> {
            match v {
                None => Ok(Vec::new()),
                Some(Value::Array(items)) => {
                    items.into_iter().map(FilterSpec::from_value).collect()
                }
                Some(other) => Ok(vec![FilterSpec::from_value(other)?]),
            }
        };
        let any = nested(map.remove("any"))?;
        let all = nested(map.remove("all"))?;
        let not = match map.remove("not") {
            None => None,
            Some(v) => Some(Box::new(FilterSpec::from_value(v)?)),
        };
        let mut inline: InlineFilterSpec =
            serde_json::from_value(Value::Object(map)).map_err(|e| e.to_string())?;
        inline.any = any;
        inline.all = all;
        inline.not = not;
        Ok(FilterSpec::Inline(Box::new(inline)))
    }
}

/// Any value the three formats can hold, as JSON: XML's `$text` maps
/// unwrapped to their text, and repeated keys gathered into a list.
struct Loose(serde_json::Value);

impl<'de> Deserialize<'de> for Loose {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        use serde::de::{MapAccess, SeqAccess, Visitor};
        use serde_json::Value;
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Loose;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a value")
            }
            fn visit_bool<E>(self, v: bool) -> Result<Loose, E> {
                Ok(Loose(Value::Bool(v)))
            }
            fn visit_i64<E>(self, v: i64) -> Result<Loose, E> {
                Ok(Loose(Value::String(v.to_string())))
            }
            fn visit_u64<E>(self, v: u64) -> Result<Loose, E> {
                Ok(Loose(Value::String(v.to_string())))
            }
            fn visit_f64<E>(self, v: f64) -> Result<Loose, E> {
                Ok(Loose(Value::String(format!("{v:?}"))))
            }
            fn visit_str<E>(self, v: &str) -> Result<Loose, E> {
                Ok(Loose(Value::String(v.to_string())))
            }
            fn visit_unit<E>(self) -> Result<Loose, E> {
                Ok(Loose(Value::String(String::new())))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Loose, A::Error> {
                let mut items = Vec::new();
                while let Some(Loose(v)) = seq.next_element()? {
                    items.push(v);
                }
                Ok(Loose(Value::Array(items)))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Loose, A::Error> {
                let mut object = serde_json::Map::new();
                let mut text = None;
                while let Some(key) = map.next_key::<String>()? {
                    let Loose(v) = map.next_value()?;
                    if key == "$text" || key == "$value" {
                        text = Some(v);
                        continue;
                    }
                    match object.get_mut(&key) {
                        Some(Value::Array(items)) => items.push(v),
                        Some(existing) => {
                            let first = existing.take();
                            *existing = Value::Array(vec![first, v]);
                        }
                        None => {
                            object.insert(key, v);
                        }
                    }
                }
                match text {
                    Some(text) if object.is_empty() => Ok(Loose(text)),
                    _ => Ok(Loose(Value::Object(object))),
                }
            }
        }
        d.deserialize_any(V)
    }
}

/// A filter written out. Every field given must admit an emitter for
/// the filter to; `use` names a registered filter, with `params`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct InlineFilterSpec {
    #[serde(default, rename = "use", skip_serializing_if = "Option::is_none")]
    pub use_: Option<String>,
    #[serde(default, skip_serializing_if = "Params::is_empty")]
    pub params: Params,
    /// Blocks, by id in this scope (or dotted path inside it).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub from: Vec<String>,
    /// Emitter names.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ports: Vec<String>,
    /// Message types: `f32`, `i32`, `f64`, `bool`, `string`, `bytes`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub types: Vec<String>,
    /// A scope, by id in this scope.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    /// Blocks at most this many direct-flow connections upstream.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upstream: Option<Count>,
    /// Blocks at most this many direct-flow connections downstream.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub downstream: Option<Count>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub any: Vec<FilterSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub all: Vec<FilterSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub not: Option<Box<FilterSpec>>,
}

impl InlineFilterSpec {
    /// The field names a written-out filter may have.
    pub const FIELDS: [&'static str; 11] = [
        "use",
        "params",
        "from",
        "ports",
        "types",
        "scope",
        "upstream",
        "downstream",
        "any",
        "all",
        "not",
    ];
}

/// A whole number, written as a number or as text (XML has only text).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct Count(pub usize);

impl<'de> Deserialize<'de> for Count {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let ScalarText(text) = ScalarText::deserialize(d)?;
        text.trim()
            .parse()
            .map(Count)
            .map_err(|_| serde::de::Error::custom(format!("'{text}' isn't a whole number")))
    }
}
