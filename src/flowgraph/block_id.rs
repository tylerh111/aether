/// A handle to a block previously added to a [`super::Flowgraph`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockId(pub(super) usize);
