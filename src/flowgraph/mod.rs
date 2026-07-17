//! The [`Flowgraph`]: owns a set of blocks, wires them together, and
//! drives them to completion.

mod block_id;
mod error;
mod graph;

pub use block_id::BlockId;
pub use error::ConnectError;
pub use graph::Flowgraph;
