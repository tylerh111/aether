use std::fmt;
use std::str::FromStr;

/// How a [`super::SharedVar`] synchronizes concurrent reads and writes,
/// and, for a live spec variable, whether its value is shared that way at
/// all (see [`crate::control::LiveVariable::access`]).
///
/// Kept as its own small, explicitly-extensible type — deliberately not
/// folded into a plain `bool` — since other specifiers may exist
/// eventually (e.g. a read-heavy `RwLock`-backed mode).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Access {
    /// Mutual exclusion: reads and writes take a lock. Works for any
    /// type, including ones with no atomic representation (e.g.
    /// `String`).
    #[default]
    Safe,
    /// Lock-free: reads and writes are a single atomic operation with
    /// [`std::sync::atomic::Ordering::Relaxed`] — fast, but only
    /// available for types with an atomic representation (see
    /// [`super::AtomicBacked`]). Note this is *not* the same guarantee as
    /// C's `volatile`: a genuinely unsynchronized shared read/write is a
    /// data race, which is undefined behavior in Rust even inside
    /// `unsafe` — there is no sound way to offer that, so this is the
    /// closest sound equivalent (and the one people usually mean in
    /// practice).
    ///
    /// Written `atomic` in specs; the older name `unsafe` still parses.
    Atomic,
}

impl Access {
    /// Every access specifier, in display order.
    pub const ALL: [Access; 2] = [Access::Safe, Access::Atomic];
}

impl fmt::Display for Access {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Access::Safe => "safe",
            Access::Atomic => "atomic",
        })
    }
}

impl FromStr for Access {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "safe" => Ok(Access::Safe),
            // The original name, kept so older specs still load.
            "atomic" | "unsafe" => Ok(Access::Atomic),
            other => Err(format!(
                "unknown access specifier '{other}' (expected one of: safe, atomic)"
            )),
        }
    }
}
