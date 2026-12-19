use std::any::Any;
use std::collections::VecDeque;

use crate::block::{Block, WorkStatus};
use crate::control::ParamError;
use crate::port::{InputPort, OutputPort};
use crate::variable::Value;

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

    fn set_param(&mut self, name: &str, value: &Value) -> Result<(), ParamError> {
        match name {
            "window" => {
                let window = value.to_usize()?;
                if window == 0 {
                    return Err(ParamError::Invalid("the window must be at least 1".into()));
                }
                self.window = window;
                while self.history.len() > window {
                    self.sum -= self.history.pop_front().expect("longer than the window");
                }
            }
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
