use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use super::Access;

/// A primitive type with a lock-free atomic representation, usable with
/// [`Access::Atomic`]. Implemented for `i32`, `f32` (bit-cast through
/// `AtomicU32`), `usize`, and `bool`; there is no atomic form for e.g. `String`,
/// so [`SharedVar`] only offers [`SharedVar::safe`] for those.
pub trait AtomicBacked: Copy + Send + Sync + 'static {
    /// The `std::sync::atomic` type this value round-trips through.
    type Atomic: Send + Sync;
    fn new_atomic(v: Self) -> Self::Atomic;
    fn load(a: &Self::Atomic) -> Self;
    fn store(a: &Self::Atomic, v: Self);
}

impl AtomicBacked for i32 {
    type Atomic = AtomicI32;

    fn new_atomic(v: Self) -> Self::Atomic {
        AtomicI32::new(v)
    }

    fn load(a: &Self::Atomic) -> Self {
        a.load(Ordering::Relaxed)
    }

    fn store(a: &Self::Atomic, v: Self) {
        a.store(v, Ordering::Relaxed);
    }
}

impl AtomicBacked for f32 {
    type Atomic = AtomicU32;

    fn new_atomic(v: Self) -> Self::Atomic {
        AtomicU32::new(v.to_bits())
    }

    fn load(a: &Self::Atomic) -> Self {
        f32::from_bits(a.load(Ordering::Relaxed))
    }

    fn store(a: &Self::Atomic, v: Self) {
        a.store(v.to_bits(), Ordering::Relaxed);
    }
}

impl AtomicBacked for usize {
    type Atomic = AtomicUsize;

    fn new_atomic(v: Self) -> Self::Atomic {
        AtomicUsize::new(v)
    }

    fn load(a: &Self::Atomic) -> Self {
        a.load(Ordering::Relaxed)
    }

    fn store(a: &Self::Atomic, v: Self) {
        a.store(v, Ordering::Relaxed);
    }
}

impl AtomicBacked for bool {
    type Atomic = AtomicBool;

    fn new_atomic(v: Self) -> Self::Atomic {
        AtomicBool::new(v)
    }

    fn load(a: &Self::Atomic) -> Self {
        a.load(Ordering::Relaxed)
    }

    fn store(a: &Self::Atomic, v: Self) {
        a.store(v, Ordering::Relaxed);
    }
}

/// Backs a [`SharedVar`]; not exposed directly, since which one you got
/// is exactly the detail `SharedVar` is meant to hide behind a uniform
/// `get`/`set`.
trait Cell<T>: Send + Sync {
    fn get(&self) -> T;
    fn set(&self, v: T);
}

struct MutexCell<T>(Mutex<T>);

impl<T: Clone + Send> Cell<T> for MutexCell<T> {
    fn get(&self) -> T {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn set(&self, v: T) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = v;
    }
}

struct AtomicCell<T: AtomicBacked>(T::Atomic);

impl<T: AtomicBacked> Cell<T> for AtomicCell<T> {
    fn get(&self) -> T {
        T::load(&self.0)
    }

    fn set(&self, v: T) {
        T::store(&self.0, v);
    }
}

/// A live value that can be read and written from multiple threads at
/// once — the runtime counterpart of a spec variable's [`Access`]
/// specifier — cheap to clone (an [`Arc`] internally; every clone reads
/// and writes the same underlying value).
///
/// [`SharedVar::get`]/[`SharedVar::set`] are the whole API: a single
/// atomic read or write each, torn-free under both backings. There is
/// deliberately no compound read-modify-write (`fetch_add` and friends)
/// — [`Access::Atomic`]'s `Relaxed` atomics don't compose safely into
/// one without extra machinery (a naive load-then-store race-loses
/// updates under concurrent writers, which isn't unsound but is still a
/// real bug). If you need to update based on the current value, use
/// [`Access::Safe`] and build that read-modify-write into your own
/// critical section instead.
pub struct SharedVar<T>(Arc<dyn Cell<T>>);

impl<T: Clone + Send + Sync + 'static> SharedVar<T> {
    /// A mutex-backed shared variable. Works for any `T`.
    pub fn safe(initial: T) -> Self {
        SharedVar(Arc::new(MutexCell(Mutex::new(initial))))
    }
}

impl<T: AtomicBacked> SharedVar<T> {
    /// A lock-free, atomic-backed shared variable. Only available for
    /// [`AtomicBacked`] types.
    pub fn atomic(initial: T) -> Self {
        SharedVar(Arc::new(AtomicCell(T::new_atomic(initial))))
    }

    /// Creates a shared variable backed according to `access`.
    pub fn new(initial: T, access: Access) -> Self {
        match access {
            Access::Safe => Self::safe(initial),
            Access::Atomic => Self::atomic(initial),
        }
    }
}

impl<T> SharedVar<T> {
    /// Reads the current value.
    pub fn get(&self) -> T {
        self.0.get()
    }

    /// Writes a new value.
    pub fn set(&self, value: T) {
        self.0.set(value);
    }
}

impl<T> Clone for SharedVar<T> {
    fn clone(&self) -> Self {
        SharedVar(self.0.clone())
    }
}

impl<T> fmt::Debug for SharedVar<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SharedVar").finish_non_exhaustive()
    }
}

/// Reads a shared live variable directly, from any thread, without going
/// through the flowgraph: a lock for an `access: "safe"` variable, one
/// atomic load for an `"atomic"` one. Get one from
/// [`Handle::shared`](crate::control::Handle::shared) or
/// [`LoadedFlowgraph::shared`](crate::spec::LoadedFlowgraph::shared).
///
/// It can only read: changes go through the flowgraph
/// ([`Handle::set`](crate::control::Handle::set) and friends), so they
/// are checked, reach every param that follows the variable, and respect
/// its writers. A change shows here as soon as it's made, before the
/// params that follow it are updated between rounds.
pub struct SharedReader<T>(SharedVar<T>);

impl<T> SharedReader<T> {
    pub(crate) fn new(var: SharedVar<T>) -> Self {
        SharedReader(var)
    }

    /// Reads the current value.
    pub fn get(&self) -> T {
        self.0.get()
    }
}

impl<T> Clone for SharedReader<T> {
    fn clone(&self) -> Self {
        SharedReader(self.0.clone())
    }
}

impl<T> fmt::Debug for SharedReader<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SharedReader").finish_non_exhaustive()
    }
}
