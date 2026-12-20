//! Filters: which emitters a listener hears.
//!
//! Spec authors route indirect flow by giving each listener filters
//! ([`Flowgraph::listen`](crate::Flowgraph::listen)). Every emitter on
//! the listener's channel, of a type the listener accepts, that a filter
//! admits becomes a stream to the listener. A listener with several
//! filters hears what any of them admits.
//!
//! Most filters look only at the graph: which block sent a message, from
//! which port, of which type. The flowgraph works those out once, after
//! each change, into a table of streams. A [`Filter::payload`] filter
//! looks at each message, and runs once per message on the sending side.
//!
//! Named filters ([`register`], [`named`]) let specs use filters by
//! name: `"upstream"` is [`UPSTREAM`].
//!
//! Besides its blocks' emitters, a flowgraph has one of its own, for its
//! [`ErrorReport`](crate::ErrorReport)s on the `errors` channel. Only
//! [`Filter::Flowgraph`] and filters that don't ask about blocks
//! (`everything`, a type, the port name `errors`) admit it.

use std::any::TypeId;
use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, LazyLock, RwLock};

use crate::control::BlockRef;
use crate::flowgraph::BlockId;
use crate::indirect::Envelope;
use crate::spec::Params;

/// A port, by its index or its name.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum PortRef {
    Index(usize),
    Name(String),
}

impl From<usize> for PortRef {
    fn from(index: usize) -> Self {
        PortRef::Index(index)
    }
}

impl From<&str> for PortRef {
    fn from(name: &str) -> Self {
        PortRef::Name(name.to_string())
    }
}

impl From<String> for PortRef {
    fn from(name: String) -> Self {
        PortRef::Name(name)
    }
}

impl fmt::Display for PortRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PortRef::Index(i) => write!(f, "{i}"),
            PortRef::Name(n) => write!(f, "'{n}'"),
        }
    }
}

/// A message type, for [`Filter::Types`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TypeKey {
    pub id: TypeId,
    pub name: &'static str,
}

impl TypeKey {
    /// The key of type `T`.
    pub fn of<T: 'static>() -> Self {
        TypeKey {
            id: TypeId::of::<T>(),
            name: std::any::type_name::<T>(),
        }
    }
}

/// A test on each message's payload; see [`Filter::payload`].
pub type PayloadFn = Arc<dyn Fn(&Envelope) -> bool + Send + Sync>;

/// Which emitters a listener hears. See the [module docs](self).
#[derive(Clone)]
pub enum Filter {
    /// Admits what every filter in the list admits. An empty list admits
    /// everything ([`EVERYTHING`]).
    All(Vec<Filter>),
    /// Admits what any filter in the list admits. An empty list admits
    /// nothing.
    Any(Vec<Filter>),
    /// Admits what the filter doesn't.
    Not(Box<Filter>),
    /// Emitters of these blocks.
    From(Vec<BlockRef>),
    /// Emitters with these port names (`"alerts"`, or `"emit0"` for an
    /// unnamed one).
    Ports(Vec<String>),
    /// One emitter: a block's port.
    Emitter(BlockRef, PortRef),
    /// Emitters sending these types.
    Types(Vec<TypeKey>),
    /// Emitters of blocks with a direct-flow path into the listener's
    /// block of at most this many connections.
    Upstream(usize),
    /// Emitters of blocks the listener's block has a direct-flow path
    /// to, of at most this many connections.
    Downstream(usize),
    /// Emitters of blocks in this scope: blocks whose name is the scope's
    /// path followed by `.` (a spec's dotted paths).
    Scope(String),
    /// Emitters of blocks in the same scope as the listener's block.
    SameScope,
    /// The flowgraph's own emitter, which sends its
    /// [`ErrorReport`](crate::ErrorReport)s.
    Flowgraph,
    /// Messages whose payload passes the test.
    Payload(PayloadFn),
}

/// Every emitter.
pub const EVERYTHING: Filter = Filter::All(Vec::new());

/// Emitters of the blocks directly upstream of the listener's block.
pub const UPSTREAM: Filter = Filter::Upstream(1);

/// Emitters of the blocks directly downstream of the listener's block.
pub const DOWNSTREAM: Filter = Filter::Downstream(1);

impl Filter {
    /// Every emitter.
    pub fn everything() -> Self {
        EVERYTHING
    }

    /// Emitters of `blocks`.
    pub fn from<B: Into<BlockRef>>(blocks: impl IntoIterator<Item = B>) -> Self {
        Filter::From(blocks.into_iter().map(Into::into).collect())
    }

    /// Emitters named `names`.
    pub fn ports<S: Into<String>>(names: impl IntoIterator<Item = S>) -> Self {
        Filter::Ports(names.into_iter().map(Into::into).collect())
    }

    /// Emitter `port` of `block`.
    pub fn emitter(block: impl Into<BlockRef>, port: impl Into<PortRef>) -> Self {
        Filter::Emitter(block.into(), port.into())
    }

    /// Emitters sending `T`.
    pub fn of_type<T: 'static>() -> Self {
        Filter::Types(vec![TypeKey::of::<T>()])
    }

    /// Emitters of blocks in scope `path`.
    pub fn scope(path: impl Into<String>) -> Self {
        Filter::Scope(path.into())
    }

    /// Messages for which `test` returns true.
    pub fn payload(test: impl Fn(&Envelope) -> bool + Send + Sync + 'static) -> Self {
        Filter::Payload(Arc::new(test))
    }

    /// What both this and `other` admit.
    pub fn and(self, other: Filter) -> Self {
        match self {
            Filter::All(mut list) => {
                list.push(other);
                Filter::All(list)
            }
            this => Filter::All(vec![this, other]),
        }
    }

    /// What this or `other` admits.
    pub fn or(self, other: Filter) -> Self {
        match self {
            Filter::Any(mut list) => {
                list.push(other);
                Filter::Any(list)
            }
            this => Filter::Any(vec![this, other]),
        }
    }

    /// What this doesn't admit.
    #[allow(clippy::should_implement_trait)]
    pub fn not(self) -> Self {
        Filter::Not(Box::new(self))
    }

    /// Whether the filter looks at payloads anywhere.
    pub fn looks_at_payloads(&self) -> bool {
        match self {
            Filter::All(list) | Filter::Any(list) => list.iter().any(Filter::looks_at_payloads),
            Filter::Not(f) => f.looks_at_payloads(),
            Filter::Payload(_) => true,
            _ => false,
        }
    }

    /// Whether the filter admits an emitter: `Some` if the graph alone
    /// decides it, `None` if it depends on each message's payload.
    pub(crate) fn admits(&self, c: &Candidate) -> Option<bool> {
        match self {
            Filter::All(list) => {
                let mut unknown = false;
                for f in list {
                    match f.admits(c) {
                        Some(false) => return Some(false),
                        None => unknown = true,
                        Some(true) => {}
                    }
                }
                (!unknown).then_some(true)
            }
            Filter::Any(list) => {
                let mut unknown = false;
                for f in list {
                    match f.admits(c) {
                        Some(true) => return Some(true),
                        None => unknown = true,
                        Some(false) => {}
                    }
                }
                (!unknown).then_some(false)
            }
            Filter::Not(f) => f.admits(c).map(|b| !b),
            Filter::From(blocks) => Some(blocks.iter().any(|b| c.is_block(b))),
            Filter::Ports(names) => Some(names.iter().any(|n| n == c.port_name)),
            Filter::Emitter(block, port) => Some(
                c.is_block(block)
                    && match port {
                        PortRef::Index(i) => *i == c.port,
                        PortRef::Name(n) => n == c.port_name,
                    },
            ),
            Filter::Types(types) => Some(types.iter().any(|t| t.id == c.type_id)),
            Filter::Upstream(depth) => Some(
                c.block
                    .and_then(|b| c.upstream.get(&b))
                    .is_some_and(|d| d <= depth),
            ),
            Filter::Downstream(depth) => Some(
                c.block
                    .and_then(|b| c.downstream.get(&b))
                    .is_some_and(|d| d <= depth),
            ),
            Filter::Scope(path) => Some(
                c.block.is_some()
                    && c.label
                        .strip_prefix(path.as_str())
                        .is_some_and(|rest| rest.starts_with('.')),
            ),
            Filter::SameScope => {
                Some(c.block.is_some() && parent(c.label) == parent(c.listener_label))
            }
            Filter::Flowgraph => Some(c.block.is_none()),
            Filter::Payload(_) => None,
        }
    }

    /// The filter with every test of the graph replaced by its answer for
    /// `c`, leaving only payload tests to run per message.
    pub(crate) fn residual(&self, c: &Candidate) -> Filter {
        let constant = |b: bool| {
            if b {
                Filter::All(Vec::new())
            } else {
                Filter::Any(Vec::new())
            }
        };
        match self {
            Filter::All(list) => Filter::All(list.iter().map(|f| f.residual(c)).collect()),
            Filter::Any(list) => Filter::Any(list.iter().map(|f| f.residual(c)).collect()),
            Filter::Not(f) => Filter::Not(Box::new(f.residual(c))),
            Filter::Payload(test) => Filter::Payload(test.clone()),
            other => constant(other.admits(c).unwrap_or(false)),
        }
    }

    /// Whether a [`Filter::residual`] admits `envelope`.
    pub(crate) fn admits_payload(&self, envelope: &Envelope) -> bool {
        match self {
            Filter::All(list) => list.iter().all(|f| f.admits_payload(envelope)),
            Filter::Any(list) => list.iter().any(|f| f.admits_payload(envelope)),
            Filter::Not(f) => !f.admits_payload(envelope),
            Filter::Payload(test) => test(envelope),
            _ => false,
        }
    }
}

impl fmt::Debug for Filter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Filter::All(list) if list.is_empty() => f.write_str("Everything"),
            Filter::All(list) => f.debug_tuple("All").field(list).finish(),
            Filter::Any(list) => f.debug_tuple("Any").field(list).finish(),
            Filter::Not(inner) => f.debug_tuple("Not").field(inner).finish(),
            Filter::From(blocks) => f.debug_tuple("From").field(blocks).finish(),
            Filter::Ports(names) => f.debug_tuple("Ports").field(names).finish(),
            Filter::Emitter(block, port) => {
                f.debug_tuple("Emitter").field(block).field(port).finish()
            }
            Filter::Types(types) => f
                .debug_tuple("Types")
                .field(&types.iter().map(|t| t.name).collect::<Vec<_>>())
                .finish(),
            Filter::Upstream(d) => f.debug_tuple("Upstream").field(d).finish(),
            Filter::Downstream(d) => f.debug_tuple("Downstream").field(d).finish(),
            Filter::Scope(path) => f.debug_tuple("Scope").field(path).finish(),
            Filter::SameScope => f.write_str("SameScope"),
            Filter::Flowgraph => f.write_str("Flowgraph"),
            Filter::Payload(_) => f.write_str("Payload(..)"),
        }
    }
}

/// The part of a dotted path before its last `.`, or `""`.
fn parent(label: &str) -> &str {
    label.rsplit_once('.').map_or("", |(p, _)| p)
}

/// An emitter a filter is asked about, and the listener asking.
pub(crate) struct Candidate<'a> {
    /// `None` for the flowgraph's own emitter.
    pub(crate) block: Option<BlockId>,
    pub(crate) label: &'a str,
    pub(crate) port: usize,
    pub(crate) port_name: &'a str,
    pub(crate) type_id: TypeId,
    pub(crate) listener_label: &'a str,
    /// How many direct-flow connections each block upstream of the
    /// listener's block is away from it.
    pub(crate) upstream: &'a HashMap<BlockId, usize>,
    /// The same, downstream.
    pub(crate) downstream: &'a HashMap<BlockId, usize>,
}

impl Candidate<'_> {
    fn is_block(&self, block: &BlockRef) -> bool {
        match block {
            BlockRef::Id(id) => Some(*id) == self.block,
            BlockRef::Name(name) => self.block.is_some() && name == self.label,
        }
    }
}

/// Builds a named filter from the args a spec gives it.
pub type Factory = fn(&Params) -> Result<Filter, String>;

static NAMED: LazyLock<RwLock<HashMap<String, Factory>>> = LazyLock::new(|| {
    let mut named: HashMap<String, Factory> = HashMap::new();
    named.insert("everything".into(), |_| Ok(EVERYTHING));
    named.insert("upstream".into(), |args| Ok(Filter::Upstream(depth(args)?)));
    named.insert("downstream".into(), |args| {
        Ok(Filter::Downstream(depth(args)?))
    });
    named.insert("same_scope".into(), |_| Ok(Filter::SameScope));
    named.insert("flowgraph".into(), |_| Ok(Filter::Flowgraph));
    RwLock::new(named)
});

/// The `depth` arg of `upstream` and `downstream`: 1 if not given.
fn depth(args: &Params) -> Result<usize, String> {
    match args.scalar("depth") {
        None => Ok(1),
        Some(text) => match text.trim().parse::<usize>() {
            Ok(n) if n > 0 => Ok(n),
            _ => Err(format!(
                "'depth' must be a whole number above 0, not '{text}'"
            )),
        },
    }
}

/// Registers a named filter, so specs can use it by name. Replaces any
/// filter already registered under that name.
pub fn register(name: &str, factory: Factory) {
    NAMED
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .insert(name.to_string(), factory);
}

/// The filter registered as `name`, built from `args`.
pub fn named(name: &str, args: &Params) -> Result<Filter, String> {
    let factory = NAMED
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .get(name)
        .copied()
        .ok_or_else(|| format!("no filter named '{name}'"))?;
    factory(args).map_err(|e| format!("filter '{name}': {e}"))
}

/// The names of every registered filter, sorted.
pub fn names() -> Vec<String> {
    let mut names: Vec<String> = NAMED
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .keys()
        .cloned()
        .collect();
    names.sort();
    names
}
