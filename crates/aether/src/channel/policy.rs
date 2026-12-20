//! Policies: the rules a [channel](super) follows.
//!
//! Each aspect of a channel's behavior is a trait. The core provides a
//! few implementations of each, and extension authors add their own by
//! implementing the trait. Registering an implementation under a name
//! ([`register_loss`], [`register_lifecycle`], [`register_execution`],
//! [`register_unrouted`]) lets spec authors pick it by that name.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, LazyLock, RwLock};

use crate::indirect::{Envelope, ErrorReport};
use crate::spec::Params;

/// When a receiving port's incoming streams have ended, whether the port
/// is closed, which tells its block the stream is over. Only direct flow
/// closes ports today; an indirect channel's lifecycle must be
/// [`NeverCloses`].
pub trait Lifecycle: Send + Sync + fmt::Debug {
    /// The name it's registered under, e.g. `"all_closed"`.
    fn name(&self) -> &str;

    /// Whether a port with `streams` incoming streams, `ended` of which
    /// have ended, is closed.
    fn is_closed(&self, streams: usize, ended: usize) -> bool;
}

/// A port closes once it has at least one incoming stream and all of them
/// have ended. A port with no stream waits. The `data` channel's default.
#[derive(Debug, Clone, Copy, Default)]
pub struct AllClosed;

impl Lifecycle for AllClosed {
    fn name(&self) -> &str {
        "all_closed"
    }

    fn is_closed(&self, streams: usize, ended: usize) -> bool {
        streams > 0 && ended == streams
    }
}

/// A port closes as soon as any of its incoming streams ends.
#[derive(Debug, Clone, Copy, Default)]
pub struct AnyClosed;

impl Lifecycle for AnyClosed {
    fn name(&self) -> &str {
        "any_closed"
    }

    fn is_closed(&self, _streams: usize, ended: usize) -> bool {
        ended > 0
    }
}

/// A port never closes. The default for indirect channels.
#[derive(Debug, Clone, Copy, Default)]
pub struct NeverCloses;

impl Lifecycle for NeverCloses {
    fn name(&self) -> &str {
        "none"
    }

    fn is_closed(&self, _streams: usize, _ended: usize) -> bool {
        false
    }
}

/// What a [`Loss`] policy does with a new item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admit {
    /// Add it to the queue.
    Keep,
    /// Drop the oldest waiting item, then add it.
    DropOldest,
    /// Drop the new item.
    DropNew,
}

/// What happens when an item arrives at a queue that may be full.
pub trait Loss: Send + Sync + fmt::Debug {
    /// The name it's registered under, e.g. `"drop_oldest"`.
    fn name(&self) -> &str;

    /// What to do with a new item for a queue already holding `len`.
    fn admit(&self, len: usize) -> Admit;

    /// Whether this policy never drops anything. Lets queues skip asking.
    fn is_lossless(&self) -> bool {
        false
    }
}

/// Never drops: queues grow as needed. The default for `data` and
/// `messages`.
#[derive(Debug, Clone, Copy, Default)]
pub struct Lossless;

impl Loss for Lossless {
    fn name(&self) -> &str {
        "lossless"
    }

    fn admit(&self, _len: usize) -> Admit {
        Admit::Keep
    }

    fn is_lossless(&self) -> bool {
        true
    }
}

/// Holds at most `capacity` items, dropping the oldest to make room.
#[derive(Debug, Clone, Copy)]
pub struct DropOldest {
    pub capacity: usize,
}

impl Loss for DropOldest {
    fn name(&self) -> &str {
        "drop_oldest"
    }

    fn admit(&self, len: usize) -> Admit {
        if len < self.capacity {
            Admit::Keep
        } else {
            Admit::DropOldest
        }
    }
}

/// Holds at most `capacity` items, dropping new ones once full.
#[derive(Debug, Clone, Copy)]
pub struct DropNewest {
    pub capacity: usize,
}

impl Loss for DropNewest {
    fn name(&self) -> &str {
        "drop_newest"
    }

    fn admit(&self, len: usize) -> Admit {
        if len < self.capacity {
            Admit::Keep
        } else {
            Admit::DropNew
        }
    }
}

/// What a channel's [`Execution`] policy knows when deciding whether to
/// call a block's function for the channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Call {
    /// The function returned `Done`, and the channel's flow honors it
    /// (only direct flow does).
    pub done: bool,
    /// Something arrived at, or a stream ended on, one of the block's
    /// ports on the channel since the function was last called.
    pub arrived: bool,
    /// Items are waiting on one of those ports.
    pub waiting: bool,
}

/// When a block's function for a channel is called, and how much it's
/// asked to do per call.
pub trait Execution: Send + Sync + fmt::Debug {
    /// The name it's registered under, e.g. `"every_round"`.
    fn name(&self) -> &str;

    /// Whether to call the function this round.
    fn should_call(&self, call: &Call) -> bool;

    /// The most items the function should take per call, if limited.
    /// Passed to the function in its
    /// [`ChannelCx`](crate::block::ChannelCx); honoring it is up to the
    /// function.
    fn budget(&self) -> Option<usize> {
        None
    }
}

/// Calls the function every round until it returns `Done`. The default
/// for direct channels: a source has nothing arriving, yet must run.
#[derive(Debug, Clone, Copy, Default)]
pub struct EveryRound;

impl Execution for EveryRound {
    fn name(&self) -> &str {
        "every_round"
    }

    fn should_call(&self, call: &Call) -> bool {
        !call.done
    }
}

/// Calls the function when something new has arrived since its last
/// call. The default for indirect channels. A function that leaves its
/// messages waiting isn't called again for them, so it can't keep a run
/// from ending.
#[derive(Debug, Clone, Copy, Default)]
pub struct OnArrival {
    /// The most messages the function should take per call, if limited.
    pub budget: Option<usize>,
}

impl Execution for OnArrival {
    fn name(&self) -> &str {
        "on_arrival"
    }

    fn should_call(&self, call: &Call) -> bool {
        call.arrived
    }

    fn budget(&self) -> Option<usize> {
        self.budget
    }
}

/// An item sent on an indirect channel that no listener heard.
#[derive(Debug, Clone, Copy)]
pub struct Unheard<'a> {
    /// The channel it was sent on.
    pub channel: &'a str,
    /// The block that sent it, or `"flowgraph"`.
    pub origin: &'a str,
    /// What was sent.
    pub envelope: &'a Envelope,
}

/// What happens to an item no listener hears.
pub trait Unrouted: Send + Sync + fmt::Debug {
    /// The name it's registered under, e.g. `"log"`.
    fn name(&self) -> &str;

    /// Called once for each item sent that no listener heard.
    fn unheard(&self, item: &Unheard);
}

/// Drops it. The default for indirect channels, `messages` included:
/// an emitter nobody listens to is normal.
#[derive(Debug, Clone, Copy, Default)]
pub struct Discard;

impl Unrouted for Discard {
    fn name(&self) -> &str {
        "drop"
    }

    fn unheard(&self, _item: &Unheard) {}
}

/// Writes it to standard error, so it isn't lost silently. The `errors`
/// channel's default.
#[derive(Debug, Clone, Copy, Default)]
pub struct LogUnheard;

impl Unrouted for LogUnheard {
    fn name(&self) -> &str {
        "log"
    }

    fn unheard(&self, item: &Unheard) {
        eprintln!("aether: {}", describe(item));
    }
}

/// How [`LogUnheard`] describes an item: an [`ErrorReport`] by its
/// message, anything else by its type.
pub fn describe(item: &Unheard) -> String {
    match item.envelope.downcast_ref::<ErrorReport>() {
        Some(report) => format!("unheard on channel '{}': {report}", item.channel),
        None => format!(
            "nobody hears {} from '{}' on channel '{}'",
            item.envelope.type_name(),
            item.origin,
            item.channel
        ),
    }
}

/// Builds a policy from the args a spec gives it.
pub type Factory<P> = fn(&Params) -> Result<Arc<P>, String>;

struct Registry {
    loss: HashMap<String, Factory<dyn Loss>>,
    lifecycle: HashMap<String, Factory<dyn Lifecycle>>,
    execution: HashMap<String, Factory<dyn Execution>>,
    unrouted: HashMap<String, Factory<dyn Unrouted>>,
}

static REGISTRY: LazyLock<RwLock<Registry>> = LazyLock::new(|| {
    let mut loss: HashMap<String, Factory<dyn Loss>> = HashMap::new();
    loss.insert("lossless".into(), |_| Ok(Arc::new(Lossless)));
    loss.insert("drop_oldest".into(), |args| {
        Ok(Arc::new(DropOldest {
            capacity: capacity(args)?,
        }))
    });
    loss.insert("drop_newest".into(), |args| {
        Ok(Arc::new(DropNewest {
            capacity: capacity(args)?,
        }))
    });
    let mut lifecycle: HashMap<String, Factory<dyn Lifecycle>> = HashMap::new();
    lifecycle.insert("all_closed".into(), |_| Ok(Arc::new(AllClosed)));
    lifecycle.insert("any_closed".into(), |_| Ok(Arc::new(AnyClosed)));
    lifecycle.insert("none".into(), |_| Ok(Arc::new(NeverCloses)));
    let mut execution: HashMap<String, Factory<dyn Execution>> = HashMap::new();
    execution.insert("every_round".into(), |_| Ok(Arc::new(EveryRound)));
    execution.insert("on_arrival".into(), |args| {
        let budget = match args.scalar("budget") {
            None => None,
            Some(text) => match text.trim().parse::<usize>() {
                Ok(n) if n > 0 => Some(n),
                _ => {
                    return Err(format!(
                        "'budget' must be a whole number above 0, not '{text}'"
                    ));
                }
            },
        };
        Ok(Arc::new(OnArrival { budget }))
    });
    let mut unrouted: HashMap<String, Factory<dyn Unrouted>> = HashMap::new();
    unrouted.insert("drop".into(), |_| Ok(Arc::new(Discard)));
    unrouted.insert("log".into(), |_| Ok(Arc::new(LogUnheard)));
    RwLock::new(Registry {
        loss,
        lifecycle,
        execution,
        unrouted,
    })
});

/// The `capacity` arg of a bounded loss policy.
fn capacity(args: &Params) -> Result<usize, String> {
    let text = args
        .scalar("capacity")
        .ok_or("needs a 'capacity' (a whole number above 0)")?;
    match text.trim().parse::<usize>() {
        Ok(n) if n > 0 => Ok(n),
        _ => Err(format!(
            "'capacity' must be a whole number above 0, not '{text}'"
        )),
    }
}

/// Registers a loss policy under `name`, so specs can name it. Replaces
/// any policy already registered under that name.
pub fn register_loss(name: &str, factory: Factory<dyn Loss>) {
    REGISTRY
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .loss
        .insert(name.to_string(), factory);
}

/// Registers a lifecycle policy under `name`; see [`register_loss`].
pub fn register_lifecycle(name: &str, factory: Factory<dyn Lifecycle>) {
    REGISTRY
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .lifecycle
        .insert(name.to_string(), factory);
}

/// Builds the loss policy registered as `name` from `args`.
pub fn loss(name: &str, args: &Params) -> Result<Arc<dyn Loss>, String> {
    let factory = REGISTRY
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .loss
        .get(name)
        .copied()
        .ok_or_else(|| format!("no loss policy named '{name}'"))?;
    factory(args).map_err(|e| format!("loss policy '{name}': {e}"))
}

/// Builds the lifecycle policy registered as `name` from `args`.
pub fn lifecycle(name: &str, args: &Params) -> Result<Arc<dyn Lifecycle>, String> {
    let factory = REGISTRY
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .lifecycle
        .get(name)
        .copied()
        .ok_or_else(|| format!("no lifecycle policy named '{name}'"))?;
    factory(args).map_err(|e| format!("lifecycle policy '{name}': {e}"))
}

/// The names of every registered loss policy, sorted.
pub fn loss_names() -> Vec<String> {
    let mut names: Vec<String> = REGISTRY
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .loss
        .keys()
        .cloned()
        .collect();
    names.sort();
    names
}

/// The names of every registered lifecycle policy, sorted.
pub fn lifecycle_names() -> Vec<String> {
    let mut names: Vec<String> = REGISTRY
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .lifecycle
        .keys()
        .cloned()
        .collect();
    names.sort();
    names
}

/// Registers an execution policy under `name`; see [`register_loss`].
pub fn register_execution(name: &str, factory: Factory<dyn Execution>) {
    REGISTRY
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .execution
        .insert(name.to_string(), factory);
}

/// Builds the execution policy registered as `name` from `args`.
pub fn execution(name: &str, args: &Params) -> Result<Arc<dyn Execution>, String> {
    let factory = REGISTRY
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .execution
        .get(name)
        .copied()
        .ok_or_else(|| format!("no execution policy named '{name}'"))?;
    factory(args).map_err(|e| format!("execution policy '{name}': {e}"))
}

/// The names of every registered execution policy, sorted.
pub fn execution_names() -> Vec<String> {
    let mut names: Vec<String> = REGISTRY
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .execution
        .keys()
        .cloned()
        .collect();
    names.sort();
    names
}

/// Registers an unrouted policy under `name`; see [`register_loss`].
pub fn register_unrouted(name: &str, factory: Factory<dyn Unrouted>) {
    REGISTRY
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .unrouted
        .insert(name.to_string(), factory);
}

/// Builds the unrouted policy registered as `name` from `args`.
pub fn unrouted(name: &str, args: &Params) -> Result<Arc<dyn Unrouted>, String> {
    let factory = REGISTRY
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .unrouted
        .get(name)
        .copied()
        .ok_or_else(|| format!("no unrouted policy named '{name}'"))?;
    factory(args).map_err(|e| format!("unrouted policy '{name}': {e}"))
}

/// The names of every registered unrouted policy, sorted.
pub fn unrouted_names() -> Vec<String> {
    let mut names: Vec<String> = REGISTRY
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .unrouted
        .keys()
        .cloned()
        .collect();
    names.sort();
    names
}
