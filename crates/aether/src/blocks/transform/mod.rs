//! Transform blocks: one or more inputs, one or more outputs.

mod map;
mod moving_average;
mod operator;
mod scale;
mod select;
mod threshold;
mod vector_operator;

pub use map::Map;
pub use moving_average::MovingAverage;
pub use operator::{Add, BinaryOp, Divide, Max, Min, Multiply, Subtract};
pub use scale::Scale;
pub use select::{Route, Select};
pub use threshold::Threshold;
pub use vector_operator::{
    VecAdd, VecBinaryOp, VecDivide, VecMax, VecMin, VecMultiply, VecSubtract,
};
