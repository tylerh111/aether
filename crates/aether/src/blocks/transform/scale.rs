use std::any::Any;

use crate::block::{Block, WorkStatus};
use crate::control::ParamError;
use crate::port::{InputPort, OutputPort};
use crate::variable::Value;

/// Multiplies every sample by a gain.
///
/// Mirrors GNU Radio's `blocks.multiply_const_ff`. The gain is a live
/// param: it can change while the flowgraph runs (see
/// [`crate::control`]).
pub struct Scale {
    name: String,
    gain: f32,
    input: InputPort,
    output: OutputPort,
}

impl Scale {
    /// Creates a transform that multiplies every sample by `gain`.
    pub fn new(name: impl Into<String>, gain: f32) -> Self {
        Self {
            name: name.into(),
            gain,
            input: InputPort::new::<f32>(),
            output: OutputPort::new::<f32>(),
        }
    }

    /// The current gain.
    pub fn gain(&self) -> f32 {
        self.gain
    }
}

impl Block for Scale {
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
            self.output.push(sample * self.gain);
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

    fn set_param(&mut self, name: &str, value: &Value) -> Result<(), ParamError> {
        match name {
            "gain" => self.gain = value.to_f32()?,
            _ => return Err(ParamError::Unknown),
        }
        Ok(())
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}
