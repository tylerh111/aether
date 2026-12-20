//! Planes ([`aether::plane`]): which thread runs a channel's functions,
//! and how a run with several planes ends.

use std::any::Any;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use aether::channel::{self, Channel, ChannelError, Flow, Override};
use aether::indirect::{Emitter, Listener};
use aether::{Block, ChannelCx, Flowgraph, Handler, InputPort, OutputPort, WorkStatus, plane};

fn thread_name() -> String {
    std::thread::current().name().unwrap_or("?").to_string()
}

/// Sends `count` numbers, one per `work` call, on its emitter.
struct Counter {
    name: String,
    emitter: Emitter,
    next: i32,
    count: i32,
    threads: Vec<String>,
}

impl Counter {
    fn new(name: &str, emitter: Emitter, count: i32) -> Self {
        Counter {
            name: name.into(),
            emitter,
            next: 0,
            count,
            threads: Vec::new(),
        }
    }
}

impl Block for Counter {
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
        panic!("no input {idx}")
    }
    fn output(&self, idx: usize) -> &OutputPort {
        panic!("no output {idx}")
    }
    fn num_emitters(&self) -> usize {
        1
    }
    fn emitter(&self, idx: usize) -> &Emitter {
        assert_eq!(idx, 0);
        &self.emitter
    }
    fn work(&mut self) -> WorkStatus {
        if self.threads.is_empty() {
            self.threads.push(thread_name());
        }
        if self.next == self.count {
            return WorkStatus::Done;
        }
        self.emitter.send(self.next);
        self.next += 1;
        WorkStatus::Ok
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

/// Hears numbers on one channel and does slow work of its own, so its
/// two functions can overlap if nothing stops them. Notes which thread
/// runs each, and whether two ever ran at once.
struct Busy {
    name: String,
    listener: Listener,
    channel: &'static str,
    rounds: usize,
    heard: Vec<i32>,
    work_threads: Vec<String>,
    hear_threads: Vec<String>,
    inside: Arc<AtomicBool>,
    overlapped: bool,
}

impl Busy {
    fn new(name: &str, channel: &'static str, rounds: usize) -> Self {
        Busy {
            name: name.into(),
            listener: Listener::new::<i32>().on(channel),
            channel,
            rounds,
            heard: Vec::new(),
            work_threads: Vec::new(),
            hear_threads: Vec::new(),
            inside: Arc::new(AtomicBool::new(false)),
            overlapped: false,
        }
    }

    fn enter(&mut self) {
        if self.inside.swap(true, Ordering::SeqCst) {
            self.overlapped = true;
        }
        std::thread::yield_now();
    }

    fn leave(&mut self) {
        self.inside.store(false, Ordering::SeqCst);
    }
}

impl Block for Busy {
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
        panic!("no input {idx}")
    }
    fn output(&self, idx: usize) -> &OutputPort {
        panic!("no output {idx}")
    }
    fn num_listeners(&self) -> usize {
        1
    }
    fn listener(&self, idx: usize) -> &Listener {
        assert_eq!(idx, 0);
        &self.listener
    }
    fn work(&mut self) -> WorkStatus {
        unreachable!("handle calls it")
    }
    fn handlers(&self) -> Vec<Handler> {
        vec![
            Handler::direct(channel::DATA),
            Handler::indirect(self.channel),
        ]
    }
    fn handle(&mut self, handler: usize, _cx: &mut ChannelCx) -> WorkStatus {
        self.enter();
        let status = if handler == 0 {
            if self.work_threads.is_empty() {
                self.work_threads.push(thread_name());
            }
            if self.rounds == 0 {
                WorkStatus::Done
            } else {
                self.rounds -= 1;
                WorkStatus::Ok
            }
        } else {
            let name = thread_name();
            if !self.hear_threads.contains(&name) {
                self.hear_threads.push(name);
            }
            while let Some(n) = self.listener.try_recv::<i32>() {
                self.heard.push(n);
            }
            WorkStatus::Idle
        };
        self.leave();
        status
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

fn caller() -> String {
    thread_name()
}

#[test]
fn messages_run_on_the_control_planes_thread() {
    let mut fg = Flowgraph::new();
    let src = fg.add(Counter::new("src", Emitter::new::<i32>(), 200));
    let busy = fg.add(Busy::new("busy", channel::MESSAGES, 200));
    fg.connect_message(src, 0, busy, 0).unwrap();
    fg.run();
    let b = fg.get::<Busy>(busy).unwrap();
    // Every message arrives before the run ends.
    assert_eq!(b.heard, (0..200).collect::<Vec<_>>());
    assert_eq!(b.hear_threads, ["aether-control"]);
    assert_eq!(b.work_threads, [caller()]);
    assert_eq!(fg.get::<Counter>(src).unwrap().threads, [caller()]);
    // Its two functions, on two planes, never ran at once.
    assert!(!b.overlapped);
}

#[test]
fn messages_on_the_data_plane_run_on_the_callers_thread() {
    let mut fg = Flowgraph::new();
    fg.override_channel(channel::MESSAGES, Override::new().plane(plane::DATA))
        .unwrap();
    let src = fg.add(Counter::new("src", Emitter::new::<i32>(), 50));
    let busy = fg.add(Busy::new("busy", channel::MESSAGES, 50));
    fg.connect_message(src, 0, busy, 0).unwrap();
    fg.run();
    let b = fg.get::<Busy>(busy).unwrap();
    assert_eq!(b.heard.len(), 50);
    assert_eq!(b.hear_threads, [caller()]);
}

#[test]
fn extension_authors_add_planes() {
    plane::define("test_audio").unwrap();
    assert!(plane::define("test_audio").is_err());
    assert!(plane::exists("test_audio"));
    assert!(!plane::is_builtin("test_audio"));
    assert!(plane::all().starts_with(&["data".to_string(), "control".to_string()]));
    channel::define(Channel::new("test_audio_events", Flow::Indirect).plane("test_audio")).unwrap();

    let mut fg = Flowgraph::new();
    let src = fg.add(Counter::new(
        "src",
        Emitter::new::<i32>().on("test_audio_events"),
        20,
    ));
    let busy = fg.add(Busy::new("busy", "test_audio_events", 5));
    fg.connect_message(src, 0, busy, 0).unwrap();
    fg.run();
    let b = fg.get::<Busy>(busy).unwrap();
    assert_eq!(b.heard.len(), 20);
    assert_eq!(b.hear_threads, ["aether-test_audio"]);
}

#[test]
fn a_channel_needs_a_defined_plane() {
    let mut fg = Flowgraph::new();
    let err = fg
        .override_channel(channel::MESSAGES, Override::new().plane("nowhere"))
        .unwrap_err();
    assert_eq!(
        err,
        ChannelError::Invalid(
            "channel 'messages' is on plane 'nowhere', which isn't defined".into()
        )
    );
    assert!(channel::define(Channel::new("test_lost", Flow::Indirect).plane("nowhere")).is_err());
}

#[test]
fn a_param_setter_on_the_control_plane_still_applies_its_change() {
    use aether::blocks::{ParamSetter, SignalSource, Threshold, VectorSink};
    use aether::control::Target;
    let mut fg = Flowgraph::new();
    let tone = fg.add(SignalSource::new("tone", 5.0, 100.0, 1.0, 200));
    let watch = fg.add(Threshold::new("watch", 0.9));
    let gain = aether::spec::Params::new().with("gain", "1.0");
    let amp = fg.add_kind("scale", "amp", &gain, None).unwrap();
    let dst = fg.add(VectorSink::<f32>::new("dst"));
    let set = fg.add(ParamSetter::new(
        "set",
        fg.handle(),
        Target::param("amp", "gain"),
        Some("0".into()),
    ));
    fg.connect(tone, 0, watch, 0).unwrap();
    fg.connect(watch, 0, amp, 0).unwrap();
    fg.connect(amp, 0, dst, 0).unwrap();
    fg.connect_message(watch, 0, set, 0).unwrap();
    fg.run();
    // When the mute lands depends on the control plane's thread; that it
    // lands before the run ends doesn't.
    assert_eq!(fg.get::<VectorSink<f32>>(dst).unwrap().data().len(), 200);
    assert_eq!(
        fg.handle().param("amp", "gain").unwrap(),
        Some(aether::variable::Value::F32(0.0))
    );
    assert!(fg.take_control_errors().is_empty());
}

/// Panics in its message function, or in `work`.
struct Explodes {
    listener: Listener,
    in_work: bool,
}

impl Block for Explodes {
    fn name(&self) -> &str {
        "explodes"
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
    fn listener(&self, idx: usize) -> &Listener {
        assert_eq!(idx, 0);
        &self.listener
    }
    fn work(&mut self) -> WorkStatus {
        if self.in_work {
            panic!("boom in work");
        }
        WorkStatus::Done
    }
    fn handle_messages(&mut self) {
        if self.listener.try_recv::<i32>().is_some() {
            panic!("boom in a message");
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
fn a_panic_on_any_plane_ends_the_run_instead_of_hanging() {
    for in_work in [false, true] {
        let mut fg = Flowgraph::new();
        let src = fg.add(Counter::new("src", Emitter::new::<i32>(), 3));
        let bad = fg.add(Explodes {
            listener: Listener::new::<i32>(),
            in_work,
        });
        fg.connect_message(src, 0, bad, 0).unwrap();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| fg.run()));
        let panic = result.unwrap_err();
        let message = panic
            .downcast_ref::<&str>()
            .map(ToString::to_string)
            .or_else(|| panic.downcast_ref::<String>().cloned())
            .unwrap_or_default();
        let expected = if in_work {
            "boom in work"
        } else {
            "boom in a message"
        };
        assert_eq!(message, expected);
    }
}
