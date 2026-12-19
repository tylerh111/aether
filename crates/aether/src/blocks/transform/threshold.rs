use std::any::Any;

use crate::block::{Block, WorkStatus};
use crate::control::ParamError;
use crate::message::MessageOutbox;
use crate::port::{InputPort, OutputPort};
use crate::variable::Value;

/// Passes every f32 sample through unchanged, and additionally sends a
/// `String` message on its message output whenever a sample exceeds a
/// configured threshold.
///
/// Demonstrates a block that both processes data and sends messages —
/// the two channels are independent: the data passthrough happens in
/// [`Block::work`] as usual, while the alert is a message, delivered to
/// whatever is connected via [`crate::Flowgraph::connect_message`] on
/// its own schedule (see the [`crate::message`] module docs), not
/// through the data output.
pub struct Threshold {
    name: String,
    threshold: f32,
    input: InputPort,
    output: OutputPort,
    alerts: MessageOutbox,
}

impl Threshold {
    /// Creates a transform that passes f32 samples through unchanged and
    /// sends an alert message for every sample greater than `threshold`.
    pub fn new(name: impl Into<String>, threshold: f32) -> Self {
        let name = name.into();
        Self {
            name,
            threshold,
            input: InputPort::new::<f32>(),
            output: OutputPort::new::<f32>(),
            alerts: MessageOutbox::new::<String>(),
        }
    }
}

impl Block for Threshold {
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
            if sample > self.threshold {
                self.alerts.send(format!(
                    "{}: sample {sample} exceeded threshold {}",
                    self.name, self.threshold
                ));
            }
            self.output.push(sample);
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
            "threshold" => self.threshold = value.to_f32()?,
            _ => return Err(ParamError::Unknown),
        }
        Ok(())
    }

    fn num_message_outputs(&self) -> usize {
        1
    }

    fn message_output(&self, idx: usize) -> &MessageOutbox {
        assert_eq!(idx, 0, "{}: only has message output port 0", self.name);
        &self.alerts
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}
