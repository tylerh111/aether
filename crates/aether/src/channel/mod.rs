//! Channels: named sets of rules for passing things between blocks.
//!
//! Every port belongs to one channel. A channel names its [`Flow`] (how a
//! sender reaches a receiver), the plane that runs it, and its
//! [policies](policy): its [`Lifecycle`] (when a receiving port closes),
//! its [`Loss`] (what happens when a queue is full), and its
//! [`Execution`] (when a block's function for the channel is called).
//!
//! The core defines two channels:
//!
//! | Channel | Flow | Plane | Lifecycle | Loss | Execution |
//! |---|---|---|---|---|---|
//! | [`DATA`] | direct | `data` | [`AllClosed`] | [`Lossless`] | [`EveryRound`] |
//! | [`MESSAGES`] | indirect | `control` | [`NeverCloses`] | [`Lossless`] | [`OnArrival`] |
//!
//! Extension authors define more with [`define`], and give their ports a
//! channel with `on`, e.g. [`InputPort::on`](crate::InputPort::on). Spec
//! authors can't define channels, but can override a channel's plane and
//! policies for one flowgraph with
//! [`Flowgraph::override_channel`](crate::Flowgraph::override_channel).
//! A listener's own capacity
//! ([`Listener::with_capacity`](crate::Listener::with_capacity)) wins
//! over its channel's loss policy.

pub mod policy;

use std::collections::HashSet;
use std::fmt;
use std::sync::{Arc, LazyLock, Mutex, RwLock};

pub use policy::{
    Admit, AllClosed, AnyClosed, Call, DropNewest, DropOldest, EveryRound, Execution, Lifecycle,
    Loss, Lossless, NeverCloses, OnArrival,
};

/// The direct-flow channel every input and output is on unless its block
/// says otherwise.
pub const DATA: &str = "data";

/// The indirect-flow channel every listener and emitter is on unless its
/// block says otherwise.
pub const MESSAGES: &str = "messages";

/// The plane that runs [`DATA`].
pub const DATA_PLANE: &str = "data";

/// The plane that runs [`MESSAGES`].
pub const CONTROL_PLANE: &str = "control";

/// How a sender reaches a receiver.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Flow {
    /// An output wired to an input by the spec author.
    Direct,
    /// An emitter heard by listeners.
    Indirect,
}

impl fmt::Display for Flow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Flow::Direct => "direct",
            Flow::Indirect => "indirect",
        })
    }
}

/// A channel: a name, a flow, a plane and policies. See the
/// [module docs](self).
#[derive(Debug, Clone)]
pub struct Channel {
    name: &'static str,
    flow: Flow,
    plane: String,
    lifecycle: Arc<dyn Lifecycle>,
    loss: Arc<dyn Loss>,
    execution: Arc<dyn Execution>,
}

impl Channel {
    /// A channel called `name` on `flow`, with that flow's defaults:
    /// a direct channel runs on the `data` plane and closes ports once
    /// all their streams have ended; an indirect one runs on the
    /// `control` plane, never closes ports, and calls a block's function
    /// only when something arrived. Neither drops anything.
    pub fn new(name: &'static str, flow: Flow) -> Self {
        let (plane, lifecycle, execution): (&str, Arc<dyn Lifecycle>, Arc<dyn Execution>) =
            match flow {
                Flow::Direct => (DATA_PLANE, Arc::new(AllClosed), Arc::new(EveryRound)),
                Flow::Indirect => (
                    CONTROL_PLANE,
                    Arc::new(NeverCloses),
                    Arc::new(OnArrival::default()),
                ),
            };
        Channel {
            name,
            flow,
            plane: plane.to_string(),
            lifecycle,
            loss: Arc::new(Lossless),
            execution,
        }
    }

    /// Gives the channel an execution policy.
    pub fn execution(mut self, execution: impl Execution + 'static) -> Self {
        self.execution = Arc::new(execution);
        self
    }

    /// The channel's execution policy.
    pub fn execution_policy(&self) -> &Arc<dyn Execution> {
        &self.execution
    }

    /// Runs the channel on `plane`.
    pub fn plane(mut self, plane: &str) -> Self {
        self.plane = plane.to_string();
        self
    }

    /// Gives the channel a lifecycle policy.
    pub fn lifecycle(mut self, lifecycle: impl Lifecycle + 'static) -> Self {
        self.lifecycle = Arc::new(lifecycle);
        self
    }

    /// Gives the channel a loss policy.
    pub fn loss(mut self, loss: impl Loss + 'static) -> Self {
        self.loss = Arc::new(loss);
        self
    }

    /// The channel's name.
    pub fn name(&self) -> &'static str {
        self.name
    }

    /// The channel's flow.
    pub fn flow(&self) -> Flow {
        self.flow
    }

    /// The plane that runs the channel.
    pub fn plane_name(&self) -> &str {
        &self.plane
    }

    /// The channel's lifecycle policy.
    pub fn lifecycle_policy(&self) -> &Arc<dyn Lifecycle> {
        &self.lifecycle
    }

    /// The channel's loss policy.
    pub fn loss_policy(&self) -> &Arc<dyn Loss> {
        &self.loss
    }

    /// The channel with `o` applied.
    pub fn overridden(&self, o: &Override) -> Channel {
        let mut channel = self.clone();
        if let Some(plane) = &o.plane {
            channel.plane = plane.clone();
        }
        if let Some(lifecycle) = &o.lifecycle {
            channel.lifecycle = lifecycle.clone();
        }
        if let Some(loss) = &o.loss {
            channel.loss = loss.clone();
        }
        if let Some(execution) = &o.execution {
            channel.execution = execution.clone();
        }
        channel
    }

    fn check(&self) -> Result<(), ChannelError> {
        if self.flow == Flow::Indirect && self.lifecycle.name() != NeverCloses.name() {
            return Err(ChannelError::Invalid(format!(
                "channel '{}' is indirect, and listeners never close: its lifecycle must be 'none', not '{}'",
                self.name,
                self.lifecycle.name()
            )));
        }
        Ok(())
    }
}

/// Changes to a channel's plane or policies for one flowgraph. See
/// [`Flowgraph::override_channel`](crate::Flowgraph::override_channel).
#[derive(Debug, Clone, Default)]
pub struct Override {
    pub plane: Option<String>,
    pub lifecycle: Option<Arc<dyn Lifecycle>>,
    pub loss: Option<Arc<dyn Loss>>,
    pub execution: Option<Arc<dyn Execution>>,
}

impl Override {
    /// An override that changes nothing.
    pub fn new() -> Self {
        Self::default()
    }

    /// Runs the channel on `plane`.
    pub fn plane(mut self, plane: &str) -> Self {
        self.plane = Some(plane.to_string());
        self
    }

    /// Replaces the channel's lifecycle policy.
    pub fn lifecycle(mut self, lifecycle: impl Lifecycle + 'static) -> Self {
        self.lifecycle = Some(Arc::new(lifecycle));
        self
    }

    /// Replaces the channel's loss policy.
    pub fn loss(mut self, loss: impl Loss + 'static) -> Self {
        self.loss = Some(Arc::new(loss));
        self
    }

    /// Replaces the channel's execution policy.
    pub fn execution(mut self, execution: impl Execution + 'static) -> Self {
        self.execution = Some(Arc::new(execution));
        self
    }

    /// Adds the parts of `other` that are set, replacing these.
    pub fn merge(&mut self, other: Override) {
        if other.plane.is_some() {
            self.plane = other.plane;
        }
        if other.lifecycle.is_some() {
            self.lifecycle = other.lifecycle;
        }
        if other.loss.is_some() {
            self.loss = other.loss;
        }
        if other.execution.is_some() {
            self.execution = other.execution;
        }
    }

    /// Which aspects it changes: `"plane"`, `"lifecycle"`, `"loss"`,
    /// `"execution"`.
    pub fn aspects(&self) -> Vec<&'static str> {
        let mut aspects = Vec::new();
        if self.plane.is_some() {
            aspects.push("plane");
        }
        if self.lifecycle.is_some() {
            aspects.push("lifecycle");
        }
        if self.loss.is_some() {
            aspects.push("loss");
        }
        if self.execution.is_some() {
            aspects.push("execution");
        }
        aspects
    }

    /// Whether it changes nothing.
    pub fn is_empty(&self) -> bool {
        self.aspects().is_empty()
    }
}

/// Why a channel couldn't be defined, found or overridden.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChannelError {
    /// No channel has that name.
    Unknown(String),
    /// A channel with that name is already defined.
    Taken(String),
    /// A port is on a channel of the other flow.
    WrongFlow {
        block: String,
        port: String,
        channel: String,
        flow: Flow,
    },
    /// The channel or override isn't valid.
    Invalid(String),
}

impl fmt::Display for ChannelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ChannelError::Unknown(c) => write!(f, "no channel named '{c}'"),
            ChannelError::Taken(c) => write!(f, "a channel named '{c}' is already defined"),
            ChannelError::WrongFlow {
                block,
                port,
                channel,
                flow,
            } => write!(
                f,
                "block '{block}' {port} is on channel '{channel}', which is {flow} flow"
            ),
            ChannelError::Invalid(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for ChannelError {}

const BUILTIN: [&str; 2] = [DATA, MESSAGES];

static REGISTRY: LazyLock<RwLock<Vec<Channel>>> = LazyLock::new(|| {
    RwLock::new(vec![
        Channel::new(DATA, Flow::Direct),
        Channel::new(MESSAGES, Flow::Indirect),
    ])
});

/// Defines a new channel, for every flowgraph from then on. Fails if a
/// channel with that name exists, or if the channel isn't valid (an
/// indirect channel's lifecycle must be [`NeverCloses`]).
pub fn define(channel: Channel) -> Result<(), ChannelError> {
    channel.check()?;
    let mut channels = REGISTRY.write().unwrap_or_else(|e| e.into_inner());
    if channels.iter().any(|c| c.name == channel.name) {
        return Err(ChannelError::Taken(channel.name.to_string()));
    }
    channels.push(channel);
    Ok(())
}

/// The channel called `name`, as defined (without any flowgraph's
/// overrides).
pub fn find(name: &str) -> Option<Channel> {
    REGISTRY
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .find(|c| c.name == name)
        .cloned()
}

/// Every defined channel, the core's first.
pub fn all() -> Vec<Channel> {
    REGISTRY.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Whether `name` is a channel the core defines.
pub fn is_builtin(name: &str) -> bool {
    BUILTIN.contains(&name)
}

/// A `'static` copy of `name`, made once per distinct name, for ports
/// whose channel is only known at run time (blocks written in Python or
/// C).
pub fn intern(name: &str) -> &'static str {
    static NAMES: LazyLock<Mutex<HashSet<&'static str>>> =
        LazyLock::new(|| Mutex::new(HashSet::new()));
    let mut names = NAMES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(n) = names.get(name) {
        return n;
    }
    let n: &'static str = Box::leak(name.to_string().into_boxed_str());
    names.insert(n);
    n
}

/// The channels of a flowgraph: the defined ones, with the flowgraph's
/// overrides.
#[derive(Debug, Clone, Default)]
pub(crate) struct Table {
    overrides: Vec<(String, Override)>,
}

impl Table {
    /// Channel `name` with this flowgraph's override.
    pub(crate) fn get(&self, name: &str) -> Result<Channel, ChannelError> {
        let channel = find(name).ok_or_else(|| ChannelError::Unknown(name.to_string()))?;
        Ok(match self.overrides.iter().find(|(n, _)| n == name) {
            Some((_, o)) => channel.overridden(o),
            None => channel,
        })
    }

    /// Adds `o` to channel `name`'s override, returning the channel as
    /// it now is.
    pub(crate) fn set(&mut self, name: &str, o: Override) -> Result<Channel, ChannelError> {
        let channel = find(name).ok_or_else(|| ChannelError::Unknown(name.to_string()))?;
        let mut merged = self
            .overrides
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, o)| o.clone())
            .unwrap_or_default();
        merged.merge(o);
        let result = channel.overridden(&merged);
        result.check()?;
        match self.overrides.iter_mut().find(|(n, _)| n == name) {
            Some((_, existing)) => *existing = merged,
            None => self.overrides.push((name.to_string(), merged)),
        }
        Ok(result)
    }

    /// Every override, in the order the channels were first overridden.
    pub(crate) fn overrides(&self) -> &[(String, Override)] {
        &self.overrides
    }
}
