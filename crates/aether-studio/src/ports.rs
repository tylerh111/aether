//! Works out each node's ports from the catalog (or, for `entry`,
//! `exit`, and `scope_ref`, from the scope definitions), and checks
//! connections against them.

use aether::catalog::{self, PortDescriptor, short_type_name};
use aether::spec::{self, BlockSpec};

use crate::document::{Channel, Document, Wire};

/// One port on a node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Port {
    /// The item type's full name, or `None` if it can't be known (an
    /// unconnected scope boundary, an unknown block kind). `None`
    /// connects to anything.
    pub type_name: Option<String>,
    pub label: Option<String>,
}

impl Port {
    fn from_descriptor(p: &PortDescriptor) -> Self {
        Self {
            type_name: Some(p.type_name().to_string()),
            label: p.label().map(str::to_string),
        }
    }

    fn any() -> Self {
        Self {
            type_name: None,
            label: None,
        }
    }

    /// The type for display: `f32`, `String`, or `?`.
    pub fn short_type(&self) -> String {
        self.type_name
            .as_deref()
            .map(short_type_name)
            .unwrap_or_else(|| "?".to_string())
    }

    /// Whether data of this port's type can flow into `other`.
    pub fn compatible(&self, other: &Port) -> bool {
        match (&self.type_name, &other.type_name) {
            (Some(a), Some(b)) => a == b,
            _ => true,
        }
    }
}

/// What a node is, for drawing and editing.
#[derive(Debug, Clone, Copy)]
pub enum NodeKind {
    /// A kind from [`aether::catalog`].
    Catalog(&'static catalog::BlockDescriptor),
    Entry,
    Exit,
    ScopeRef,
    /// A `type` the catalog doesn't know.
    Unknown,
}

impl PartialEq for NodeKind {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (NodeKind::Catalog(a), NodeKind::Catalog(b)) => a.kind() == b.kind(),
            _ => std::mem::discriminant(self) == std::mem::discriminant(other),
        }
    }
}

impl Eq for NodeKind {}

impl NodeKind {
    pub fn of(block: &BlockSpec) -> Self {
        Self::of_kind(&block.kind)
    }

    /// The node kind for `type` text `kind`.
    pub fn of_kind(kind: &str) -> Self {
        match kind {
            k if k == spec::ENTRY_KIND => NodeKind::Entry,
            k if k == spec::EXIT_KIND => NodeKind::Exit,
            k if k == spec::SCOPE_REF_KIND => NodeKind::ScopeRef,
            k => catalog::find(k).map_or(NodeKind::Unknown, NodeKind::Catalog),
        }
    }

    /// Like [`NodeKind::of`], but a `$name` type is resolved through the
    /// variables visible from scope `path`.
    pub fn resolve(doc: &Document, path: &[usize], block: &BlockSpec) -> Self {
        Self::of_kind(&doc.resolved_kind(path, block))
    }
}

/// Every port on one node.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NodePorts {
    pub inputs: Vec<Port>,
    pub outputs: Vec<Port>,
    pub message_inputs: Vec<Port>,
    pub message_outputs: Vec<Port>,
}

impl NodePorts {
    pub fn side(&self, channel: Channel, output: bool) -> &[Port] {
        match (channel, output) {
            (Channel::Data, false) => &self.inputs,
            (Channel::Data, true) => &self.outputs,
            (Channel::Message, false) => &self.message_inputs,
            (Channel::Message, true) => &self.message_outputs,
        }
    }
}

/// The ports of block `block` in scope `path`.
pub fn node_ports(doc: &Document, path: &[usize], block: &BlockSpec) -> NodePorts {
    node_ports_depth(doc, path, block, 0)
}

const MAX_DEPTH: usize = 16;

fn node_ports_depth(doc: &Document, path: &[usize], block: &BlockSpec, depth: usize) -> NodePorts {
    let ports = |list: &[PortDescriptor]| list.iter().map(Port::from_descriptor).collect();
    match NodeKind::resolve(doc, path, block) {
        NodeKind::Catalog(d) => NodePorts {
            inputs: ports(d.inputs()),
            outputs: ports(d.outputs()),
            message_inputs: ports(d.message_inputs()),
            message_outputs: ports(d.message_outputs()),
        },
        NodeKind::Entry => NodePorts {
            outputs: vec![boundary_port(doc, path, &block.id, true, depth)],
            ..Default::default()
        },
        NodeKind::Exit => NodePorts {
            inputs: vec![boundary_port(doc, path, &block.id, false, depth)],
            ..Default::default()
        },
        NodeKind::ScopeRef => {
            let target = block
                .params
                .scalar(spec::SCOPE_PARAM)
                .and_then(|name| doc.resolve_scope(path, name))
                .filter(|target| !path.starts_with(target));
            let Some(target) = target else {
                return used_ports(doc, path, &block.id);
            };
            let scope = doc.scope(&target);
            let of_kind = |kind: &str, entry: bool| -> Vec<Port> {
                scope
                    .blocks
                    .iter()
                    .filter(|b| b.kind == kind)
                    .map(|b| {
                        let mut port = boundary_port(doc, &target, &b.id, entry, depth + 1);
                        port.label = Some(b.id.clone());
                        port
                    })
                    .collect()
            };
            NodePorts {
                inputs: of_kind(spec::ENTRY_KIND, true),
                outputs: of_kind(spec::EXIT_KIND, false),
                ..Default::default()
            }
        }
        NodeKind::Unknown => used_ports(doc, path, &block.id),
    }
}

/// The type flowing through an `entry` (`entry == true`) or `exit`
/// block, taken from the port it's wired to inside the scope.
fn boundary_port(doc: &Document, path: &[usize], id: &str, entry: bool, depth: usize) -> Port {
    if depth > MAX_DEPTH {
        return Port::any();
    }
    let scope = doc.scope(path);
    let peer = scope.connections.iter().find_map(|c| {
        if entry && c.from_block == id {
            Some((c.to_block.as_str(), c.to_port, false))
        } else if !entry && c.to_block == id {
            Some((c.from_block.as_str(), c.from_port, true))
        } else {
            None
        }
    });
    let Some((peer_id, port, peer_is_output)) = peer else {
        return Port::any();
    };
    let Some(peer_block) = doc.block(path, peer_id) else {
        return Port::any();
    };
    if matches!(
        NodeKind::resolve(doc, path, peer_block),
        NodeKind::Entry | NodeKind::Exit
    ) {
        return Port::any();
    }
    let ports = node_ports_depth(doc, path, peer_block, depth + 1);
    let list = if peer_is_output {
        &ports.outputs
    } else {
        &ports.inputs
    };
    list.get(port)
        .cloned()
        .map_or_else(Port::any, |p| Port { label: None, ..p })
}

/// For a block whose ports can't be known, as many untyped ports as its
/// connections use, so they can still be drawn and removed.
fn used_ports(doc: &Document, path: &[usize], id: &str) -> NodePorts {
    let mut ports = NodePorts::default();
    let grow = |list: &mut Vec<Port>, port: usize| {
        while list.len() <= port {
            list.push(Port::any());
        }
    };
    for wire in doc.wires(path) {
        let (ins, outs) = match wire.channel {
            Channel::Data => (&mut ports.inputs, &mut ports.outputs),
            Channel::Message => (&mut ports.message_inputs, &mut ports.message_outputs),
        };
        if wire.from.block == id {
            grow(outs, wire.from.port);
        }
        if wire.to.block == id {
            grow(ins, wire.to.port);
        }
    }
    ports
}

/// Why `wire` can't be added to scope `path`, if it can't.
pub fn check_wire(doc: &Document, path: &[usize], wire: &Wire) -> Result<(), String> {
    let from = doc
        .block(path, &wire.from.block)
        .ok_or_else(|| format!("no block '{}'", wire.from.block))?;
    let to = doc
        .block(path, &wire.to.block)
        .ok_or_else(|| format!("no block '{}'", wire.to.block))?;
    if from.id == to.id {
        return Err("a block can't be connected to itself".to_string());
    }
    let (from_ports, to_ports) = (node_ports(doc, path, from), node_ports(doc, path, to));
    let out = from_ports
        .side(wire.channel, true)
        .get(wire.from.port)
        .ok_or_else(|| format!("'{}' has no output {}", from.id, wire.from.port))?;
    let inp = to_ports
        .side(wire.channel, false)
        .get(wire.to.port)
        .ok_or_else(|| format!("'{}' has no input {}", to.id, wire.to.port))?;
    if !out.compatible(inp) {
        return Err(format!(
            "type mismatch: '{}' produces {}, but '{}' expects {}",
            from.id,
            out.short_type(),
            to.id,
            inp.short_type()
        ));
    }
    if wire.channel == Channel::Message {
        for b in [from, to] {
            if !matches!(NodeKind::resolve(doc, path, b), NodeKind::Catalog(_)) {
                return Err(format!(
                    "'{}' is a {}; message connections only join concrete blocks",
                    b.id, b.kind
                ));
            }
        }
    }
    let boundary_taken = |id: &str, as_source: bool| {
        doc.wires(path).iter().any(|w| {
            w.channel == Channel::Data
                && if as_source {
                    w.from.block == id
                } else {
                    w.to.block == id
                }
        })
    };
    if NodeKind::resolve(doc, path, from) == NodeKind::Entry && boundary_taken(&from.id, true) {
        return Err(format!(
            "entry '{}' already has its one connection",
            from.id
        ));
    }
    if NodeKind::resolve(doc, path, to) == NodeKind::Exit && boundary_taken(&to.id, false) {
        return Err(format!("exit '{}' already has its one connection", to.id));
    }
    if NodeKind::resolve(doc, path, from) == NodeKind::Entry
        && NodeKind::resolve(doc, path, to) == NodeKind::Exit
    {
        return Err("an entry can't connect straight to an exit".to_string());
    }
    if doc.wires(path).contains(wire) {
        return Err("already connected".to_string());
    }
    Ok(())
}
