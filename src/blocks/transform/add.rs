use std::any::Any;

use crate::block::{Block, WorkStatus};
use crate::port::{InputPort, OutputPort};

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
