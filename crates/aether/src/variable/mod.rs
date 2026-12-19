//! Named, typed values that block parameters can reference instead of
//! embedding a literal — the same role GNU Radio's flowgraph variables
//! play.
//!
//! A [`Variable`] always carries an explicit [`DataType`]; there is no
//! type inference. Block params use the same types, so any param can
//! reference a variable. See
//! [`crate::spec`] for how variables are declared in a spec file and
//! referenced from a block's params with `$name`.
//!
//! A live variable may also declare an [`Access`] specifier — `safe` or
//! `atomic` — which shares its value between threads: code can then read
//! it directly with a [`SharedReader`], under a lock or with one atomic
//! load. [`SharedVar`] is the same shared value, for code that wires one
//! up itself.

mod access;
mod data_type;
pub(crate) mod limits;
mod shared;
mod value;

pub use access::Access;
pub use data_type::DataType;
pub use limits::Limits;
pub use shared::{AtomicBacked, SharedReader, SharedVar};
pub use value::{Value, ValueType};

/// A named, typed value declared in a flowgraph spec that block
/// parameters can reference by name (`$id`) instead of embedding a
/// literal.
#[derive(Debug, Clone, PartialEq)]
pub struct Variable {
    pub id: String,
    pub value: Value,
}
