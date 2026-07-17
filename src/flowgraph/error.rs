use std::fmt;

/// Returned by [`super::Flowgraph::connect`] when the output and input
/// port being wired together carry different item types.
#[derive(Debug, Clone)]
pub struct ConnectError(pub(super) String);

impl fmt::Display for ConnectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ConnectError {}
