//! Primitive binary arithmetic operations: two inputs, one output,
//! pairing up the `n`th item of each. See
//! [`vector_operator`](super::vector_operator) for the same operations
//! vectorized over `Vec<f32>` items instead of individual samples.

use std::any::Any;
use std::marker::PhantomData;

use crate::block::{Block, WorkStatus};
use crate::port::{InputPort, OutputPort};

/// Applies a binary function element-wise to paired items from two
/// inputs, one output item per pair. If the two input streams are
/// different lengths, the extra unpaired items on the longer one are
/// discarded once the shorter one closes.
///
/// This is the general escape hatch for one-off two-input operations —
/// the two-input counterpart to [`Map`](super::Map). [`Add`], [`Subtract`],
/// [`Multiply`], [`Divide`], [`Max`], and [`Min`] are thin wrappers
/// around it, the way [`Scale`](super::Scale) wraps [`Map`](super::Map).
pub struct BinaryOp<T: Clone + Send + 'static, F: FnMut(T, T) -> T + Send + 'static> {
    name: String,
    f: F,
    a: InputPort,
    b: InputPort,
    output: OutputPort,
    _marker: PhantomData<fn(T, T) -> T>,
}

impl<T: Clone + Send + 'static, F: FnMut(T, T) -> T + Send + 'static> BinaryOp<T, F> {
    /// Creates a transform that combines its two inputs pairwise with
    /// `f`.
    pub fn new(name: impl Into<String>, f: F) -> Self {
        Self {
            name: name.into(),
            f,
            a: InputPort::new::<T>(),
            b: InputPort::new::<T>(),
            output: OutputPort::new::<T>(),
            _marker: PhantomData,
        }
    }
}

impl<T: Clone + Send + 'static, F: FnMut(T, T) -> T + Send + 'static> Block for BinaryOp<T, F> {
    fn name(&self) -> &str {
        &self.name
    }

    fn num_inputs(&self) -> usize {
        2
    }

    fn num_outputs(&self) -> usize {
        1
    }

    fn input(&self, idx: usize) -> &InputPort {
        match idx {
            0 => &self.a,
            1 => &self.b,
            _ => panic!("{}: only has input ports 0 and 1", self.name),
        }
    }

    fn output(&self, idx: usize) -> &OutputPort {
        assert_eq!(idx, 0, "{}: only has output port 0", self.name);
        &self.output
    }

    fn work(&mut self) -> WorkStatus {
        let mut produced = false;
        while !self.a.is_empty() && !self.b.is_empty() {
            let x: T = self.a.pop().unwrap();
            let y: T = self.b.pop().unwrap();
            self.output.push((self.f)(x, y));
            produced = true;
        }
        // Once either side is closed and drained, it will never produce
        // another pair, so no more output can ever be produced.
        if (self.a.is_closed() && self.a.is_empty()) || (self.b.is_closed() && self.b.is_empty()) {
            self.output.close();
            WorkStatus::Done
        } else if produced {
            WorkStatus::Ok
        } else {
            WorkStatus::Idle
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

/// Element-wise sums two input streams. Mirrors GNU Radio's
/// `blocks.add_ff`.
pub struct Add {
    inner: BinaryOp<f32, Box<dyn FnMut(f32, f32) -> f32 + Send>>,
}

impl Add {
    /// Creates a transform that sums its two f32 inputs pairwise.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            inner: BinaryOp::new(name, Box::new(|a, b| a + b)),
        }
    }
}

impl Block for Add {
    fn name(&self) -> &str {
        self.inner.name()
    }

    fn num_inputs(&self) -> usize {
        2
    }

    fn num_outputs(&self) -> usize {
        1
    }

    fn input(&self, idx: usize) -> &InputPort {
        self.inner.input(idx)
    }

    fn output(&self, idx: usize) -> &OutputPort {
        self.inner.output(idx)
    }

    fn work(&mut self) -> WorkStatus {
        self.inner.work()
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

/// Element-wise subtracts the second input stream from the first.
/// Mirrors GNU Radio's `blocks.sub_ff`.
pub struct Subtract {
    inner: BinaryOp<f32, Box<dyn FnMut(f32, f32) -> f32 + Send>>,
}

impl Subtract {
    /// Creates a transform that subtracts its second f32 input from its
    /// first, pairwise.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            inner: BinaryOp::new(name, Box::new(|a, b| a - b)),
        }
    }
}

impl Block for Subtract {
    fn name(&self) -> &str {
        self.inner.name()
    }

    fn num_inputs(&self) -> usize {
        2
    }

    fn num_outputs(&self) -> usize {
        1
    }

    fn input(&self, idx: usize) -> &InputPort {
        self.inner.input(idx)
    }

    fn output(&self, idx: usize) -> &OutputPort {
        self.inner.output(idx)
    }

    fn work(&mut self) -> WorkStatus {
        self.inner.work()
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

/// Element-wise multiplies two input streams. Mirrors GNU Radio's
/// `blocks.multiply_ff`.
pub struct Multiply {
    inner: BinaryOp<f32, Box<dyn FnMut(f32, f32) -> f32 + Send>>,
}

impl Multiply {
    /// Creates a transform that multiplies its two f32 inputs pairwise.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            inner: BinaryOp::new(name, Box::new(|a, b| a * b)),
        }
    }
}

impl Block for Multiply {
    fn name(&self) -> &str {
        self.inner.name()
    }

    fn num_inputs(&self) -> usize {
        2
    }

    fn num_outputs(&self) -> usize {
        1
    }

    fn input(&self, idx: usize) -> &InputPort {
        self.inner.input(idx)
    }

    fn output(&self, idx: usize) -> &OutputPort {
        self.inner.output(idx)
    }

    fn work(&mut self) -> WorkStatus {
        self.inner.work()
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

/// Element-wise divides the first input stream by the second. Mirrors
/// GNU Radio's `blocks.divide_ff`.
pub struct Divide {
    inner: BinaryOp<f32, Box<dyn FnMut(f32, f32) -> f32 + Send>>,
}

impl Divide {
    /// Creates a transform that divides its first f32 input by its
    /// second, pairwise.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            inner: BinaryOp::new(name, Box::new(|a, b| a / b)),
        }
    }
}

impl Block for Divide {
    fn name(&self) -> &str {
        self.inner.name()
    }

    fn num_inputs(&self) -> usize {
        2
    }

    fn num_outputs(&self) -> usize {
        1
    }

    fn input(&self, idx: usize) -> &InputPort {
        self.inner.input(idx)
    }

    fn output(&self, idx: usize) -> &OutputPort {
        self.inner.output(idx)
    }

    fn work(&mut self) -> WorkStatus {
        self.inner.work()
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

/// Element-wise takes the larger of the two input streams. Mirrors GNU
/// Radio's `blocks.max_ff`.
pub struct Max {
    inner: BinaryOp<f32, Box<dyn FnMut(f32, f32) -> f32 + Send>>,
}

impl Max {
    /// Creates a transform that takes the larger of its two f32 inputs,
    /// pairwise.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            inner: BinaryOp::new(name, Box::new(f32::max)),
        }
    }
}

impl Block for Max {
    fn name(&self) -> &str {
        self.inner.name()
    }

    fn num_inputs(&self) -> usize {
        2
    }

    fn num_outputs(&self) -> usize {
        1
    }

    fn input(&self, idx: usize) -> &InputPort {
        self.inner.input(idx)
    }

    fn output(&self, idx: usize) -> &OutputPort {
        self.inner.output(idx)
    }

    fn work(&mut self) -> WorkStatus {
        self.inner.work()
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

/// Element-wise takes the smaller of the two input streams. Mirrors GNU
/// Radio's `blocks.min_ff`.
pub struct Min {
    inner: BinaryOp<f32, Box<dyn FnMut(f32, f32) -> f32 + Send>>,
}

impl Min {
    /// Creates a transform that takes the smaller of its two f32
    /// inputs, pairwise.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            inner: BinaryOp::new(name, Box::new(f32::min)),
        }
    }
}

impl Block for Min {
    fn name(&self) -> &str {
        self.inner.name()
    }

    fn num_inputs(&self) -> usize {
        2
    }

    fn num_outputs(&self) -> usize {
        1
    }

    fn input(&self, idx: usize) -> &InputPort {
        self.inner.input(idx)
    }

    fn output(&self, idx: usize) -> &OutputPort {
        self.inner.output(idx)
    }

    fn work(&mut self) -> WorkStatus {
        self.inner.work()
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}
