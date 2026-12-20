//! Finds problems in a document without building it, so nothing opens
//! files or sockets. Driven by [`aether::catalog`]: a new block kind's
//! params are checked as soon as it's in the catalog.
//!
//! Running the flowgraph (which builds it with the real loader) is the
//! final word. This catches most mistakes while editing.

use std::str::FromStr;

use aether::catalog::ParamDescriptor;
use aether::control::{BlockRef, Target, Writer, Writers};
use aether::spec::{self, BlockSpec, Condition, ParamValue, VariableSpec};
use aether::variable::{Access, DataType, Value};

use crate::document::{Document, Flow, ScopePath};
use crate::ports::{NodeKind, node_ports};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub severity: Severity,
    pub scope: ScopePath,
    /// The block the problem is about, if any.
    pub block: Option<String>,
    pub message: String,
}

/// Every problem in the document, errors first.
pub fn check(doc: &Document) -> Vec<Problem> {
    let mut out = Vec::new();
    if doc.spec.version != spec::LIBRARY_VERSION {
        out.push(Problem {
            severity: Severity::Error,
            scope: Vec::new(),
            block: None,
            message: format!(
                "spec version is '{}', but this build of aether is '{}'",
                doc.spec.version,
                spec::LIBRARY_VERSION
            ),
        });
    }
    if doc.spec.name.trim().is_empty() {
        out.push(Problem {
            severity: Severity::Error,
            scope: Vec::new(),
            block: None,
            message: "the flowgraph needs a name".to_string(),
        });
    }
    for path in doc.all_scope_paths() {
        check_scope(doc, &path, &mut out);
    }
    out.sort_by_key(|p| p.severity);
    out
}

/// Problems about one block, for the inspector.
pub fn problems_for<'a>(problems: &'a [Problem], scope: &[usize], block: &str) -> Vec<&'a Problem> {
    problems
        .iter()
        .filter(|p| p.scope == scope && p.block.as_deref() == Some(block))
        .collect()
}

fn check_scope(doc: &Document, path: &[usize], out: &mut Vec<Problem>) {
    let scope = doc.scope(path);
    let mut push = |severity, block: Option<&str>, message: String| {
        out.push(Problem {
            severity,
            scope: path.to_vec(),
            block: block.map(str::to_string),
            message,
        })
    };
    use Severity::{Error, Warning};

    // Variables.
    for (i, var) in scope.variables.iter().enumerate() {
        if scope.variables[..i].iter().any(|v| v.id == var.id) {
            push(Error, None, format!("duplicate variable '{}'", var.id));
        }
        match DataType::from_str(&var.data_type) {
            Err(e) => push(Error, None, format!("variable '{}': {e}", var.id)),
            Ok(t) => {
                let checked =
                    Value::parse(t, &var.value).and_then(|value| var.limits().check(&value));
                if let Err(e) = checked {
                    push(Error, None, format!("variable '{}': {e}", var.id));
                }
            }
        }
        if let Some(names) = &var.writers {
            match Writers::parse_list(names) {
                Err(e) => push(Error, None, format!("variable '{}': {e}", var.id)),
                Ok(_) if !var.live => push(
                    Error,
                    None,
                    format!("variable '{}': only a live variable has writers", var.id),
                ),
                Ok(w) if w.contains(Writer::Owner) => push(
                    Error,
                    None,
                    format!("variable '{}': 'owner' is for block params", var.id),
                ),
                Ok(_) => {}
            }
        }
        if let Some(access) = &var.access {
            match Access::from_str(access) {
                Err(e) => push(Error, None, format!("variable '{}': {e}", var.id)),
                Ok(_) if !var.live => push(
                    Warning,
                    None,
                    format!(
                        "variable '{}': access only has an effect on a live variable",
                        var.id
                    ),
                ),
                Ok(Access::Atomic) => {
                    if let Ok(t) = DataType::from_str(&var.data_type)
                        && !t.has_atomic_form()
                    {
                        push(
                            Error,
                            None,
                            format!("variable '{}': a {t} has no atomic form; use safe", var.id),
                        );
                    }
                }
                Ok(Access::Safe) => {}
            }
        }
    }

    // Child scope ids.
    for (i, child) in scope.scopes.iter().enumerate() {
        if scope.scopes[..i].iter().any(|s| s.id == child.id) {
            push(
                Error,
                None,
                format!("duplicate scope definition '{}'", child.id),
            );
        }
    }

    let variables = doc.visible_variables(path);
    let in_root = path.is_empty();

    // Blocks.
    for (i, block) in scope.blocks.iter().enumerate() {
        let id = Some(block.id.as_str());
        if scope.blocks[..i].iter().any(|b| b.id == block.id) {
            push(Error, id, format!("duplicate block id '{}'", block.id));
        }
        let kind = NodeKind::resolve(doc, path, block);
        if let Some(var_name) = block.kind.strip_prefix('$') {
            match variables.iter().find(|v| v.id == var_name) {
                None => push(
                    if in_root { Error } else { Warning },
                    id,
                    format!("type refers to unknown variable '${var_name}'"),
                ),
                Some(v) if v.data_type != DataType::String.name() => push(
                    Error,
                    id,
                    format!(
                        "type needs a string variable, but '${var_name}' is {}",
                        v.data_type
                    ),
                ),
                Some(_) => {}
            }
        }
        if let Some(cond) = &block.enabled {
            if matches!(kind, NodeKind::Entry | NodeKind::Exit) {
                push(
                    Error,
                    id,
                    format!("{} blocks can't be disabled", block.kind),
                );
            } else {
                check_condition(doc, path, cond, &mut |severity, message| {
                    push(severity, id, format!("enabled: {message}"))
                });
            }
        }
        match kind {
            NodeKind::Unknown if block.kind.starts_with('$') => {
                if let Some(Value::String(k)) = doc.variable_value(path, &block.kind[1..]) {
                    push(
                        Error,
                        id,
                        format!("unknown block type '{k}' (from {})", block.kind),
                    );
                }
            }
            NodeKind::Unknown => push(Error, id, format!("unknown block type '{}'", block.kind)),
            NodeKind::Entry | NodeKind::Exit if in_root => push(
                Error,
                id,
                format!("'{}' blocks are only valid inside a scope", block.kind),
            ),
            NodeKind::Entry | NodeKind::Exit => {
                let entry = block.kind == spec::ENTRY_KIND;
                let count = scope
                    .connections
                    .iter()
                    .filter(|c| {
                        if entry {
                            c.from_block == block.id
                        } else {
                            c.to_block == block.id
                        }
                    })
                    .count();
                if count != 1 {
                    push(
                        Error,
                        id,
                        format!("{} needs exactly one connection, has {count}", block.kind),
                    );
                }
            }
            NodeKind::ScopeRef => check_scope_ref(doc, path, block, &mut push),
            NodeKind::Catalog(d) => {
                for (name, value) in block.params.iter() {
                    let Some(param) = d.param_named(name) else {
                        push(
                            Error,
                            id,
                            format!("unknown param '{name}' for {}", d.kind()),
                        );
                        continue;
                    };
                    let kind = param.data_type();
                    if let ParamValue::Scalar(text) = value
                        && let Some(var_name) = text.strip_prefix('$')
                    {
                        match variables.iter().find(|v| v.id == var_name) {
                            // In a scope definition, a variable may come
                            // from wherever the scope is instantiated.
                            None => push(
                                if in_root { Error } else { Warning },
                                id,
                                format!("'{name}' refers to unknown variable '${var_name}'"),
                            ),
                            Some(v)
                                if !DataType::from_str(&v.data_type)
                                    .is_ok_and(|t| kind.accepts(t)) =>
                            {
                                push(
                                    Error,
                                    id,
                                    format!(
                                        "'{name}' needs a {} variable, but '${var_name}' is {}",
                                        kind.name(),
                                        v.data_type
                                    ),
                                )
                            }
                            // The variable's own value must suit the param.
                            Some(v) if let Some(e) = limit_error(param, v) => {
                                push(Error, id, format!("'{name}' from '${var_name}': {e}"))
                            }
                            Some(v) if v.live && !param.is_live() => push(
                                Error,
                                id,
                                format!(
                                    "'{name}' can't follow live variable '${var_name}': it can't change while the flowgraph runs"
                                ),
                            ),
                            Some(v) if v.live && !param.is_settable() => push(
                                Error,
                                id,
                                format!(
                                    "'{name}' can't follow live variable '${var_name}': the block sets it itself"
                                ),
                            ),
                            Some(_) => {}
                        }
                        continue;
                    }
                    if !kind.is_list() && value.as_scalar().is_none() {
                        push(Error, id, format!("'{name}' takes one value, not a list"));
                        continue;
                    }
                    let text = value.to_list().join(", ");
                    let literal = if kind.is_list() {
                        text.as_str()
                    } else {
                        value.as_scalar().unwrap()
                    };
                    if let Err(e) = param.validate_literal(literal) {
                        push(Error, id, format!("'{name}': {e}"));
                    }
                }
                if let Some(target) = setter_target(d.kind(), block) {
                    check_setter_target(doc, path, &target, &mut |severity, message| {
                        push(severity, id, message)
                    });
                }
                for param in d.params().iter().filter(|p| p.is_required()) {
                    if block.params.get(param.name()).is_none() {
                        push(
                            Error,
                            id,
                            format!("missing required param '{}'", param.name()),
                        );
                    }
                }
            }
        }
    }

    // Connection conditions.
    let conditions = scope
        .connections
        .iter()
        .map(|c| (&c.to_block, c.enabled.as_ref()))
        .chain(
            scope
                .message_connections
                .iter()
                .map(|c| (&c.to_block, c.enabled.as_ref())),
        );
    for (to, cond) in conditions {
        if let Some(cond) = cond {
            check_condition(doc, path, cond, &mut |severity, message| {
                push(severity, Some(to), format!("connection enabled: {message}"))
            });
        }
    }

    // Connections.
    for wire in doc.wires(path) {
        let label = match wire.flow {
            Flow::Direct => "connection",
            Flow::Indirect => "message connection",
        };
        let (Some(from), Some(to)) = (
            doc.block(path, &wire.from.block),
            doc.block(path, &wire.to.block),
        ) else {
            push(
                Error,
                None,
                format!(
                    "{label} {} → {} refers to a missing block",
                    wire.from.block, wire.to.block
                ),
            );
            continue;
        };
        let (fp, tp) = (node_ports(doc, path, from), node_ports(doc, path, to));
        let out_port = fp.side(wire.flow, true).get(wire.from.port);
        let in_port = tp.side(wire.flow, false).get(wire.to.port);
        match (out_port, in_port) {
            (None, _) => push(
                Error,
                Some(&from.id),
                format!("{label} uses missing output {}", wire.from.port),
            ),
            (_, None) => push(
                Error,
                Some(&to.id),
                format!("{label} uses missing input {}", wire.to.port),
            ),
            (Some(o), Some(i)) if !o.compatible(i) => push(
                Error,
                Some(&to.id),
                format!(
                    "{label} from '{}' carries {}, but input {} expects {}",
                    from.id,
                    o.short_type(),
                    wire.to.port,
                    i.short_type()
                ),
            ),
            _ => {}
        }
        if wire.flow == Flow::Indirect {
            for b in [from, to] {
                if !matches!(NodeKind::resolve(doc, path, b), NodeKind::Catalog(_)) {
                    push(
                        Error,
                        Some(&b.id),
                        "message connections only join concrete blocks".to_string(),
                    );
                }
            }
        }
    }

    // Channel overrides: root scope only; overriding a built-in channel
    // changes behavior the guides describe, so it's worth a warning.
    for (name, spec) in &scope.channels {
        if !path.is_empty() {
            push(
                Error,
                None,
                format!("channel '{name}': only the root scope can override channels"),
            );
            continue;
        }
        let o = match spec.to_override() {
            Ok(o) => o,
            Err(e) => {
                push(Error, None, format!("channel '{name}': {e}"));
                continue;
            }
        };
        let aspects = o.aspects().join(", ");
        if let Err(e) = aether::Flowgraph::new().override_channel(name, o) {
            push(Error, None, format!("channel '{name}': {e}"));
        } else if aether::channel::is_builtin(name) && !aspects.is_empty() {
            push(
                Warning,
                None,
                format!("overrides built-in channel '{name}': {aspects}"),
            );
        }
    }

    // What listeners hear.
    for listen in &scope.listen {
        if !scope.blocks.iter().any(|b| b.id == listen.block) {
            push(
                Error,
                None,
                format!("listen entry for unknown block '{}'", listen.block),
            );
            continue;
        }
        for filter in &listen.filters {
            if let Err(e) = filter.to_filter() {
                push(Error, Some(&listen.block), format!("listen: {e}"));
            }
        }
    }

    // Unconnected data inputs never close, so the block never finishes.
    for block in &scope.blocks {
        if !matches!(
            NodeKind::resolve(doc, path, block),
            NodeKind::Catalog(_) | NodeKind::ScopeRef
        ) || doc.block_enabled(path, block) == Ok(false)
        {
            continue;
        }
        let ports = node_ports(doc, path, block);
        for i in 0..ports.inputs.len() {
            let connected = scope
                .connections
                .iter()
                .any(|c| c.to_block == block.id && c.to_port == i);
            if !connected {
                push(
                    Warning,
                    Some(&block.id),
                    format!("input {i} is not connected"),
                );
            }
        }
    }
}

/// What a setter block changes, if `block` is one: `setter`'s `target`,
/// `param_setter`'s `block` and `param`, or `variable_setter`'s
/// `variable`. Unparsable text comes back as an `Err`.
pub fn setter_target(kind: &str, block: &BlockSpec) -> Option<Result<Target, String>> {
    let scalar = |name| block.params.scalar(name).map(str::to_string);
    match kind {
        "setter" => Some(Target::parse(&scalar("target")?).map_err(|e| e.to_string())),
        "param_setter" => Some(Ok(Target::param(scalar("block")?, scalar("param")?))),
        "variable_setter" => Some(Ok(Target::variable(scalar("variable")?))),
        _ => None,
    }
}

/// Checks that a setter's target exists: a live param of a block in the
/// same scope, or a live variable visible from it.
fn check_setter_target(
    doc: &Document,
    path: &[usize],
    target: &Result<Target, String>,
    push: &mut impl FnMut(Severity, String),
) {
    use Severity::{Error, Warning};
    match target {
        Err(e) => push(Error, format!("target: {e}")),
        Ok(Target::Variable(name)) => {
            match doc.visible_variables(path).iter().find(|v| v.id == *name) {
                Some(v) if v.live && !variable_writers(v).contains(Writer::Graph) => push(
                    Error,
                    format!(
                        "variable '{name}' can't be set by blocks in the flowgraph; its writers are: {}",
                        variable_writers(v)
                    ),
                ),
                Some(v) if v.live => {}
                Some(_) => push(
                    Error,
                    format!("variable '{name}' isn't live, so it can't be set while running"),
                ),
                // In a scope definition, it may come from where the scope
                // is used.
                None => push(
                    if path.is_empty() { Error } else { Warning },
                    format!("no live variable '{name}' is visible here"),
                ),
            }
        }
        // The loader doesn't check these (a change to a missing block
        // fails when the setter fires), so they're warnings.
        Ok(Target::Param { block, param }) => {
            let BlockRef::Name(block) = block else {
                return;
            };
            let Some(spec) = doc.block(path, block) else {
                push(
                    Warning,
                    format!("no block '{block}' in this scope to change"),
                );
                return;
            };
            if let NodeKind::Catalog(d) = NodeKind::resolve(doc, path, spec) {
                match d.param_named(param) {
                    Some(p) if p.writable_by() == Writers::OWNER => push(
                        Warning,
                        format!("'{block}' sets '{param}' itself, so it can't be changed"),
                    ),
                    Some(p) if p.is_live() && !p.writable_by().contains(Writer::Graph) => push(
                        Warning,
                        format!(
                            "'{block}' lets only {} set '{param}', not blocks in the flowgraph",
                            p.writable_by()
                        ),
                    ),
                    Some(p) if p.is_live() => {}
                    _ => push(
                        Warning,
                        format!("'{block}' ({}) has no live param '{param}'", d.kind()),
                    ),
                }
            }
        }
    }
}

/// Who may set variable `var` while running: what it lists, or code and
/// the graph if it lists nothing (or something unreadable, which is
/// reported with the variable).
pub fn variable_writers(var: &VariableSpec) -> Writers {
    var.writers
        .as_ref()
        .and_then(|names| Writers::parse_list(names).ok())
        .unwrap_or(Writers::LIVE)
}

/// Why variable `var`'s value doesn't suit `param` (out of its limits,
/// say), if it doesn't. A value that doesn't parse is reported with the
/// variable itself.
fn limit_error(param: &ParamDescriptor, var: &VariableSpec) -> Option<String> {
    let data_type = DataType::from_str(&var.data_type).ok()?;
    let value = Value::parse(data_type, &var.value).ok()?;
    param.coerce(&value).err()
}

/// Checks an `enabled` condition. In a scope definition an unknown
/// variable is only a warning: it may come from where the scope is used.
fn check_condition(
    doc: &Document,
    path: &[usize],
    cond: &Condition,
    push: &mut impl FnMut(Severity, String),
) {
    if let Err(e) = doc.condition(path, Some(cond)) {
        let name = cond.0.trim().trim_start_matches('!').trim_start();
        let unknown = name
            .strip_prefix('$')
            .is_some_and(|n| !doc.visible_variables(path).iter().any(|v| v.id == n));
        let severity = if unknown && !path.is_empty() {
            Severity::Warning
        } else {
            Severity::Error
        };
        push(severity, e);
    }
}

fn check_scope_ref(
    doc: &Document,
    path: &[usize],
    block: &BlockSpec,
    push: &mut impl FnMut(Severity, Option<&str>, String),
) {
    let id = Some(block.id.as_str());
    for (name, _) in block.params.iter() {
        if name != spec::SCOPE_PARAM {
            push(
                Severity::Error,
                id,
                format!("unknown param '{name}' for scope_ref"),
            );
        }
    }
    let Some(name) = block.params.scalar(spec::SCOPE_PARAM) else {
        push(Severity::Error, id, "scope_ref needs a scope".to_string());
        return;
    };
    let Some(target) = doc.resolve_scope(path, name) else {
        push(
            Severity::Error,
            id,
            format!("no scope named '{name}' is visible here"),
        );
        return;
    };
    if path.starts_with(&target) {
        push(
            Severity::Error,
            id,
            format!("'{name}' contains this block, so referring to it is a cycle"),
        );
        return;
    }
    let target_vars = &doc.scope(&target).variables;
    for ov in &block.params.variable_overrides {
        match target_vars.iter().find(|v| v.id == ov.id) {
            None => push(
                Severity::Error,
                id,
                format!("scope '{name}' has no variable '{}' to override", ov.id),
            ),
            Some(v) => {
                if let Ok(t) = DataType::from_str(&v.data_type)
                    && let Err(e) = Value::parse(t, &ov.value)
                {
                    push(Severity::Error, id, format!("override '{}': {e}", ov.id));
                }
            }
        }
    }
}
