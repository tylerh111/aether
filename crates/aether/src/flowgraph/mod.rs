//! The [`Flowgraph`]: owns a set of blocks, wires them together, and
//! drives them to completion.

mod block_id;
pub mod edit;
mod error;
mod graph;

pub use block_id::BlockId;
pub use edit::{Connection, ConnectionKind, Edit, EditError};
pub use error::ConnectError;
pub use graph::{Flowgraph, IDLE_WAIT};
