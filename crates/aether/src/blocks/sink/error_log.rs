use std::any::Any;

use crate::block::{Block, BlockReport, ChannelCx, Handler, WorkStatus};
use crate::channel;
use crate::indirect::{ErrorReport, Listener};
use crate::port::{InputPort, OutputPort};

/// Keeps every [`ErrorReport`] it hears on the
/// [`errors`](channel::ERRORS) channel, and prints each to standard
/// error.
///
/// It hears what its listener is made to hear: for example
/// `fg.listen(log, 0, [Filter::everything()])` for every block's errors
/// and the flowgraph's own.
pub struct ErrorLog {
    name: String,
    listener: Listener,
    reports: Vec<ErrorReport>,
    quiet: bool,
}

impl ErrorLog {
    /// A log called `name`.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            listener: Listener::new::<ErrorReport>()
                .on(channel::ERRORS)
                .named("errors"),
            reports: Vec::new(),
            quiet: false,
        }
    }

    /// Keeps reports without printing them.
    pub fn quiet(mut self) -> Self {
        self.quiet = true;
        self
    }

    /// Every report heard so far, oldest first.
    pub fn reports(&self) -> &[ErrorReport] {
        &self.reports
    }
}

impl Block for ErrorLog {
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
        panic!("{}: no input port {idx}", self.name)
    }

    fn output(&self, idx: usize) -> &OutputPort {
        panic!("{}: no output port {idx}", self.name)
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

    fn handlers(&self) -> Vec<Handler> {
        vec![
            Handler::direct(channel::DATA),
            Handler::indirect(channel::ERRORS),
        ]
    }

    fn handle(&mut self, handler: usize, _cx: &mut ChannelCx) -> WorkStatus {
        if handler == 0 {
            return WorkStatus::Done;
        }
        while let Some(report) = self.listener.try_recv::<ErrorReport>() {
            if !self.quiet {
                eprintln!("[{}] {report}", self.name);
            }
            self.reports.push(report);
        }
        WorkStatus::Idle
    }

    fn report(&self) -> Option<BlockReport> {
        let n = self.reports.len();
        let mut summary = format!("{n} error{}", if n == 1 { "" } else { "s" });
        if let Some(last) = self.reports.last() {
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
