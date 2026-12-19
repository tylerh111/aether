use std::any::Any;

use crate::block::{Block, BlockReport, WorkStatus};
use crate::control::{ControlError, Handle};
use crate::message::MessageInbox;
use crate::port::{InputPort, OutputPort};
use crate::variable::Value;

/// What a [`ParamSetter`] changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SetterTarget {
    /// Param `param` of the block called `block`.
    Param { block: String, param: String },
    /// The live variable called `variable`, and so every param bound to
    /// it.
    Variable(String),
}

/// Turns messages into live changes: each message it receives sets a
/// param of another block, or a live variable (see [`crate::control`]).
///
/// The new value is the message text itself, or a fixed `value` given
/// when the block is built (so any message, such as a
/// [`Threshold`](crate::blocks::Threshold) alert, can trigger the
/// change). Text is converted to the param's or variable's type. Changes
/// go through the flowgraph's [`Handle`], so they take effect at the start
/// of the next round. A change that fails is kept for
/// [`Flowgraph::take_control_errors`](crate::Flowgraph::take_control_errors).
pub struct ParamSetter {
    name: String,
    handle: Handle,
    target: SetterTarget,
    value: Option<String>,
    inbox: MessageInbox,
    applied: usize,
    last: Option<String>,
}

impl ParamSetter {
    /// A setter that changes `target` through `handle`, to `value` if
    /// given and otherwise to each message's text.
    pub fn new(
        name: impl Into<String>,
        handle: Handle,
        target: SetterTarget,
        value: Option<String>,
    ) -> Self {
        Self {
            name: name.into(),
            handle,
            target,
            value,
            inbox: MessageInbox::new::<String>(),
            applied: 0,
            last: None,
        }
    }

    /// Caps the inbox at `capacity` messages, dropping the oldest.
    pub fn with_message_capacity(mut self, capacity: usize) -> Self {
        self.inbox = MessageInbox::with_capacity::<String>(Some(capacity));
        self
    }

    /// How many changes it has made.
    pub fn applied(&self) -> usize {
        self.applied
    }

    fn apply(&self, text: String) -> Result<(), ControlError> {
        let value = Value::String(text);
        match &self.target {
            SetterTarget::Param { block, param } => {
                self.handle.set_param(block.as_str(), param, value)
            }
            SetterTarget::Variable(variable) => self.handle.set_variable(variable, value),
        }
    }
}

impl Block for ParamSetter {
    fn name(&self) -> &str {
        &self.name
    }

    fn num_inputs(&self) -> usize {
        0
    }

    fn num_outputs(&self) -> usize {
        0
    }

    fn input(&self, idx: usize) -> &InputPort {
        panic!(
            "{}: no input port {idx} (message-only blocks have none)",
            self.name
        )
    }

    fn output(&self, idx: usize) -> &OutputPort {
        panic!(
            "{}: no output port {idx} (message-only blocks have none)",
            self.name
        )
    }

    fn work(&mut self) -> WorkStatus {
        WorkStatus::Done
    }

    fn num_message_inputs(&self) -> usize {
        1
    }

    fn message_input(&self, idx: usize) -> &MessageInbox {
        assert_eq!(idx, 0, "{}: only has message input port 0", self.name);
        &self.inbox
    }

    fn handle_messages(&mut self) {
        while let Some(message) = self.inbox.try_recv::<String>() {
            let text = self.value.clone().unwrap_or(message);
            match self.apply(text.clone()) {
                Ok(()) => {
                    self.applied += 1;
                    self.last = Some(text);
                }
                Err(e) => self.handle.report_error(e),
            }
        }
    }

    fn report(&self) -> Option<BlockReport> {
        let summary = match &self.last {
            Some(last) => format!("{} changes, last {last}", self.applied),
            None => "no changes".to_string(),
        };
        Some(BlockReport {
            summary,
            series: Vec::new(),
        })
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}
