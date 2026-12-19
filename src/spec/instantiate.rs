//! The instantiation engine: walks a parsed [`FlowgraphSpec`] and builds
//! it into a running [`Flowgraph`], recursing into `scope_ref` blocks and
//! resolving `$variable` references and scope-definition lookups outward
//! through enclosing scopes along the way. See the [`crate::spec`]
//! module docs for the visibility rules this implements.

use std::collections::{HashMap, HashSet};
use std::str::FromStr;

use crate::Flowgraph;
use crate::flowgraph::BlockId;
use crate::variable::{Access, DataType, Value, Variable};

use super::error::LoadError;
use super::loaded::LoadedFlowgraph;
use super::registry::build_block;
use super::schema::{FlowgraphSpec, ScopeSpec};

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
    scopes: HashMap<String, &'a ScopeSpec>,
}

pub(super) fn lookup_variable<'a>(env: &'a [Frame<'a>], name: &str) -> Option<&'a Value> {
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

/// Validates `spec.version` and instantiates its root scope into a fresh
/// [`Flowgraph`], returning the assembled [`LoadedFlowgraph`]. The entry
/// point [`super::from_json`] and its siblings all funnel through here.
pub(super) fn build(spec: FlowgraphSpec) -> Result<LoadedFlowgraph, LoadError> {
    if spec.version != super::LIBRARY_VERSION {
        return Err(LoadError::VersionMismatch {
            expected: super::LIBRARY_VERSION.to_string(),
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
        // Validated for schema completeness even though nothing in the
        // snapshot-resolution path below reads it yet -- see
        // `VariableSpec::access`'s doc comment.
        if let Some(access) = &var_spec.access {
            Access::from_str(access).map_err(|message| LoadError::InvalidVariableAccess {
                id: namespaced(namespace, &var_spec.id),
                message,
            })?;
        }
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
            super::ENTRY_KIND | super::EXIT_KIND if !allow_boundary => {
                return Err(LoadError::Scope {
                    context: namespaced(namespace, &block_spec.id),
                    message: format!("'{}' blocks are only valid inside a scope", block_spec.kind),
                });
            }
            super::ENTRY_KIND => entry_order.push(block_spec.id.clone()),
            super::EXIT_KIND => exit_order.push(block_spec.id.clone()),
            super::SCOPE_REF_KIND => {
                let scope_name = block_spec
                    .params
                    .scalar(super::SCOPE_PARAM)
                    .map(str::to_string)
                    .ok_or_else(|| LoadError::MissingParam {
                        id: namespaced(namespace, &block_spec.id),
                        param: super::SCOPE_PARAM,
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
                let message_capacity = block_spec
                    .settings
                    .message_buffer
                    .or(scope.settings.message_buffer);
                let block = build_block(block_spec, &full_id, env, message_capacity)?;
                let handle = fg.add_boxed(block);
                ids.insert(block_spec.id.clone(), handle);
                flat_ids.insert(full_id, handle);
            }
        }
    }

    // Wire up this level's own message connections. Unlike `connections`
    // below, these don't splice through entry/exit or scope_ref
    // boundaries -- only concrete blocks declared directly in this scope
    // instance (see `ScopeSpec::message_connections`'s doc comment).
    for conn in &scope.message_connections {
        let src = *ids
            .get(&conn.from_block)
            .ok_or_else(|| LoadError::UnknownBlockId(namespaced(namespace, &conn.from_block)))?;
        let dst = *ids
            .get(&conn.to_block)
            .ok_or_else(|| LoadError::UnknownBlockId(namespaced(namespace, &conn.to_block)))?;
        fg.connect_message(src, conn.from_port, dst, conn.to_port)?;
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
