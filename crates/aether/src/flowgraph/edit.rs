//! Changing a flowgraph's shape: adding, removing and replacing blocks,
//! and connecting and disconnecting ports, also while it runs.
//!
//! An [`Edit`] is a list of such changes, applied together or not at
//! all: [`Flowgraph::apply`] applies one straight away, and
//! [`Handle::apply`](crate::control::Handle::apply) queues one for the
//! scheduler to apply between rounds, like any other change made through
//! a handle. The single-change methods on [`Flowgraph`] and
//! [`Handle`](crate::control::Handle) (such as [`Flowgraph::remove`])
//! are one-change edits.
//!
//! # End of stream
//!
//! An input is closed once it has at least one upstream output and every
//! one of them has closed. An input with no upstream is open: it waits.
//! So:
//!
//! - Removing a block, or disconnecting it, never closes anything
//!   downstream. A block whose upstream was taken away waits for a new
//!   one.
//! - A block that finished because its inputs closed starts again if an
//!   input opens: a new upstream is connected, or the closed one is
//!   taken away. Its outputs reopen, so the blocks downstream of it start
//!   again too. A block that finished for its own reasons (a source that
//!   ran out) stays finished unless it is replaced.
//!
//! # Data in flight
//!
//! - A replaced block's waiting input items and messages move to its
//!   replacement, input by input, where the two carry the same type.
//!   Whatever the old block held inside itself is lost with it.
//! - A removed block's waiting items are dropped with it. Items it
//!   already pushed downstream stay there.

use std::any::TypeId;
use std::fmt;
use std::sync::{Arc, Weak};

use crate::Block;
use crate::catalog;
use crate::channel::ChannelError;
use crate::control::{BlockRef, Shared};
use crate::filter::{Filter, PortRef};
use crate::spec::Params;

#[cfg(doc)]
use super::Flowgraph;
use super::block_id::BlockId;

/// Which flow a [`Connection`] belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ConnectionKind {
    /// Direct flow: an output wired to an input
    /// ([`Flowgraph::connect`]).
    Direct,
    /// Indirect flow: an emitter to a listener
    /// ([`Flowgraph::connect_message`]).
    Indirect,
}

/// One connection in a flowgraph: output `src_port` of `src` to input
/// `dst_port` of `dst`. See [`Flowgraph::connections`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Connection {
    pub kind: ConnectionKind,
    pub src: BlockId,
    pub src_port: usize,
    pub dst: BlockId,
    pub dst_port: usize,
}

impl Connection {
    /// Whether `block` is at either end.
    pub fn touches(&self, block: BlockId) -> bool {
        self.src == block || self.dst == block
    }
}

/// Why an [`Edit`] couldn't be applied. A failed edit changes nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditError {
    /// No block has that name, or the id is of a removed block.
    UnknownBlock(String),
    /// Another block already has that name.
    DuplicateName(String),
    /// No block kind has that name.
    UnknownKind(String),
    /// The block has no such port, e.g. `"output 2"`.
    NoPort { block: String, port: String },
    /// The two ports carry different item types.
    TypeMismatch(String),
    /// The two ports are already connected.
    AlreadyConnected(String),
    /// The two ports aren't connected.
    NotConnected(String),
    /// A replacement doesn't have the ports the old block's connections
    /// use.
    Incompatible { block: String, message: String },
    /// A new block couldn't be built.
    Build { block: String, message: String },
    /// A new block has a port on a channel that isn't defined, or on a
    /// channel of the other flow.
    Channel(ChannelError),
}

impl From<ChannelError> for EditError {
    fn from(e: ChannelError) -> Self {
        EditError::Channel(e)
    }
}

impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EditError::UnknownBlock(b) => write!(f, "no block named '{b}'"),
            EditError::DuplicateName(b) => write!(f, "a block named '{b}' already exists"),
            EditError::UnknownKind(k) => write!(f, "no block kind named '{k}'"),
            EditError::NoPort { block, port } => write!(f, "block '{block}' has no {port}"),
            EditError::TypeMismatch(message) => f.write_str(message),
            EditError::AlreadyConnected(c) => write!(f, "{c} is already connected"),
            EditError::NotConnected(c) => write!(f, "{c} isn't connected"),
            EditError::Incompatible { block, message } => {
                write!(f, "can't replace block '{block}': {message}")
            }
            EditError::Build { block, message } => {
                write!(f, "can't build block '{block}': {message}")
            }
            EditError::Channel(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for EditError {}

/// Builds a block on the thread that applies the edit.
pub(crate) type Factory = Box<dyn FnOnce() -> Box<dyn Block> + Send>;

/// How an edit gets a new block.
pub(crate) enum Recipe {
    /// A catalog kind with its params.
    Kind {
        kind: &'static catalog::BlockDescriptor,
        params: Params,
        message_capacity: Option<usize>,
    },
    /// Code that builds the block.
    Factory(Factory),
    /// A block that's already built, handed to
    /// [`Flowgraph::replace`] directly rather than kept in the edit
    /// (blocks can't be sent to other threads; edits can).
    Given,
}

/// One change in an edit.
pub(crate) enum Op {
    Add {
        id: BlockId,
        recipe: Recipe,
    },
    Replace {
        block: BlockRef,
        recipe: Recipe,
    },
    Remove {
        block: BlockRef,
    },
    Connect(Link),
    Disconnect(Link),
    Listen {
        dst: BlockRef,
        port: PortRef,
        filter: Filter,
    },
    Unlisten {
        dst: BlockRef,
        port: PortRef,
    },
}

/// A connection as an edit names it: blocks by id or name.
pub(crate) struct Link {
    pub(crate) kind: ConnectionKind,
    pub(crate) src: BlockRef,
    pub(crate) src_port: usize,
    pub(crate) dst: BlockRef,
    pub(crate) dst_port: usize,
}

/// A list of changes to a flowgraph's shape, applied together or not at
/// all. Get one from [`Flowgraph::edit`] or
/// [`Handle::edit`](crate::control::Handle::edit), and apply it with
/// [`Flowgraph::apply`] or [`Handle::apply`](crate::control::Handle::apply).
/// See the [module docs](self) for what happens to the stream.
///
/// Blocks are named by [`BlockId`] or by name. A block an edit adds gets
/// its id, and its name, straight away, so later changes in the same
/// edit (or in later edits) can use them; if the edit fails, or is
/// dropped without being applied, the id is never used.
///
/// ```
/// use aether::blocks::{VectorSink, VectorSource};
/// use aether::spec::Params;
/// use aether::Flowgraph;
///
/// let mut fg = Flowgraph::new();
/// let src = fg.add(VectorSource::new("src", vec![1.0_f32, 2.0]));
/// let dst = fg.add(VectorSink::<f32>::new("dst"));
/// fg.connect(src, 0, dst, 0).unwrap();
///
/// // Put a gain between the two.
/// let mut edit = fg.edit();
/// let amp = edit.add_kind("scale", "amp", &Params::new().with("gain", "10")).unwrap();
/// edit.disconnect(src, 0, dst, 0)
///     .connect(src, 0, amp, 0)
///     .connect(amp, 0, dst, 0);
/// fg.apply(edit).unwrap();
///
/// fg.run();
/// assert_eq!(fg.get::<VectorSink<f32>>(dst).unwrap().data(), &[10.0, 20.0]);
/// ```
#[must_use = "an edit does nothing until it's applied"]
pub struct Edit {
    shared: Weak<Shared>,
    pub(crate) ops: Vec<Op>,
    /// Ids this edit reserved, to give back if it's never applied.
    pub(crate) reserved: Vec<BlockId>,
}

impl fmt::Debug for Edit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Edit")
            .field("changes", &self.ops.len())
            .finish_non_exhaustive()
    }
}

impl Edit {
    pub(crate) fn new(shared: &Arc<Shared>) -> Self {
        Edit {
            shared: Arc::downgrade(shared),
            ops: Vec::new(),
            reserved: Vec::new(),
        }
    }

    /// Whether the edit has no changes.
    pub fn is_empty(&self) -> bool {
        self.ops.is_empty()
    }

    /// How many changes the edit has.
    pub fn len(&self) -> usize {
        self.ops.len()
    }

    fn reserve(&mut self, name: &str) -> Result<BlockId, EditError> {
        let shared = self
            .shared
            .upgrade()
            .ok_or_else(|| EditError::UnknownBlock(name.to_string()))?;
        let id = shared.state().reserve(name.to_string(), true)?;
        self.reserved.push(id);
        Ok(id)
    }

    /// Adds a block of catalog kind `kind`, called `name`, built from
    /// `params` (see [`Flowgraph::add_kind`]). A `$name` param takes the
    /// live variable's value when the block is built; it doesn't follow
    /// the variable (use [`Flowgraph::bind_variable`] for that). The
    /// block runs after every block already in the flowgraph.
    pub fn add_kind(
        &mut self,
        kind: &str,
        name: &str,
        params: &Params,
    ) -> Result<BlockId, EditError> {
        let kind = find_kind(kind)?;
        let id = self.reserve(name)?;
        self.ops.push(Op::Add {
            id,
            recipe: Recipe::Kind {
                kind,
                params: params.clone(),
                message_capacity: None,
            },
        });
        Ok(id)
    }

    /// Adds a block that `make` builds, called `name`. `make` runs when
    /// the edit is applied, on the thread running the flowgraph, so it
    /// can be sent to that thread even though blocks can't.
    pub fn add_with<B: Block>(
        &mut self,
        name: &str,
        make: impl FnOnce() -> B + Send + 'static,
    ) -> Result<BlockId, EditError> {
        let id = self.reserve(name)?;
        self.ops.push(Op::Add {
            id,
            recipe: Recipe::Factory(Box::new(move || Box::new(make()))),
        });
        Ok(id)
    }

    /// Replaces `block` with a new block of catalog kind `kind`, built
    /// from `params`. The replacement keeps the block's id, name and
    /// connections, so it must have the ports they use, carrying the
    /// same types. Params that followed a live variable follow it again
    /// where the replacement has them.
    pub fn replace_kind(
        &mut self,
        block: impl Into<BlockRef>,
        kind: &str,
        params: &Params,
    ) -> Result<&mut Self, EditError> {
        let kind = find_kind(kind)?;
        self.ops.push(Op::Replace {
            block: block.into(),
            recipe: Recipe::Kind {
                kind,
                params: params.clone(),
                message_capacity: None,
            },
        });
        Ok(self)
    }

    /// Replaces `block` with the block `make` builds; see
    /// [`Edit::replace_kind`] and [`Edit::add_with`].
    pub fn replace_with<B: Block>(
        &mut self,
        block: impl Into<BlockRef>,
        make: impl FnOnce() -> B + Send + 'static,
    ) -> &mut Self {
        self.ops.push(Op::Replace {
            block: block.into(),
            recipe: Recipe::Factory(Box::new(move || Box::new(make()))),
        });
        self
    }

    /// Removes `block` and every connection to and from it.
    pub fn remove(&mut self, block: impl Into<BlockRef>) -> &mut Self {
        self.ops.push(Op::Remove {
            block: block.into(),
        });
        self
    }

    /// Connects output `src_port` of `src` to input `dst_port` of
    /// `dst`; see [`Flowgraph::connect`].
    pub fn connect(
        &mut self,
        src: impl Into<BlockRef>,
        src_port: usize,
        dst: impl Into<BlockRef>,
        dst_port: usize,
    ) -> &mut Self {
        self.link(ConnectionKind::Direct, src, src_port, dst, dst_port, true)
    }

    /// Disconnects output `src_port` of `src` from input
    /// `dst_port` of `dst`.
    pub fn disconnect(
        &mut self,
        src: impl Into<BlockRef>,
        src_port: usize,
        dst: impl Into<BlockRef>,
        dst_port: usize,
    ) -> &mut Self {
        self.link(ConnectionKind::Direct, src, src_port, dst, dst_port, false)
    }

    /// Connects emitter `src_port` of `src` to listener `dst_port`
    /// of `dst`; see [`Flowgraph::connect_message`].
    pub fn connect_message(
        &mut self,
        src: impl Into<BlockRef>,
        src_port: usize,
        dst: impl Into<BlockRef>,
        dst_port: usize,
    ) -> &mut Self {
        self.link(ConnectionKind::Indirect, src, src_port, dst, dst_port, true)
    }

    /// Disconnects emitter `src_port` of `src` from listener
    /// `dst_port` of `dst`.
    pub fn disconnect_message(
        &mut self,
        src: impl Into<BlockRef>,
        src_port: usize,
        dst: impl Into<BlockRef>,
        dst_port: usize,
    ) -> &mut Self {
        self.link(
            ConnectionKind::Indirect,
            src,
            src_port,
            dst,
            dst_port,
            false,
        )
    }

    /// Makes listener `port` of `dst` also hear the emitters `filters`
    /// admit (any of them); see [`Flowgraph::listen`].
    pub fn listen(
        &mut self,
        dst: impl Into<BlockRef>,
        port: impl Into<PortRef>,
        filters: impl IntoIterator<Item = Filter>,
    ) -> &mut Self {
        let mut filters: Vec<Filter> = filters.into_iter().collect();
        let filter = if filters.len() == 1 {
            filters.remove(0)
        } else {
            Filter::Any(filters)
        };
        self.ops.push(Op::Listen {
            dst: dst.into(),
            port: port.into(),
            filter,
        });
        self
    }

    /// Takes away everything listener `port` of `dst` was made to hear,
    /// [`Edit::connect_message`] included; see [`Flowgraph::unlisten`].
    pub fn unlisten(&mut self, dst: impl Into<BlockRef>, port: impl Into<PortRef>) -> &mut Self {
        self.ops.push(Op::Unlisten {
            dst: dst.into(),
            port: port.into(),
        });
        self
    }

    fn link(
        &mut self,
        kind: ConnectionKind,
        src: impl Into<BlockRef>,
        src_port: usize,
        dst: impl Into<BlockRef>,
        dst_port: usize,
        connect: bool,
    ) -> &mut Self {
        let link = Link {
            kind,
            src: src.into(),
            src_port,
            dst: dst.into(),
            dst_port,
        };
        self.ops.push(if connect {
            Op::Connect(link)
        } else {
            Op::Disconnect(link)
        });
        self
    }

    /// Takes the changes out, so dropping the edit gives nothing back.
    pub(crate) fn take(&mut self) -> (Vec<Op>, Vec<BlockId>) {
        (
            std::mem::take(&mut self.ops),
            std::mem::take(&mut self.reserved),
        )
    }
}

impl Drop for Edit {
    /// Gives back the ids of blocks the edit would have added.
    fn drop(&mut self) {
        if self.reserved.is_empty() {
            return;
        }
        let Some(shared) = self.shared.upgrade() else {
            return;
        };
        // Nothing drops an edit while holding the registry's lock.
        let mut state = shared.state();
        for id in self.reserved.drain(..) {
            state.release(id);
        }
    }
}

fn find_kind(kind: &str) -> Result<&'static catalog::BlockDescriptor, EditError> {
    catalog::find(kind).ok_or_else(|| EditError::UnknownKind(kind.to_string()))
}

/// What an edit needs to know of one port.
#[derive(Clone)]
pub(crate) struct PortInfo {
    pub(crate) type_id: TypeId,
    pub(crate) type_name: &'static str,
    pub(crate) channel: &'static str,
    pub(crate) name: String,
    /// An untyped listener, which hears any type.
    pub(crate) untyped: bool,
}

/// A port's name: the one its block gave it, or `prefix` and its index.
pub(crate) fn port_name(given: Option<&str>, prefix: &str, index: usize) -> String {
    given.map_or_else(|| format!("{prefix}{index}"), str::to_string)
}

/// A block's ports, for checking an edit before it's applied.
#[derive(Clone)]
pub(crate) struct Ports {
    pub(crate) inputs: Vec<PortInfo>,
    pub(crate) outputs: Vec<PortInfo>,
    pub(crate) listeners: Vec<PortInfo>,
    pub(crate) emitters: Vec<PortInfo>,
}

impl Ports {
    pub(crate) fn of(block: &dyn Block) -> Self {
        let info = |type_id, type_name, channel, name: Option<&str>, prefix, i| PortInfo {
            type_id,
            type_name,
            channel,
            name: port_name(name, prefix, i),
            untyped: false,
        };
        Ports {
            inputs: (0..block.num_inputs())
                .map(|i| {
                    let p = block.input(i);
                    info(
                        p.type_id(),
                        p.type_name(),
                        p.channel(),
                        p.port_name(),
                        "in",
                        i,
                    )
                })
                .collect(),
            outputs: (0..block.num_outputs())
                .map(|i| {
                    let p = block.output(i);
                    info(
                        p.type_id(),
                        p.type_name(),
                        p.channel(),
                        p.port_name(),
                        "out",
                        i,
                    )
                })
                .collect(),
            listeners: (0..block.num_listeners())
                .map(|i| {
                    let p = block.listener(i);
                    PortInfo {
                        untyped: p.is_untyped(),
                        ..info(
                            p.type_id(),
                            p.type_name(),
                            p.channel(),
                            p.port_name(),
                            "listen",
                            i,
                        )
                    }
                })
                .collect(),
            emitters: (0..block.num_emitters())
                .map(|i| {
                    let p = block.emitter(i);
                    info(
                        p.type_id(),
                        p.type_name(),
                        p.channel(),
                        p.port_name(),
                        "emit",
                        i,
                    )
                })
                .collect(),
        }
    }

    /// Output (`out`) or input port `port` of a connection of `kind`, or
    /// a description of the missing port.
    pub(crate) fn port(
        &self,
        kind: ConnectionKind,
        out: bool,
        port: &PortRef,
    ) -> Result<(usize, &PortInfo), String> {
        let (list, what) = match (kind, out) {
            (ConnectionKind::Direct, true) => (&self.outputs, "output"),
            (ConnectionKind::Direct, false) => (&self.inputs, "input"),
            (ConnectionKind::Indirect, true) => (&self.emitters, "emitter"),
            (ConnectionKind::Indirect, false) => (&self.listeners, "listener"),
        };
        let found = match port {
            PortRef::Index(i) => list.get(*i).map(|p| (*i, p)),
            PortRef::Name(n) => list.iter().enumerate().find(|(_, p)| p.name == *n),
        };
        found.ok_or_else(|| format!("{what} {port}"))
    }
}
