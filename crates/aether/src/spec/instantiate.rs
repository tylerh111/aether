//! The instantiation engine: walks a parsed [`FlowgraphSpec`] and builds
//! it into a running [`Flowgraph`], recursing into `scope_ref` blocks and
//! resolving `$variable` references and scope-definition lookups outward
//! through enclosing scopes along the way. See the [`crate::spec`]
//! module docs for the visibility rules this implements.

use std::collections::{HashMap, HashSet};
use std::str::FromStr;

use crate::Flowgraph;
use crate::control::{ControlError, LiveVariable, Writer, Writers};
use crate::flowgraph::BlockId;
use crate::variable::{Access, DataType, Value, Variable};

use super::LoadOptions;
use super::error::LoadError;
use super::loaded::LoadedFlowgraph;
use super::registry::build_block;
use super::schema::{
    BlockSpec, Condition, FilterSpec, FlowgraphSpec, ListenSpec, PortSpec, ScopeSpec,
};
use crate::filter::{Filter, PortRef};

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
pub(super) struct Frame<'a> {
    variables: HashMap<String, Value>,
    /// The dotted path of each of `variables` that is live.
    live: HashMap<String, String>,
    scopes: HashMap<String, &'a ScopeSpec>,
}

pub(super) fn lookup_variable<'a>(env: &'a [Frame<'a>], name: &str) -> Option<&'a Value> {
    env.iter().rev().find_map(|frame| frame.variables.get(name))
}

/// The dotted path of the variable `name` resolves to, if it is live. A
/// closer variable that isn't live shadows a farther one that is.
pub(super) fn lookup_live(env: &[Frame], name: &str) -> Option<String> {
    let frame = env
        .iter()
        .rev()
        .find(|frame| frame.variables.contains_key(name))?;
    frame.live.get(name).cloned()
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

/// Everything a load writes to, threaded through the recursion.
struct Builder {
    fg: Flowgraph,
    flat_ids: HashMap<String, BlockId>,
    flat_variables: HashMap<String, Value>,
    /// Variable values given in [`LoadOptions`], by dotted id.
    external: HashMap<String, String>,
    /// The keys of `external` that matched a declared variable.
    used_external: HashSet<String>,
}

/// Validates `spec.version` and instantiates its root scope into a fresh
/// [`Flowgraph`], returning the assembled [`LoadedFlowgraph`]. The entry
/// point [`super::from_json`] and its siblings all funnel through here.
pub(super) fn build(
    spec: FlowgraphSpec,
    options: &LoadOptions,
) -> Result<LoadedFlowgraph, LoadError> {
    if spec.version != super::LIBRARY_VERSION {
        return Err(LoadError::VersionMismatch {
            expected: super::LIBRARY_VERSION.to_string(),
            found: spec.version,
        });
    }

    let mut out = Builder {
        fg: Flowgraph::new(),
        flat_ids: HashMap::new(),
        flat_variables: HashMap::new(),
        external: options.variables.iter().cloned().collect(),
        used_external: HashSet::new(),
    };
    apply_channels(&spec.scope, &mut out.fg)?;
    let mut env: Vec<Frame> = Vec::new();
    let mut stack: Vec<*const ScopeSpec> = Vec::new();

    instantiate(
        "",
        false,
        &spec.scope,
        &HashMap::new(),
        &mut env,
        &mut stack,
        &mut out,
    )?;

    let mut unused: Vec<&String> = out
        .external
        .keys()
        .filter(|k| !out.used_external.contains(*k))
        .collect();
    unused.sort();
    if let Some(id) = unused.first() {
        return Err(LoadError::UnknownVariableOverride(id.to_string()));
    }

    Ok(LoadedFlowgraph {
        flowgraph: out.fg,
        name: spec.name,
        description: spec.description,
        author: spec.author,
        license: spec.license,
        variables: out.flat_variables,
    })
}

/// Resolves `scope`'s own variables (applying `overrides`) and its own
/// directly-nested scope definitions into a new [`Frame`], without
/// touching `env` yet — so a failure here needs no cleanup.
fn build_frame<'a>(
    namespace: &str,
    scope: &'a ScopeSpec,
    overrides: &HashMap<String, String>,
    out: &mut Builder,
) -> Result<Frame<'a>, LoadError> {
    let mut used_overrides: HashSet<&str> = HashSet::new();
    let mut variables: HashMap<String, Value> = HashMap::new();
    let mut live: HashMap<String, String> = HashMap::new();
    for var_spec in &scope.variables {
        let full_id = namespaced(namespace, &var_spec.id);
        // A value given at load time beats a scope_ref's override, which
        // beats the declared value.
        let scoped = overrides.get(&var_spec.id).inspect(|_| {
            used_overrides.insert(var_spec.id.as_str());
        });
        let text = match out.external.get(&full_id) {
            Some(v) => {
                out.used_external.insert(full_id.clone());
                v.as_str()
            }
            None => scoped.map_or(var_spec.value.as_str(), String::as_str),
        };
        let data_type: DataType =
            var_spec
                .data_type
                .parse()
                .map_err(|message| LoadError::InvalidVariableType {
                    id: namespaced(namespace, &var_spec.id),
                    message,
                })?;
        let limits = var_spec.limits();
        let value = Value::parse(data_type, text)
            .and_then(|value| limits.check(&value).map(|()| value))
            .map_err(|message| LoadError::InvalidVariableValue {
                id: namespaced(namespace, &var_spec.id),
                message,
            })?;
        let writers = match &var_spec.writers {
            None => Writers::LIVE,
            Some(_) if !var_spec.live => {
                return Err(LoadError::InvalidVariableWriters {
                    id: full_id.clone(),
                    message: "only a live variable has writers".to_string(),
                });
            }
            Some(names) => Writers::parse_list(names)
                .and_then(|writers| {
                    if writers.contains(Writer::Owner) {
                        Err("'owner' is for block params; a variable has no owner".to_string())
                    } else {
                        Ok(writers)
                    }
                })
                .map_err(|message| LoadError::InvalidVariableWriters {
                    id: full_id.clone(),
                    message,
                })?,
        };
        // A live variable with an access shares its value between threads
        // (see `LiveVariable::access`). Any other variable is resolved once,
        // so its access is only checked.
        let access = match &var_spec.access {
            None => None,
            Some(text) => {
                let access =
                    Access::from_str(text).map_err(|message| LoadError::InvalidVariableAccess {
                        id: full_id.clone(),
                        message,
                    })?;
                if var_spec.live && access == Access::Atomic && !data_type.has_atomic_form() {
                    return Err(LoadError::InvalidVariableAccess {
                        id: full_id,
                        message: format!(
                            "a {data_type} has no atomic form (atomic works for i32, f32, usize, and bool); use \"safe\""
                        ),
                    });
                }
                Some(access)
            }
        };
        if var_spec.live {
            let mut variable = LiveVariable::new(&full_id, value.clone())
                .data_type(data_type)
                .limits(limits)
                .writers(writers);
            if let Some(access) = access {
                variable = variable.access(access);
            }
            out.fg.declare_variable(variable).map_err(|e| match e {
                ControlError::DuplicateVariable(_) => {
                    LoadError::DuplicateVariableId(full_id.clone())
                }
                other => LoadError::InvalidVariableValue {
                    id: full_id.clone(),
                    message: other.to_string(),
                },
            })?;
            live.insert(var_spec.id.clone(), full_id.clone());
        }
        let variable = Variable {
            id: var_spec.id.clone(),
            value,
        };
        out.flat_variables
            .insert(full_id.clone(), variable.value.clone());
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

    Ok(Frame {
        variables,
        live,
        scopes,
    })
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
    out: &mut Builder,
) -> Result<BoundaryPorts, LoadError> {
    let frame = build_frame(namespace, scope, overrides, out)?;
    env.push(frame);
    let result = instantiate_body(namespace, allow_boundary, scope, env, stack, out);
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
    out: &mut Builder,
) -> Result<BoundaryPorts, LoadError> {
    let mut ids: HashMap<String, BlockId> = HashMap::new();
    let mut refs: HashMap<String, BoundaryPorts> = HashMap::new();
    let mut entry_order: Vec<String> = Vec::new();
    let mut exit_order: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut disabled: HashSet<&str> = HashSet::new();

    for block_spec in &scope.blocks {
        if !seen.insert(block_spec.id.clone()) {
            return Err(LoadError::DuplicateBlockId(namespaced(
                namespace,
                &block_spec.id,
            )));
        }

        let kind = resolve_kind(namespace, block_spec, env)?;
        let is_boundary = kind == super::ENTRY_KIND || kind == super::EXIT_KIND;
        if let Some(condition) = &block_spec.enabled {
            let id = namespaced(namespace, &block_spec.id);
            if is_boundary {
                return Err(LoadError::Condition {
                    id,
                    message: format!(
                        "'{kind}' blocks can't be disabled: that would renumber the scope's ports"
                    ),
                });
            }
            if !enabled(condition, &id, env)? {
                disabled.insert(&block_spec.id);
                continue;
            }
        }

        match kind.as_str() {
            super::ENTRY_KIND | super::EXIT_KIND if !allow_boundary => {
                return Err(LoadError::Scope {
                    context: namespaced(namespace, &block_spec.id),
                    message: format!("'{kind}' blocks are only valid inside a scope"),
                });
            }
            super::ENTRY_KIND => entry_order.push(block_spec.id.clone()),
            super::EXIT_KIND => exit_order.push(block_spec.id.clone()),
            super::SCOPE_REF_KIND => {
                let scope_name = block_spec
                    .params
                    .scalar(super::SCOPE_PARAM)
                    .ok_or_else(|| LoadError::MissingParam {
                        id: namespaced(namespace, &block_spec.id),
                        param: super::SCOPE_PARAM,
                    })?;
                let scope_name = resolve_text(
                    &namespaced(namespace, &block_spec.id),
                    super::SCOPE_PARAM,
                    scope_name,
                    env,
                )?;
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
                    out,
                )?;
                stack.pop();

                refs.insert(block_spec.id.clone(), boundary);
            }
            _ => {
                let full_id = namespaced(namespace, &block_spec.id);
                let message_capacity = block_spec
                    .settings
                    .message_buffer
                    .or(scope.settings.message_buffer);
                let built = build_block(
                    block_spec,
                    &kind,
                    &full_id,
                    namespace,
                    env,
                    out.fg.handle().as_writer(Writer::Graph),
                    message_capacity,
                )?;
                let handle = out.fg.add_built(built, full_id.clone());
                bind_live_params(block_spec, &full_id, handle, env, &mut out.fg)?;
                ids.insert(block_spec.id.clone(), handle);
                out.flat_ids.insert(full_id, handle);
            }
        }
    }

    // Wire up this level's own message connections. Unlike `connections`
    // below, these don't splice through entry/exit or scope_ref
    // boundaries -- only concrete blocks declared directly in this scope
    // instance (see `ScopeSpec::message_connections`'s doc comment).
    let skipped =
        |from: &str, to: &str, condition: &Option<Condition>| -> Result<bool, LoadError> {
            if disabled.contains(from) || disabled.contains(to) {
                return Ok(true);
            }
            match condition {
                Some(c) => {
                    let id = namespaced(namespace, &format!("{from}->{to}"));
                    Ok(!enabled(c, &id, env)?)
                }
                None => Ok(false),
            }
        };

    for conn in &scope.message_connections {
        if skipped(&conn.from_block, &conn.to_block, &conn.enabled)? {
            continue;
        }
        let src = *ids
            .get(&conn.from_block)
            .ok_or_else(|| LoadError::UnknownBlockId(namespaced(namespace, &conn.from_block)))?;
        let dst = *ids
            .get(&conn.to_block)
            .ok_or_else(|| LoadError::UnknownBlockId(namespaced(namespace, &conn.to_block)))?;
        out.fg
            .connect_message(src, conn.from_port, dst, conn.to_port)?;
    }

    for listen in &scope.listen {
        let id = namespaced(namespace, &listen.block);
        if disabled.contains(listen.block.as_str()) {
            continue;
        }
        if let Some(c) = &listen.enabled
            && !enabled(c, &id, env)?
        {
            continue;
        }
        let dst = *ids
            .get(&listen.block)
            .ok_or_else(|| LoadError::UnknownBlockId(id.clone()))?;
        apply_listen(namespace, listen, dst, &mut out.fg)
            .map_err(|message| LoadError::Listen { id, message })?;
    }

    // Wire up this level's own connections, splicing entry/exit
    // boundary blocks into the concrete endpoint they lead to rather
    // than materializing them.
    let mut entry_targets: HashMap<String, (BlockId, usize)> = HashMap::new();
    let mut exit_sources: HashMap<String, (BlockId, usize)> = HashMap::new();

    for conn in &scope.connections {
        if skipped(&conn.from_block, &conn.to_block, &conn.enabled)? {
            continue;
        }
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
                out.fg.connect(sb, sp, db, dp)?;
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

/// Binds every param of a just-added block that references a live
/// variable to it.
fn bind_live_params(
    block_spec: &BlockSpec,
    full_id: &str,
    id: BlockId,
    env: &[Frame],
    fg: &mut Flowgraph,
) -> Result<(), LoadError> {
    for (param, value) in block_spec.params.iter() {
        let Some(name) = value.as_scalar().and_then(|t| t.strip_prefix('$')) else {
            continue;
        };
        let Some(variable) = lookup_live(env, name) else {
            continue;
        };
        fg.bind_variable(&variable, id, param)
            .map_err(|e| LoadError::LiveParam {
                id: full_id.to_string(),
                param: param.to_string(),
                variable: name.to_string(),
                message: e.to_string(),
            })?;
    }
    Ok(())
}

/// Evaluates an `enabled` condition against the visible variables.
fn enabled(condition: &Condition, id: &str, env: &[Frame]) -> Result<bool, LoadError> {
    condition
        .evaluate(|name| lookup_variable(env, name).cloned())
        .map_err(|message| LoadError::Condition {
            id: id.to_string(),
            message,
        })
}

/// `text`, or the value of the `string` variable it names if it is a
/// `$name` reference. `what` names the field, for errors.
fn resolve_text(
    full_id: &str,
    what: &'static str,
    text: &str,
    env: &[Frame],
) -> Result<String, LoadError> {
    let Some(name) = text.strip_prefix('$') else {
        return Ok(text.to_string());
    };
    match lookup_variable(env, name) {
        Some(Value::String(s)) => Ok(s.clone()),
        Some(other) => Err(LoadError::VariableTypeMismatch {
            id: full_id.to_string(),
            param: what,
            name: name.to_string(),
            expected: "string",
            found: other.data_type().name(),
        }),
        None => Err(LoadError::UnknownVariable {
            id: full_id.to_string(),
            param: what,
            name: name.to_string(),
        }),
    }
}

/// The block's `type`, with a `$name` reference resolved.
fn resolve_kind(namespace: &str, block: &BlockSpec, env: &[Frame]) -> Result<String, LoadError> {
    resolve_text(&namespaced(namespace, &block.id), "type", &block.kind, env)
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

/// Applies the root scope's `channels` overrides, after checking that no
/// scope inside it has any.
fn apply_channels(root: &ScopeSpec, fg: &mut Flowgraph) -> Result<(), LoadError> {
    fn nested(scope: &ScopeSpec) -> Option<(&str, &str)> {
        scope.scopes.iter().find_map(|inner| {
            inner
                .channels
                .keys()
                .next()
                .map(|channel| (inner.id.as_str(), channel.as_str()))
                .or_else(|| nested(inner))
        })
    }
    if let Some((scope, channel)) = nested(root) {
        return Err(LoadError::Channel {
            channel: channel.to_string(),
            message: format!("scope '{scope}' can't override channels; only the root scope can"),
        });
    }
    for (name, spec) in &root.channels {
        let error = |message: String| LoadError::Channel {
            channel: name.clone(),
            message,
        };
        let o = spec.to_override().map_err(error)?;
        fg.override_channel(name, o).map_err(|e| match e {
            crate::channel::ChannelError::Unknown(_) => error("no channel by that name".into()),
            e => error(e.to_string()),
        })?;
    }
    Ok(())
}

/// Applies one `listen` entry to listener `dst`.
fn apply_listen(
    namespace: &str,
    listen: &ListenSpec,
    dst: BlockId,
    fg: &mut Flowgraph,
) -> Result<(), String> {
    let port = match &listen.port {
        PortSpec::Index(i) => PortRef::Index(*i),
        PortSpec::Name(n) => match n.trim().parse::<usize>() {
            Ok(i) => PortRef::Index(i),
            Err(_) => PortRef::Name(n.clone()),
        },
    };
    let filters = listen
        .filters
        .iter()
        .map(|f| filter(namespace, f))
        .collect::<Result<Vec<_>, _>>()?;
    if let Some(loss) = &listen.policies.loss {
        let (kind, params) = loss.parts();
        let loss = crate::channel::policy::loss(kind, &params)?;
        fg.set_listener_loss(dst, port.clone(), Some(loss))
            .map_err(|e| e.to_string())?;
    }
    if filters.is_empty() {
        return Ok(());
    }
    fg.listen(dst, port, filters).map_err(|e| e.to_string())
}

/// The filter a spec writes, with block and scope ids taken as paths in
/// scope `namespace`.
pub(super) fn filter(namespace: &str, spec: &FilterSpec) -> Result<Filter, String> {
    let inline = match spec {
        FilterSpec::Name(name) => return crate::filter::named(name, &super::Params::new()),
        FilterSpec::Inline(inline) => inline,
    };
    let mut parts = Vec::new();
    if let Some(name) = &inline.use_ {
        parts.push(crate::filter::named(name, &inline.params)?);
    } else if !inline.params.is_empty() {
        return Err("'params' only goes with 'use'".to_string());
    }
    if !inline.from.is_empty() {
        parts.push(Filter::from(
            inline.from.iter().map(|b| namespaced(namespace, b)),
        ));
    }
    if !inline.ports.is_empty() {
        parts.push(Filter::ports(inline.ports.iter().cloned()));
    }
    if !inline.types.is_empty() {
        let types = inline
            .types
            .iter()
            .map(|t| {
                crate::dynamic::ItemType::from_str(t)
                    .map(crate::dynamic::ItemType::type_key)
                    .map_err(|e| e.to_string())
            })
            .collect::<Result<Vec<_>, _>>()?;
        parts.push(Filter::Types(types));
    }
    if let Some(scope) = &inline.scope {
        parts.push(Filter::scope(namespaced(namespace, scope)));
    }
    if let Some(depth) = inline.upstream {
        parts.push(Filter::Upstream(depth.0));
    }
    if let Some(depth) = inline.downstream {
        parts.push(Filter::Downstream(depth.0));
    }
    if !inline.any.is_empty() {
        let any = inline
            .any
            .iter()
            .map(|f| filter(namespace, f))
            .collect::<Result<Vec<_>, _>>()?;
        parts.push(Filter::Any(any));
    }
    if !inline.all.is_empty() {
        let all = inline
            .all
            .iter()
            .map(|f| filter(namespace, f))
            .collect::<Result<Vec<_>, _>>()?;
        parts.push(Filter::All(all));
    }
    if let Some(not) = &inline.not {
        parts.push(filter(namespace, not)?.not());
    }
    Ok(match parts.len() {
        1 => parts.remove(0),
        _ => Filter::All(parts),
    })
}
