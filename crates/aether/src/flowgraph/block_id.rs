/// A handle to a block previously added to a [`super::Flowgraph`].
///
/// Ids are ordered the way the blocks were added, which is also the order
/// the scheduler runs them in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BlockId(pub(super) usize);

impl BlockId {
    /// The block's position in its flowgraph: 0 for the first block added.
    pub fn index(&self) -> usize {
        self.0
    }
}
