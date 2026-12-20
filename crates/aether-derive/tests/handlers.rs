//! `#[aether_derive::block]`: functions per channel from `#[on(...)]`.

use std::any::Any;
use std::marker::PhantomData;

use aether::blocks::{VectorSink, VectorSource};
use aether::channel::{self, Channel, Flow};
use aether::indirect::{Emitter, Listener};
use aether::{Block, ChannelCx, Flowgraph, Handler, InputPort, OutputPort, WorkStatus};

/// Passes `f32`s through, scaled by a gain that `test_gain` messages set,
/// and counts its `messages`.
struct Gain {
    input: InputPort,
    output: OutputPort,
    gains: Listener,
    notes: Listener,
    gain: f32,
    notes_heard: usize,
}

impl Gain {
    fn new() -> Self {
        Gain {
            input: InputPort::new::<f32>(),
            output: OutputPort::new::<f32>(),
            gains: Listener::new::<f32>().on("test_gain"),
            notes: Listener::new::<String>(),
            gain: 1.0,
            notes_heard: 0,
        }
    }
}

#[aether_derive::block]
impl Block for Gain {
    fn name(&self) -> &str {
        "gain"
    }
    fn num_inputs(&self) -> usize {
        1
    }
    fn num_outputs(&self) -> usize {
        1
    }
    fn input(&self, _: usize) -> &InputPort {
        &self.input
    }
    fn output(&self, _: usize) -> &OutputPort {
        &self.output
    }
    fn num_listeners(&self) -> usize {
        2
    }
    fn listener(&self, idx: usize) -> &Listener {
        [&self.gains, &self.notes][idx]
    }

    fn work(&mut self) -> WorkStatus {
        let mut any = false;
        while let Some(x) = self.input.pop::<f32>() {
            self.output.push(x * self.gain);
            any = true;
        }
        if any {
            WorkStatus::Ok
        } else if self.input.is_closed() {
            self.output.close();
            WorkStatus::Done
        } else {
            WorkStatus::Idle
        }
    }

    #[on(indirect, "test_gain")]
    fn on_gain(&mut self, cx: &mut ChannelCx) -> WorkStatus {
        assert_eq!(cx.name(), "test_gain");
        while let Some(g) = self.gains.try_recv::<f32>() {
            self.gain = g;
        }
        WorkStatus::Ok
    }

    #[on(indirect, channel::MESSAGES)]
    fn on_notes(&mut self) {
        while self.notes.try_recv::<String>().is_some() {
            self.notes_heard += 1;
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

/// Sends a gain on `test_gain` and two notes on `messages`, from `work`.
struct Control {
    gain: Emitter,
    notes: Emitter,
    sent: bool,
}

#[aether_derive::block]
impl Block for Control {
    fn name(&self) -> &str {
        "control"
    }
    fn num_inputs(&self) -> usize {
        0
    }
    fn num_outputs(&self) -> usize {
        0
    }
    fn input(&self, idx: usize) -> &InputPort {
        panic!("no input {idx}")
    }
    fn output(&self, idx: usize) -> &OutputPort {
        panic!("no output {idx}")
    }
    fn num_emitters(&self) -> usize {
        2
    }
    fn emitter(&self, idx: usize) -> &Emitter {
        [&self.gain, &self.notes][idx]
    }
    fn work(&mut self) -> WorkStatus {
        if !self.sent {
            self.gain.send(10.0_f32);
            self.notes.send("a".to_string());
            self.notes.send("b".to_string());
            self.sent = true;
        }
        WorkStatus::Done
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

#[test]
fn functions_come_from_on_attributes() {
    let _ = channel::define(Channel::new("test_gain", Flow::Indirect));
    let gain = Gain::new();
    assert_eq!(
        gain.handlers(),
        vec![
            Handler::direct(channel::DATA),
            Handler::indirect("test_gain"),
            Handler::indirect(channel::MESSAGES),
        ]
    );
    // A block with only `work` gets the `data` function alone.
    let control = Control {
        gain: Emitter::new::<f32>().on("test_gain"),
        notes: Emitter::new::<String>(),
        sent: false,
    };
    assert_eq!(control.handlers(), vec![Handler::direct(channel::DATA)]);

    let mut fg = Flowgraph::new();
    // Both indirect channels on the data plane: delivered in rounds.
    for name in ["test_gain", channel::MESSAGES] {
        fg.override_channel(name, channel::Override::new().plane(aether::plane::DATA))
            .unwrap();
    }
    let control = fg.add(control);
    let gain = fg.add(gain);
    let src = fg.add(VectorSource::new("src", vec![1.0_f32, 2.0]));
    let dst = fg.add(VectorSink::<f32>::new("dst"));
    fg.connect(src, 0, gain, 0).unwrap();
    fg.connect(gain, 0, dst, 0).unwrap();
    fg.connect_message(control, 0, gain, 0).unwrap();
    fg.connect_message(control, 1, gain, 1).unwrap();
    fg.run();

    // The gain arrives in the first round's message pass, before `gain`
    // has seen a sample (it runs before `src` in each round).
    assert_eq!(
        fg.get::<VectorSink<f32>>(dst).unwrap().data(),
        &[10.0, 20.0]
    );
    assert_eq!(fg.get::<Gain>(gain).unwrap().notes_heard, 2);
}

/// Generic, with `handle_messages` and no `#[on]`: the defaults.
struct Counter<T> {
    listener: Listener,
    heard: usize,
    _t: PhantomData<T>,
}

#[aether_derive::block]
impl<T: Clone + Send + Sync + 'static> Block for Counter<T> {
    fn name(&self) -> &str {
        "counter"
    }
    fn num_inputs(&self) -> usize {
        0
    }
    fn num_outputs(&self) -> usize {
        0
    }
    fn input(&self, idx: usize) -> &InputPort {
        panic!("no input {idx}")
    }
    fn output(&self, idx: usize) -> &OutputPort {
        panic!("no output {idx}")
    }
    fn num_listeners(&self) -> usize {
        1
    }
    fn listener(&self, _: usize) -> &Listener {
        &self.listener
    }
    fn work(&mut self) -> WorkStatus {
        WorkStatus::Done
    }
    fn handle_messages(&mut self) {
        while self.listener.try_recv::<T>().is_some() {
            self.heard += 1;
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
fn work_and_handle_messages_are_the_defaults() {
    let counter = Counter::<String> {
        listener: Listener::new::<String>(),
        heard: 0,
        _t: PhantomData,
    };
    assert_eq!(
        counter.handlers(),
        vec![
            Handler::direct(channel::DATA),
            Handler::indirect(channel::MESSAGES),
        ]
    );

    let mut fg = Flowgraph::new();
    let control = fg.add(Control {
        gain: Emitter::new::<f32>(),
        notes: Emitter::new::<String>(),
        sent: false,
    });
    let counter = fg.add(counter);
    fg.connect_message(control, 1, counter, 0).unwrap();
    fg.run();
    assert_eq!(fg.get::<Counter<String>>(counter).unwrap().heard, 2);
}
