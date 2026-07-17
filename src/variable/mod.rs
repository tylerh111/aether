//! Named, typed values that block parameters can reference instead of
//! embedding a literal — the same role GNU Radio's flowgraph variables
//! play.
//!
//! A [`Variable`] always carries an explicit [`DataType`] from a small,
//! fixed set of primitives; there is no type inference. See
//! [`crate::spec`] for how variables are declared in a spec file and
//! referenced from a block's params with `$name`.

mod data_type;
mod value;

pub use data_type::DataType;
pub use value::Value;

/// A named, typed value declared in a flowgraph spec that block
/// parameters can reference by name (`$id`) instead of embedding a
/// literal.
#[derive(Debug, Clone, PartialEq)]
pub struct Variable {
    pub id: String,
    pub value: Value,
}
