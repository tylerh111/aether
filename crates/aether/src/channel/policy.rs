//! Policies: the rules a [channel](super) follows.
//!
//! Each aspect of a channel's behavior is a trait. The core provides a
//! few implementations of each, and extension authors add their own by
//! implementing the trait. Registering an implementation under a name
//! ([`register_loss`], [`register_lifecycle`]) lets spec authors pick it
//! by that name.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, LazyLock, RwLock};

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

/// Builds a policy from the args a spec gives it.
pub type Factory<P> = fn(&Params) -> Result<Arc<P>, String>;

struct Registry {
    loss: HashMap<String, Factory<dyn Loss>>,
    lifecycle: HashMap<String, Factory<dyn Lifecycle>>,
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
    RwLock::new(Registry { loss, lifecycle })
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
