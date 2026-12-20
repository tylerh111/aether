//! [`operator`](super::operator)'s primitive binary operations,
//! vectorized: each stream item is an entire `Vec<f32>` "frame" of
//! samples instead of a single scalar, and the operation is applied
//! element-wise across a pair of same-length frames, one output frame
//! per pair. The per-frame loop is a tight, contiguous scan over two
//! slices that the compiler can auto-vectorize (SIMD) on its own;
//! nothing here does so explicitly, since portable SIMD isn't available
//! on stable Rust.

use std::any::Any;
use std::marker::PhantomData;

use crate::block::{Block, WorkStatus};
use crate::port::{InputPort, OutputPort};

/// Applies a binary function element-wise across two same-length
/// `Vec<T>` frames, one pair per pair of input items, one output frame
/// per pair. If the two input streams are different lengths, the extra
/// unpaired frames on the longer one are discarded once the shorter one
/// closes. Panics if a *paired* pair of frames themselves have
/// different lengths — unlike stream-length imbalance, that's a logic
/// error, not something to silently paper over.
///
/// The vectorized counterpart to [`BinaryOp`](super::operator::BinaryOp).
/// [`VecAdd`], [`VecSubtract`], [`VecMultiply`], [`VecDivide`],
/// [`VecMax`], and [`VecMin`] are thin wrappers around it.
pub struct VecBinaryOp<T: Clone + Send + 'static, F: FnMut(T, T) -> T + Send + 'static> {
    name: String,
    f: F,
    a: InputPort,
    b: InputPort,
    output: OutputPort,
    _marker: PhantomData<fn(T, T) -> T>,
}

impl<T: Clone + Send + 'static, F: FnMut(T, T) -> T + Send + 'static> VecBinaryOp<T, F> {
    /// Creates a transform that combines paired `Vec<T>` frames
    /// element-wise with `f`.
    pub fn new(name: impl Into<String>, f: F) -> Self {
        Self {
            name: name.into(),
            f,
            a: InputPort::new::<Vec<T>>(),
            b: InputPort::new::<Vec<T>>(),
            output: OutputPort::new::<Vec<T>>(),
            _marker: PhantomData,
        }
    }
}

impl<T: Clone + Send + 'static, F: FnMut(T, T) -> T + Send + 'static> Block for VecBinaryOp<T, F> {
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
            let x: Vec<T> = self.a.pop().unwrap();
            let y: Vec<T> = self.b.pop().unwrap();
            assert_eq!(
                x.len(),
                y.len(),
                "{}: paired frames have different lengths ({} vs {})",
                self.name,
                x.len(),
                y.len()
            );
            let out: Vec<T> = x.into_iter().zip(y).map(|(a, b)| (self.f)(a, b)).collect();
            self.output.push(out);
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

/// Element-wise sums two `Vec<f32>` frame streams. The vectorized
/// counterpart to [`Add`](super::operator::Add).
pub struct VecAdd {
    inner: VecBinaryOp<f32, Box<dyn FnMut(f32, f32) -> f32 + Send>>,
}

impl VecAdd {
    /// Creates a transform that sums paired f32 frames element-wise.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            inner: VecBinaryOp::new(name, Box::new(|a, b| a + b)),
        }
    }
}

impl Block for VecAdd {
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

/// Element-wise subtracts the second `Vec<f32>` frame stream from the
/// first. The vectorized counterpart to [`Subtract`](super::operator::Subtract).
pub struct VecSubtract {
    inner: VecBinaryOp<f32, Box<dyn FnMut(f32, f32) -> f32 + Send>>,
}

impl VecSubtract {
    /// Creates a transform that subtracts paired f32 frames
    /// element-wise (first minus second).
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            inner: VecBinaryOp::new(name, Box::new(|a, b| a - b)),
        }
    }
}

impl Block for VecSubtract {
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

/// Element-wise multiplies two `Vec<f32>` frame streams. The vectorized
/// counterpart to [`Multiply`](super::operator::Multiply).
pub struct VecMultiply {
    inner: VecBinaryOp<f32, Box<dyn FnMut(f32, f32) -> f32 + Send>>,
}

impl VecMultiply {
    /// Creates a transform that multiplies paired f32 frames
    /// element-wise.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            inner: VecBinaryOp::new(name, Box::new(|a, b| a * b)),
        }
    }
}

impl Block for VecMultiply {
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

/// Element-wise divides the first `Vec<f32>` frame stream by the
/// second. The vectorized counterpart to [`Divide`](super::operator::Divide).
pub struct VecDivide {
    inner: VecBinaryOp<f32, Box<dyn FnMut(f32, f32) -> f32 + Send>>,
}

impl VecDivide {
    /// Creates a transform that divides paired f32 frames element-wise
    /// (first by second).
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            inner: VecBinaryOp::new(name, Box::new(|a, b| a / b)),
        }
    }
}

impl Block for VecDivide {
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

/// Element-wise takes the larger of two `Vec<f32>` frame streams. The
/// vectorized counterpart to [`Max`](super::operator::Max).
pub struct VecMax {
    inner: VecBinaryOp<f32, Box<dyn FnMut(f32, f32) -> f32 + Send>>,
}

impl VecMax {
    /// Creates a transform that takes the larger of paired f32 frames,
    /// element-wise.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            inner: VecBinaryOp::new(name, Box::new(f32::max)),
        }
    }
}

impl Block for VecMax {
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

/// Element-wise takes the smaller of two `Vec<f32>` frame streams. The
/// vectorized counterpart to [`Min`](super::operator::Min).
pub struct VecMin {
    inner: VecBinaryOp<f32, Box<dyn FnMut(f32, f32) -> f32 + Send>>,
}

impl VecMin {
    /// Creates a transform that takes the smaller of paired f32 frames,
    /// element-wise.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            inner: VecBinaryOp::new(name, Box::new(f32::min)),
        }
    }
}

impl Block for VecMin {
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
