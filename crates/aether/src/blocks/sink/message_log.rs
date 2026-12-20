use std::any::Any;

use crate::block::{Block, BlockReport, WorkStatus};
use crate::indirect::Listener;
use crate::port::{InputPort, OutputPort};

/// Prints every message it receives to stdout. Has no direct ports at all
/// — a pure message consumer.
///
/// Mirrors [`crate::blocks::PrintSink`], but for the message channel
/// instead of the direct flow. Since it has no data to ever process,
/// [`Block::work`] reports [`WorkStatus::Done`] on its very first call —
/// the documented pattern for a message-only block — but it keeps
/// receiving [`Block::handle_messages`] calls every round regardless,
/// since [`crate::Flowgraph::run`]'s message pass doesn't consult a
/// block's data-done status (see the [`crate::indirect`] module docs).
pub struct MessageLog {
    name: String,
    listener: Listener,
    received: usize,
    last: Option<String>,
}

impl MessageLog {
    /// Creates a sink that prints each message prefixed with its name.
    pub fn new(name: impl Into<String>) -> Self {
        let name = name.into();
        Self {
            name,
            listener: Listener::new::<String>(),
            received: 0,
            last: None,
        }
    }

    /// Bounds this sink's listener to at most `capacity` waiting messages,
    /// dropping the oldest once full instead of growing unbounded.
    pub fn with_message_capacity(mut self, capacity: usize) -> Self {
        self.listener = Listener::with_capacity::<String>(Some(capacity));
        self
    }
}

impl Block for MessageLog {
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

    fn num_listeners(&self) -> usize {
        1
    }

    fn listener(&self, idx: usize) -> &Listener {
        assert_eq!(idx, 0, "{}: only has listener 0", self.name);
        &self.listener
    }

    fn handle_messages(&mut self) {
        while let Some(message) = self.listener.try_recv::<String>() {
            println!("[{}] {message}", self.name);
            self.received += 1;
            self.last = Some(message);
        }
    }

    fn report(&self) -> Option<BlockReport> {
        let n = self.received;
        let mut summary = format!("{n} message{}", if n == 1 { "" } else { "s" });
        if let Some(last) = &self.last {
            summary.push_str(&format!(", last: {last}"));
        }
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
