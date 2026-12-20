use std::fmt;

/// An error sent on the [`errors`](crate::channel::ERRORS) channel: what
/// went wrong, and where.
///
/// Blocks send these through an [`Emitter::errors`](super::Emitter::errors)
/// with [`Emitter::report`](super::Emitter::report). The flowgraph sends
/// its own, with origin `"flowgraph"`, for a change queued through a
/// [`Handle`](crate::control::Handle) that failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorReport {
    /// The name of the block that sent it, or `"flowgraph"`.
    pub origin: String,
    /// What went wrong.
    pub message: String,
}

impl ErrorReport {
    /// A report from `origin`.
    pub fn new(origin: impl Into<String>, message: impl Into<String>) -> Self {
        ErrorReport {
            origin: origin.into(),
            message: message.into(),
        }
    }
}

impl fmt::Display for ErrorReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.origin, self.message)
    }
}

impl std::error::Error for ErrorReport {}
