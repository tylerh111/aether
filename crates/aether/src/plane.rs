//! Planes: where and when a channel's functions run.
//!
//! A plane is a scheduling domain. Every [channel](crate::channel) is on
//! one plane, and a block's function for a channel always runs on that
//! channel's plane. Streams never cross planes, since both ends of a
//! stream are on the same channel. Blocks are how things cross: a block
//! whose `work` runs on the data plane can send on `messages`, and the
//! control plane delivers it.
//!
//! The core defines two planes:
//!
//! - [`DATA`] runs on the thread that calls
//!   [`Flowgraph::run`](crate::Flowgraph::run), in rounds, until nothing
//!   has work.
//! - [`CONTROL`] runs on a thread of its own, which sleeps until
//!   something is sent to one of its listeners.
//!
//! Every other plane ([`define`]) runs like [`CONTROL`], on a thread of
//! its own. A run ends once the data plane has nothing to do and every
//! other plane is asleep with nothing waiting.
//!
//! A block whose functions are all on one plane is only ever called by
//! that plane, one call at a time. A block with functions on several
//! planes is locked for each call, so two of its functions never run at
//! once. Changes to the graph, and to params, are applied while every
//! plane is paused.
//!
//! To run messages on the data plane, as one deterministic sequence of
//! rounds, override the channel:
//! `fg.override_channel("messages", Override::new().plane("data"))`.

use std::sync::{Condvar, LazyLock, Mutex, MutexGuard, RwLock};
use std::time::Duration;

/// The plane that runs on the caller's thread: direct flow by default.
pub const DATA: &str = "data";

/// The plane for indirect flow: `messages` and `errors` by default.
pub const CONTROL: &str = "control";

static REGISTRY: LazyLock<RwLock<Vec<String>>> =
    LazyLock::new(|| RwLock::new(vec![DATA.to_string(), CONTROL.to_string()]));

/// Defines a plane, which runs on a thread of its own. Fails if one by
/// that name exists.
pub fn define(name: &str) -> Result<(), String> {
    let mut planes = REGISTRY.write().unwrap_or_else(|e| e.into_inner());
    if planes.iter().any(|p| p == name) {
        return Err(format!("a plane named '{name}' is already defined"));
    }
    planes.push(name.to_string());
    Ok(())
}

/// Whether a plane called `name` is defined.
pub fn exists(name: &str) -> bool {
    REGISTRY
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .any(|p| p == name)
}

/// Every defined plane, the core's first.
pub fn all() -> Vec<String> {
    REGISTRY.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Whether `name` is a plane the core defines.
pub fn is_builtin(name: &str) -> bool {
    name == DATA || name == CONTROL
}

/// How busy a run's planes are, for waking them and telling when a run
/// is over.
#[derive(Debug, Default)]
pub(crate) struct Activity {
    /// Counts every message delivered to a listener.
    pub(crate) sends: u64,
    /// Counts the rounds in which a threaded plane did something.
    pub(crate) progress: u64,
    /// How many threaded planes are asleep.
    pub(crate) idle: usize,
    /// Tells threaded planes to return.
    pub(crate) stop: bool,
    /// A plane's thread panicked.
    pub(crate) failed: bool,
}

/// [`Activity`], with a condition variable to wait on it. One per
/// flowgraph, shared with every listener.
#[derive(Debug, Default)]
pub(crate) struct Signal {
    activity: Mutex<Activity>,
    changed: Condvar,
}

impl Signal {
    pub(crate) fn lock(&self) -> MutexGuard<'_, Activity> {
        self.activity.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A message was delivered: wakes the planes.
    pub(crate) fn sent(&self) {
        self.lock().sends += 1;
        self.changed.notify_all();
    }

    /// Wakes anything waiting, to look again.
    pub(crate) fn notify(&self) {
        self.changed.notify_all();
    }

    pub(crate) fn wait<'a>(&self, guard: MutexGuard<'a, Activity>) -> MutexGuard<'a, Activity> {
        self.changed.wait(guard).unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn wait_timeout<'a>(
        &self,
        guard: MutexGuard<'a, Activity>,
        timeout: Duration,
    ) -> MutexGuard<'a, Activity> {
        self.changed
            .wait_timeout(guard, timeout)
            .unwrap_or_else(|e| e.into_inner())
            .0
    }
}

/// Tells a run's threaded planes to stop when dropped, even while
/// unwinding, so a panicking block can't leave them waiting forever.
pub(crate) struct StopOnDrop<'a>(pub(crate) &'a Signal);

impl Drop for StopOnDrop<'_> {
    fn drop(&mut self) {
        self.0.lock().stop = true;
        self.0.notify();
    }
}

/// Marks the run as failed if dropped while unwinding: a threaded plane
/// holds one, so the data plane stops waiting for it.
pub(crate) struct FailOnPanic<'a>(pub(crate) &'a Signal);

impl Drop for FailOnPanic<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.0.lock().failed = true;
            self.0.notify();
        }
    }
}
