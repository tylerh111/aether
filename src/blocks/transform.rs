//! Transform blocks: one or more inputs, one or more outputs.

use std::any::Any;
use std::collections::VecDeque;
use std::marker::PhantomData;

use crate::block::{Block, WorkStatus};
use crate::port::{InputPort, OutputPort};

/// Applies a function to every item it receives, one in, one out.
///
/// This is the general escape hatch for one-off transforms — roughly
/// what writing a small custom block in GNU Radio's Python/C++ API buys
/// you, without a dedicated struct.
pub struct Map<In: 'static, Out: Clone + 'static, F: FnMut(In) -> Out + 'static> {
    name: String,
    f: F,
    input: InputPort,
    output: OutputPort,
    _marker: PhantomData<fn(In) -> Out>,
}

impl<In: 'static, Out: Clone + 'static, F: FnMut(In) -> Out + 'static> Map<In, Out, F> {
    /// Creates a transform that applies `f` to every item it receives.
    pub fn new(name: impl Into<String>, f: F) -> Self {
        Self {
            name: name.into(),
            f,
            input: InputPort::new::<In>(),
            output: OutputPort::new::<Out>(),
            _marker: PhantomData,
        }
    }
}

impl<In: 'static, Out: Clone + 'static, F: FnMut(In) -> Out + 'static> Block for Map<In, Out, F> {
    fn name(&self) -> &str {
        &self.name
    }

    fn num_inputs(&self) -> usize {
        1
    }

    fn num_outputs(&self) -> usize {
        1
    }

    fn input(&self, idx: usize) -> &InputPort {
        assert_eq!(idx, 0, "{}: only has input port 0", self.name);
        &self.input
    }

    fn output(&self, idx: usize) -> &OutputPort {
        assert_eq!(idx, 0, "{}: only has output port 0", self.name);
        &self.output
    }

    fn work(&mut self) -> WorkStatus {
        let mut popped = false;
        while let Some(item) = self.input.pop::<In>() {
            self.output.push((self.f)(item));
            popped = true;
        }
        if self.input.is_closed() {
            self.output.close();
            WorkStatus::Done
        } else if popped {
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

/// Multiplies every sample by a constant gain.
///
/// Mirrors GNU Radio's `blocks.multiply_const_ff`. Implemented as a thin
/// wrapper around [`Map`] to demonstrate composing blocks out of other
/// blocks.
pub struct Scale {
    inner: Map<f32, f32, Box<dyn FnMut(f32) -> f32>>,
}

impl Scale {
    /// Creates a transform that multiplies every sample by `gain`.
    pub fn new(name: impl Into<String>, gain: f32) -> Self {
        Self {
            inner: Map::new(name, Box::new(move |x| x * gain)),
        }
    }
}

impl Block for Scale {
    fn name(&self) -> &str {
        self.inner.name()
    }

    fn num_inputs(&self) -> usize {
        1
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

/// A running-mean filter over the last `window` samples.
///
/// Demonstrates a *stateful* transform that carries data across calls to
/// [`Block::work`], the way a real DSP filter would. Mirrors GNU Radio's
/// `filter.moving_average_ff`.
pub struct MovingAverage {
    name: String,
    window: usize,
    history: VecDeque<f32>,
    sum: f32,
    input: InputPort,
    output: OutputPort,
}

impl MovingAverage {
    /// Creates a moving-average filter over the last `window` samples.
    /// Panics if `window` is zero.
    pub fn new(name: impl Into<String>, window: usize) -> Self {
        assert!(window > 0, "MovingAverage window must be at least 1");
        Self {
            name: name.into(),
            window,
            history: VecDeque::with_capacity(window),
            sum: 0.0,
            input: InputPort::new::<f32>(),
            output: OutputPort::new::<f32>(),
        }
    }
}

impl Block for MovingAverage {
    fn name(&self) -> &str {
        &self.name
    }

    fn num_inputs(&self) -> usize {
        1
    }

    fn num_outputs(&self) -> usize {
        1
    }

    fn input(&self, idx: usize) -> &InputPort {
        assert_eq!(idx, 0, "{}: only has input port 0", self.name);
        &self.input
    }

    fn output(&self, idx: usize) -> &OutputPort {
        assert_eq!(idx, 0, "{}: only has output port 0", self.name);
        &self.output
    }

    fn work(&mut self) -> WorkStatus {
        let mut popped = false;
        while let Some(sample) = self.input.pop::<f32>() {
            self.history.push_back(sample);
            self.sum += sample;
            if self.history.len() > self.window {
                self.sum -= self.history.pop_front().unwrap();
            }
            self.output.push(self.sum / self.history.len() as f32);
            popped = true;
        }
        if self.input.is_closed() {
            self.output.close();
            WorkStatus::Done
        } else if popped {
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

/// Element-wise sums two input streams into one output stream, pairing
/// up the `n`th item of each. If the streams are different lengths, the
/// extra unpaired items on the longer one are discarded once the
/// shorter one closes.
///
/// Demonstrates a block with more than one input port. Mirrors GNU
/// Radio's `blocks.add_ff`.
pub struct Add {
    name: String,
    a: InputPort,
    b: InputPort,
    output: OutputPort,
}

impl Add {
    /// Creates a transform that sums its two f32 inputs pairwise.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            a: InputPort::new::<f32>(),
            b: InputPort::new::<f32>(),
            output: OutputPort::new::<f32>(),
        }
    }
}

impl Block for Add {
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
            let x: f32 = self.a.pop().unwrap();
            let y: f32 = self.b.pop().unwrap();
            self.output.push(x + y);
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
