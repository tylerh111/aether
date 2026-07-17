//! Transform blocks: one or more inputs, one or more outputs.

mod add;
mod map;
mod moving_average;
mod scale;

pub use add::Add;
pub use map::Map;
pub use moving_average::MovingAverage;
pub use scale::Scale;
