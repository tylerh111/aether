//! Integration tests for the message system
//! ([`aether::indirect`], [`aether::Block::handle_messages`],
//! [`aether::Flowgraph::connect_message`]), exercised entirely through
//! the public API.

use std::any::Any;
use std::fmt::Debug;

use aether::blocks::{MessageLog, Threshold, VectorSink, VectorSource};
use aether::indirect::Listener;
use aether::{Block, Flowgraph, InputPort, OutputPort, WorkStatus};

/// Test-only message sink that captures every message it receives
/// instead of printing it, so tests can assert on exactly what arrived.
/// The [`aether::blocks::MessageLog`] this mirrors is exercised
/// directly in `message_log_terminates_and_does_not_crash` below.
struct MessageCapture<M: Clone + Debug + Send + Sync + 'static> {
    name: String,
    listener: Listener,
    captured: Vec<M>,
}

impl<M: Clone + Debug + Send + Sync + 'static> MessageCapture<M> {
    fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
            listener: Listener::new::<M>(),
            captured: Vec::new(),
        }
    }

    fn with_capacity(name: &str, capacity: usize) -> Self {
        Self {
            name: name.to_string(),
            listener: Listener::with_capacity::<M>(Some(capacity)),
            captured: Vec::new(),
        }
    }
}

impl<M: Clone + Debug + Send + Sync + 'static> Block for MessageCapture<M> {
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

    fn handle_messages(&mut self) {
        while let Some(message) = self.listener.try_recv::<M>() {
            self.captured.push(message);
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

#[test]
fn connect_message_rejects_type_mismatch() {
    let mut fg = Flowgraph::new();
    let threshold = fg.add(Threshold::new("t", 1.0)); // emitter: String
    let capture = fg.add(MessageCapture::<i32>::new("wrong")); // listener: i32
    let err = fg.connect_message(threshold, 0, capture, 0).unwrap_err();
    assert!(err.to_string().contains("message type mismatch"));
}

#[test]
fn threshold_sends_alerts_while_passing_data_through_unchanged() {
    let mut fg = Flowgraph::new();
    let source = fg.add(VectorSource::new("src", vec![1.0f32, 5.0, 0.5, 10.0]));
    let threshold = fg.add(Threshold::new("t", 3.0));
    let data_sink = fg.add(VectorSink::<f32>::new("data"));
    let capture = fg.add(MessageCapture::<String>::new("alerts"));

    fg.connect(source, 0, threshold, 0).unwrap();
    fg.connect(threshold, 0, data_sink, 0).unwrap();
    fg.connect_message(threshold, 0, capture, 0).unwrap();
    fg.run();

    // Data flows through the transform completely unaffected by the
    // message side channel.
    assert_eq!(
        fg.get::<VectorSink<f32>>(data_sink).unwrap().data(),
        &[1.0, 5.0, 0.5, 10.0]
    );
    // Only the two samples that actually exceeded the threshold (5.0,
    // 10.0) produced an alert message.
    let captured = &fg.get::<MessageCapture<String>>(capture).unwrap().captured;
    assert_eq!(captured.len(), 2);
    assert!(captured.iter().all(|m| m.contains("exceeded threshold")));
}

#[test]
fn message_output_fans_out_to_multiple_inboxes() {
    let mut fg = Flowgraph::new();
    let source = fg.add(VectorSource::new("src", vec![10.0f32]));
    let threshold = fg.add(Threshold::new("t", 1.0));
    let data_sink = fg.add(VectorSink::<f32>::new("data"));
    let a = fg.add(MessageCapture::<String>::new("a"));
    let b = fg.add(MessageCapture::<String>::new("b"));

    fg.connect(source, 0, threshold, 0).unwrap();
    fg.connect(threshold, 0, data_sink, 0).unwrap();
    fg.connect_message(threshold, 0, a, 0).unwrap();
    fg.connect_message(threshold, 0, b, 0).unwrap();
    fg.run();

    assert_eq!(
        fg.get::<MessageCapture<String>>(a).unwrap().captured.len(),
        1
    );
    assert_eq!(
        fg.get::<MessageCapture<String>>(b).unwrap().captured.len(),
        1
    );
}

#[test]
fn no_alert_when_nothing_exceeds_the_threshold() {
    let mut fg = Flowgraph::new();
    let source = fg.add(VectorSource::new("src", vec![1.0f32, 2.0, 3.0]));
    let threshold = fg.add(Threshold::new("t", 100.0));
    let data_sink = fg.add(VectorSink::<f32>::new("data"));
    let capture = fg.add(MessageCapture::<String>::new("alerts"));

    fg.connect(source, 0, threshold, 0).unwrap();
    fg.connect(threshold, 0, data_sink, 0).unwrap();
    fg.connect_message(threshold, 0, capture, 0).unwrap();
    fg.run();

    assert!(
        fg.get::<MessageCapture<String>>(capture)
            .unwrap()
            .captured
            .is_empty()
    );
}

#[test]
fn bounded_inbox_drops_the_oldest_message_once_full() {
    // Two independent alert sources feeding the same capacity-1 listener:
    // both sends land within the same Flowgraph::run round (during the
    // data pass), *before* the message pass drains anything, so the
    // second send evicts the first rather than queuing behind it.
    let mut fg = Flowgraph::new();
    let source_a = fg.add(VectorSource::new("a", vec![10.0f32]));
    let source_b = fg.add(VectorSource::new("b", vec![20.0f32]));
    let threshold_a = fg.add(Threshold::new("ta", 1.0));
    let threshold_b = fg.add(Threshold::new("tb", 1.0));
    let capture = MessageCapture::<String>::with_capacity("cap", 1);
    let capture = fg.add(capture);

    fg.connect(source_a, 0, threshold_a, 0).unwrap();
    fg.connect(source_b, 0, threshold_b, 0).unwrap();
    fg.connect_message(threshold_a, 0, capture, 0).unwrap();
    fg.connect_message(threshold_b, 0, capture, 0).unwrap();
    fg.run();

    let captured = &fg.get::<MessageCapture<String>>(capture).unwrap().captured;
    assert_eq!(
        captured.len(),
        1,
        "capacity-1 listener should hold only one message, got {captured:?}"
    );
    // Whichever of the two arrived second (threshold_b, added later in
    // insertion order and therefore processed after threshold_a within
    // the round) is the one that survives.
    assert!(captured[0].contains("tb"));
}

#[test]
fn message_log_terminates_and_does_not_crash() {
    // MessageLog itself (the real, printing sink) rather than the test
    // double -- just confirms it plugs into a real flowgraph, reports
    // Done immediately for data purposes, and Flowgraph::run terminates
    // rather than hanging despite it never becoming "done" from the
    // message scheduler's perspective.
    let mut fg = Flowgraph::new();
    let source = fg.add(VectorSource::new("src", vec![10.0f32, 20.0]));
    let threshold = fg.add(Threshold::new("t", 1.0));
    let sink = fg.add(VectorSink::<f32>::new("data"));
    let log = fg.add(MessageLog::new("log"));

    fg.connect(source, 0, threshold, 0).unwrap();
    fg.connect(threshold, 0, sink, 0).unwrap();
    fg.connect_message(threshold, 0, log, 0).unwrap();
    fg.run();

    assert_eq!(
        fg.get::<VectorSink<f32>>(sink).unwrap().data(),
        &[10.0, 20.0]
    );
}
