//! A block's functions, one per channel ([`aether::Block::handlers`],
//! [`aether::Block::handle`]), and when the scheduler calls them (the
//! channel's execution policy).

use std::any::Any;

use aether::channel::{self, Channel, Flow, OnArrival, Override};
use aether::indirect::{Emitter, Listener};
use aether::{Block, ChannelCx, Flowgraph, Handler, InputPort, OutputPort, WorkStatus};

/// Sends its messages from `work`, one channel per emitter.
struct Sender {
    name: String,
    emitters: Vec<Emitter>,
    messages: Vec<(usize, i32)>,
}

impl Sender {
    fn new(name: &str, emitters: Vec<Emitter>, messages: Vec<(usize, i32)>) -> Self {
        Self {
            name: name.into(),
            emitters,
            messages,
        }
    }
}

impl Block for Sender {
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
        self.emitters.len()
    }
    fn emitter(&self, idx: usize) -> &Emitter {
        &self.emitters[idx]
    }
    fn work(&mut self) -> WorkStatus {
        for (port, m) in self.messages.drain(..) {
            self.emitters[port].send(m);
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

/// Listens on `messages` (listener 0) and on `test_commands` (listener
/// 1), each with its own function, and records what each was called
/// with.
struct TwoChannels {
    name: String,
    listeners: [Listener; 2],
    messages: Vec<i32>,
    commands: Vec<i32>,
    budgets: Vec<Option<usize>>,
    waiting: Vec<Vec<usize>>,
}

impl TwoChannels {
    fn new() -> Self {
        Self {
            name: "two".into(),
            listeners: [
                Listener::new::<i32>(),
                Listener::new::<i32>().on("test_commands"),
            ],
            messages: Vec::new(),
            commands: Vec::new(),
            budgets: Vec::new(),
            waiting: Vec::new(),
        }
    }
}

impl Block for TwoChannels {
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
        2
    }
    fn listener(&self, idx: usize) -> &Listener {
        &self.listeners[idx]
    }
    fn work(&mut self) -> WorkStatus {
        WorkStatus::Done
    }
    fn handlers(&self) -> Vec<Handler> {
        vec![
            Handler::direct(channel::DATA),
            Handler::indirect(channel::MESSAGES),
            Handler::indirect("test_commands"),
        ]
    }
    fn handle(&mut self, handler: usize, cx: &mut ChannelCx) -> WorkStatus {
        self.budgets.push(cx.budget());
        self.waiting.push(cx.waiting().to_vec());
        match handler {
            0 => self.work(),
            1 => {
                assert_eq!(cx.name(), "messages");
                while let Some(m) = self.listeners[0].try_recv::<i32>() {
                    self.messages.push(m);
                }
                WorkStatus::Ok
            }
            _ => {
                assert_eq!(cx.name(), "test_commands");
                while let Some(m) = self.listeners[1].try_recv::<i32>() {
                    self.commands.push(m);
                }
                WorkStatus::Ok
            }
        }
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

fn define_commands() {
    // Several tests share the channel; the first defines it.
    let _ = channel::define(Channel::new("test_commands", Flow::Indirect));
}

#[test]
fn each_channel_has_its_own_function() {
    define_commands();
    let mut fg = Flowgraph::new();
    let two = fg.add(TwoChannels::new());
    let src = fg.add(Sender::new(
        "src",
        vec![
            Emitter::new::<i32>(),
            Emitter::new::<i32>().on("test_commands"),
        ],
        vec![(0, 1), (1, 10), (0, 2), (1, 20)],
    ));
    fg.connect_message(src, 0, two, 0).unwrap();
    fg.connect_message(src, 1, two, 1).unwrap();
    fg.run();

    let two = fg.get::<TwoChannels>(two).unwrap();
    assert_eq!(two.messages, vec![1, 2]);
    assert_eq!(two.commands, vec![10, 20]);
    // Each function was told which of its ports had something waiting.
    assert!(two.waiting.contains(&vec![0]));
    assert!(two.waiting.contains(&vec![1]));
}

#[test]
fn a_channel_needs_a_function() {
    define_commands();
    struct NoFunction(TwoChannels);
    impl Block for NoFunction {
        fn name(&self) -> &str {
            "nofn"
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
            2
        }
        fn listener(&self, idx: usize) -> &Listener {
            self.0.listener(idx)
        }
        fn work(&mut self) -> WorkStatus {
            WorkStatus::Done
        }
        fn as_any(&self) -> &dyn Any {
            self
        }
        fn as_any_mut(&mut self) -> &mut dyn Any {
            self
        }
    }

    let mut fg = Flowgraph::new();
    let mut edit = fg.edit();
    edit.add_with("nofn", || NoFunction(TwoChannels::new()))
        .unwrap();
    let err = fg.apply(edit).unwrap_err().to_string();
    assert_eq!(
        err,
        "block 'nofn' listener 1 is on channel 'test_commands', but the block has no function for it"
    );
}

#[test]
fn functions_must_match_their_channels() {
    struct Wrong(Vec<Handler>);
    impl Block for Wrong {
        fn name(&self) -> &str {
            "wrong"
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
        fn work(&mut self) -> WorkStatus {
            WorkStatus::Done
        }
        fn handlers(&self) -> Vec<Handler> {
            self.0.clone()
        }
        fn as_any(&self) -> &dyn Any {
            self
        }
        fn as_any_mut(&mut self) -> &mut dyn Any {
            self
        }
    }

    let try_add = |handlers: Vec<Handler>| {
        let mut fg = Flowgraph::new();
        let mut edit = fg.edit();
        edit.add_with("wrong", move || Wrong(handlers)).unwrap();
        fg.apply(edit).unwrap_err().to_string()
    };
    assert_eq!(
        try_add(vec![Handler::indirect(channel::DATA)]),
        "block 'wrong' function is on channel 'data', which is direct flow"
    );
    assert_eq!(
        try_add(vec![
            Handler::direct(channel::DATA),
            Handler::direct(channel::DATA)
        ]),
        "block 'wrong' has two functions for channel 'data'"
    );
    assert_eq!(
        try_add(vec![Handler::direct("test_missing_channel")]),
        "no channel named 'test_missing_channel'"
    );
}

/// Hears messages but never reads them.
struct Deaf {
    listener: Listener,
    calls: usize,
}

impl Block for Deaf {
    fn name(&self) -> &str {
        "deaf"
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
        self.calls += 1;
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

#[test]
fn unread_messages_dont_keep_a_run_going() {
    let mut fg = Flowgraph::new();
    let src = fg.add(Sender::new(
        "src",
        vec![Emitter::new::<i32>()],
        vec![(0, 1), (0, 2)],
    ));
    let deaf = fg.add(Deaf {
        listener: Listener::new::<i32>(),
        calls: 0,
    });
    fg.connect_message(src, 0, deaf, 0).unwrap();
    fg.run(); // returns, though the messages are never read
    let deaf = fg.get::<Deaf>(deaf).unwrap();
    assert_eq!(deaf.calls, 1, "called once, when the messages arrived");
    assert_eq!(deaf.listener.len(), 2);
}

#[test]
fn the_execution_policy_sets_the_budget() {
    define_commands();
    let mut fg = Flowgraph::new();
    let two = fg.add(TwoChannels::new());
    let src = fg.add(Sender::new(
        "src",
        vec![Emitter::new::<i32>()],
        vec![(0, 1)],
    ));
    fg.connect_message(src, 0, two, 0).unwrap();
    fg.override_channel(
        "messages",
        Override::new().execution(OnArrival { budget: Some(2) }),
    )
    .unwrap();
    fg.run();
    let two = fg.get::<TwoChannels>(two).unwrap();
    // The work function (data) has no budget; the messages one has 2.
    assert_eq!(two.budgets, vec![None, Some(2)]);
}

#[test]
fn every_round_on_an_indirect_channel_calls_without_messages() {
    let mut fg = Flowgraph::new();
    let deaf = fg.add(Deaf {
        listener: Listener::new::<i32>(),
        calls: 0,
    });
    fg.override_channel("messages", Override::new().execution(channel::EveryRound))
        .unwrap();
    fg.run();
    // Called in each of the run's two rounds (the first finishes
    // `work`), with nothing waiting.
    assert_eq!(fg.get::<Deaf>(deaf).unwrap().calls, 2);
}

#[test]
fn policies_include_execution() {
    let names = channel::policy::execution_names();
    assert!(names.contains(&"every_round".to_string()));
    assert!(names.contains(&"on_arrival".to_string()));
    let p = channel::policy::execution(
        "on_arrival",
        &aether::spec::Params::new().with("budget", "4"),
    )
    .unwrap();
    assert_eq!(p.budget(), Some(4));
    assert!(
        channel::policy::execution(
            "on_arrival",
            &aether::spec::Params::new().with("budget", "0"),
        )
        .is_err()
    );
    assert_eq!(
        channel::find("data").unwrap().execution_policy().name(),
        "every_round"
    );
    assert_eq!(
        channel::find("messages").unwrap().execution_policy().name(),
        "on_arrival"
    );
}
