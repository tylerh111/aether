//! Channels and their policies ([`aether::channel`]): the defaults keep
//! today's behavior, extension authors define channels, and spec authors
//! override them per flowgraph.

use std::any::Any;

use aether::blocks::{VectorSink, VectorSource};
use aether::channel::{
    self, Channel, ChannelError, DropNewest, DropOldest, Flow, Lifecycle, NeverCloses, Override,
};
use aether::flowgraph::EditError;
use aether::indirect::{Emitter, Listener};
use aether::spec::Params;
use aether::{Block, Flowgraph, Handler, InputPort, OutputPort, WorkStatus};

/// Pushes every item in one call, then closes.
struct Burst {
    name: String,
    items: Vec<f32>,
    output: OutputPort,
    /// Whether to close once the items are out, or stay open, idle.
    close: bool,
}

impl Burst {
    fn new(name: &str, items: Vec<f32>) -> Self {
        Self {
            name: name.into(),
            items,
            output: OutputPort::new::<f32>(),
            close: true,
        }
    }

    fn open(name: &str) -> Self {
        Self {
            close: false,
            ..Self::new(name, Vec::new())
        }
    }

    fn on(mut self, channel: &'static str) -> Self {
        self.output = self.output.on(channel);
        self
    }
}

impl Block for Burst {
    fn name(&self) -> &str {
        &self.name
    }
    fn num_inputs(&self) -> usize {
        0
    }
    fn num_outputs(&self) -> usize {
        1
    }
    fn input(&self, idx: usize) -> &InputPort {
        panic!("no input {idx}")
    }
    fn output(&self, _: usize) -> &OutputPort {
        &self.output
    }
    fn handlers(&self) -> Vec<Handler> {
        vec![Handler::direct(self.output.channel())]
    }
    fn work(&mut self) -> WorkStatus {
        for item in self.items.drain(..) {
            self.output.push(item);
        }
        if !self.close {
            return WorkStatus::Idle;
        }
        self.output.close();
        WorkStatus::Done
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

/// Collects `f32`s from one input, on any channel.
struct Collect {
    name: String,
    input: InputPort,
    got: Vec<f32>,
}

impl Collect {
    fn new(name: &str) -> Self {
        Self {
            name: name.into(),
            input: InputPort::new::<f32>(),
            got: Vec::new(),
        }
    }

    fn on(mut self, channel: &'static str) -> Self {
        self.input = self.input.on(channel);
        self
    }
}

impl Block for Collect {
    fn name(&self) -> &str {
        &self.name
    }
    fn num_inputs(&self) -> usize {
        1
    }
    fn num_outputs(&self) -> usize {
        0
    }
    fn input(&self, _: usize) -> &InputPort {
        &self.input
    }
    fn output(&self, idx: usize) -> &OutputPort {
        panic!("no output {idx}")
    }
    fn handlers(&self) -> Vec<Handler> {
        vec![Handler::direct(self.input.channel())]
    }
    fn work(&mut self) -> WorkStatus {
        let mut any = false;
        while let Some(x) = self.input.pop::<f32>() {
            self.got.push(x);
            any = true;
        }
        if any {
            WorkStatus::Ok
        } else if self.input.is_closed() {
            WorkStatus::Done
        } else {
            WorkStatus::Idle
        }
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

/// Sends every `i32` it's given, in one call, on its emitter.
struct Shout {
    name: String,
    emitter: Emitter,
    pending: Vec<i32>,
}

impl Block for Shout {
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
    fn emitter(&self, _: usize) -> &Emitter {
        &self.emitter
    }
    fn work(&mut self) -> WorkStatus {
        for m in self.pending.drain(..) {
            self.emitter.send(m);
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

/// Keeps every `i32` message it hears.
struct Hear {
    name: String,
    listener: Listener,
    got: Vec<i32>,
}

impl Block for Hear {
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
    fn listener(&self, _: usize) -> &Listener {
        &self.listener
    }
    fn work(&mut self) -> WorkStatus {
        WorkStatus::Done
    }
    fn handle_messages(&mut self) {
        while let Some(m) = self.listener.try_recv::<i32>() {
            self.got.push(m);
        }
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

/// A sink added before its source, so the source's burst waits in the
/// sink's queue until the next round.
fn burst_into_sink(fg: &mut Flowgraph, items: Vec<f32>) -> aether::BlockId {
    let dst = fg.add(Collect::new("dst"));
    let src = fg.add(Burst::new("src", items));
    fg.connect(src, 0, dst, 0).unwrap();
    dst
}

#[test]
fn the_core_defines_data_and_messages() {
    let data = channel::find(channel::DATA).unwrap();
    assert_eq!(data.flow(), Flow::Direct);
    assert_eq!(data.plane_name(), channel::DATA_PLANE);
    assert_eq!(data.lifecycle_policy().name(), "all_closed");
    assert!(data.loss_policy().is_lossless());

    let messages = channel::find(channel::MESSAGES).unwrap();
    assert_eq!(messages.flow(), Flow::Indirect);
    assert_eq!(messages.plane_name(), channel::CONTROL_PLANE);
    assert_eq!(messages.lifecycle_policy().name(), "none");
    assert!(channel::is_builtin("messages"));

    assert_eq!(InputPort::new::<f32>().channel(), "data");
    assert_eq!(Listener::new::<i32>().channel(), "messages");
}

#[test]
fn data_never_drops_by_default() {
    let mut fg = Flowgraph::new();
    let dst = burst_into_sink(&mut fg, vec![1.0, 2.0, 3.0, 4.0, 5.0]);
    fg.run();
    assert_eq!(
        fg.get::<Collect>(dst).unwrap().got,
        vec![1.0, 2.0, 3.0, 4.0, 5.0]
    );
}

#[test]
fn overriding_data_loss_drops_items() {
    let mut fg = Flowgraph::new();
    let dst = burst_into_sink(&mut fg, vec![1.0, 2.0, 3.0, 4.0, 5.0]);
    fg.override_channel("data", Override::new().loss(DropOldest { capacity: 2 }))
        .unwrap();
    assert_eq!(
        fg.channel("data").unwrap().loss_policy().name(),
        "drop_oldest"
    );
    fg.run();
    assert_eq!(fg.get::<Collect>(dst).unwrap().got, vec![4.0, 5.0]);

    // The override is this flowgraph's alone.
    assert!(channel::find("data").unwrap().loss_policy().is_lossless());
    let aspects = fg.channel_overrides();
    assert_eq!(aspects.len(), 1);
    assert_eq!(aspects[0].0, "data");
    assert_eq!(aspects[0].1.aspects(), vec!["loss"]);
}

#[test]
fn drop_newest_keeps_the_first_items() {
    let mut fg = Flowgraph::new();
    fg.override_channel("data", Override::new().loss(DropNewest { capacity: 2 }))
        .unwrap();
    // Blocks added after the override follow it too.
    let dst = burst_into_sink(&mut fg, vec![1.0, 2.0, 3.0]);
    fg.run();
    assert_eq!(fg.get::<Collect>(dst).unwrap().got, vec![1.0, 2.0]);
}

#[test]
fn any_closed_lifecycle_closes_on_the_first_upstream() {
    let build = || {
        let mut fg = Flowgraph::new();
        let done = fg.add(Burst::new("done", vec![1.0]));
        let open = fg.add(Burst::open("open"));
        let dst = fg.add(Collect::new("dst"));
        fg.connect(done, 0, dst, 0).unwrap();
        fg.connect(open, 0, dst, 0).unwrap();
        (fg, dst)
    };

    // By default, the input waits for the upstream that's still open.
    let (mut fg, dst) = build();
    fg.run();
    assert!(!fg.is_done(dst));

    let (mut fg, dst) = build();
    fg.override_channel("data", Override::new().lifecycle(channel::AnyClosed))
        .unwrap();
    fg.run();
    assert!(fg.is_done(dst));
    assert_eq!(fg.get::<Collect>(dst).unwrap().got, vec![1.0]);
}

#[test]
fn an_extension_channel_carries_data() {
    channel::define(Channel::new("test_fast", Flow::Direct)).unwrap();
    assert!(matches!(
        channel::define(Channel::new("test_fast", Flow::Direct)),
        Err(ChannelError::Taken(_))
    ));

    let mut fg = Flowgraph::new();
    let src = fg.add(Burst::new("src", vec![1.0, 2.0]).on("test_fast"));
    let dst = fg.add(Collect::new("dst").on("test_fast"));
    fg.connect(src, 0, dst, 0).unwrap();
    fg.run();
    assert_eq!(fg.get::<Collect>(dst).unwrap().got, vec![1.0, 2.0]);
}

#[test]
fn an_extension_channel_has_its_own_policies() {
    channel::define(Channel::new("test_lossy", Flow::Direct).loss(DropOldest { capacity: 1 }))
        .unwrap();
    let mut fg = Flowgraph::new();
    let lossy = fg.add(Collect::new("lossy").on("test_lossy"));
    let plain = fg.add(Collect::new("plain"));
    let a = fg.add(Burst::new("a", vec![1.0, 2.0, 3.0]).on("test_lossy"));
    let b = fg.add(Burst::new("b", vec![1.0, 2.0, 3.0]));
    fg.connect(a, 0, lossy, 0).unwrap();
    fg.connect(b, 0, plain, 0).unwrap();
    fg.run();
    assert_eq!(fg.get::<Collect>(lossy).unwrap().got, vec![3.0]);
    assert_eq!(fg.get::<Collect>(plain).unwrap().got, vec![1.0, 2.0, 3.0]);
}

#[test]
fn ports_must_be_on_a_defined_channel_of_their_flow() {
    let mut fg = Flowgraph::new();
    let mut edit = fg.edit();
    edit.add_with("ghost", || Collect::new("ghost").on("test_no_such_channel"))
        .unwrap();
    let err = fg.apply(edit).unwrap_err();
    assert_eq!(
        err,
        EditError::Channel(ChannelError::Unknown("test_no_such_channel".into()))
    );
    assert!(fg.find("ghost").is_none());

    let mut edit = fg.edit();
    edit.add_with("wrong", || Collect::new("wrong").on(channel::MESSAGES))
        .unwrap();
    let err = fg.apply(edit).unwrap_err().to_string();
    assert_eq!(
        err,
        "block 'wrong' input 0 is on channel 'messages', which is indirect flow"
    );
}

#[test]
#[should_panic(expected = "no channel named 'test_nowhere'")]
fn adding_a_block_on_an_unknown_channel_panics() {
    let mut fg = Flowgraph::new();
    fg.add(Collect::new("dst").on("test_nowhere"));
}

#[test]
fn indirect_channels_never_close() {
    let err =
        channel::define(Channel::new("test_closing", Flow::Indirect).lifecycle(channel::AllClosed))
            .unwrap_err();
    assert!(
        err.to_string().contains("lifecycle must be 'none'"),
        "{err}"
    );

    let mut fg = Flowgraph::new();
    assert!(
        fg.override_channel("messages", Override::new().lifecycle(channel::AnyClosed))
            .is_err()
    );
    assert_eq!(NeverCloses.name(), "none");
    assert!(
        fg.override_channel("test_unknown", Override::new())
            .is_err()
    );
}

#[test]
fn a_listener_capacity_wins_over_its_channel() {
    let mut fg = Flowgraph::new();
    let bounded = fg.add(Hear {
        name: "bounded".into(),
        listener: Listener::with_capacity::<i32>(Some(1)),
        got: Vec::new(),
    });
    let follows = fg.add(Hear {
        name: "follows".into(),
        listener: Listener::new::<i32>(),
        got: Vec::new(),
    });
    let src = fg.add(Shout {
        name: "src".into(),
        emitter: Emitter::new::<i32>(),
        pending: vec![1, 2, 3, 4],
    });
    fg.connect_message(src, 0, bounded, 0).unwrap();
    fg.connect_message(src, 0, follows, 0).unwrap();
    // On the data plane, all four arrive before either listener reads.
    fg.override_channel(
        "messages",
        Override::new()
            .loss(DropOldest { capacity: 2 })
            .plane(aether::plane::DATA),
    )
    .unwrap();
    fg.run();
    assert_eq!(fg.get::<Hear>(bounded).unwrap().got, vec![4]);
    assert_eq!(fg.get::<Hear>(follows).unwrap().got, vec![3, 4]);
}

#[test]
fn policies_are_found_by_name() {
    let loss = channel::policy::loss("drop_oldest", &Params::new().with("capacity", "3")).unwrap();
    assert_eq!(loss.name(), "drop_oldest");
    assert!(channel::policy::loss("drop_oldest", &Params::new()).is_err());
    assert!(channel::policy::loss("nope", &Params::new()).is_err());
    let names = channel::policy::loss_names();
    assert!(names.contains(&"lossless".to_string()));
    assert!(names.contains(&"drop_newest".to_string()));

    channel::policy::register_loss("test_keep_two", |_| {
        Ok(std::sync::Arc::new(DropOldest { capacity: 2 }))
    });
    let custom = channel::policy::loss("test_keep_two", &Params::new()).unwrap();
    assert_eq!(custom.name(), "drop_oldest");

    let lifecycle = channel::policy::lifecycle("any_closed", &Params::new()).unwrap();
    assert_eq!(lifecycle.name(), "any_closed");
    assert!(channel::policy::lifecycle_names().contains(&"none".to_string()));
}

#[test]
fn vector_sink_still_closes_with_its_source() {
    let mut fg = Flowgraph::new();
    let src = fg.add(VectorSource::new("src", vec![1_i32, 2]));
    let dst = fg.add(VectorSink::<i32>::new("dst"));
    fg.connect(src, 0, dst, 0).unwrap();
    fg.run();
    assert!(fg.is_done(dst));
    assert_eq!(fg.get::<VectorSink<i32>>(dst).unwrap().data(), &[1, 2]);
}

// --- Spec `channels` overrides ------------------------------------------

const CHANNELS_JSON: &str = r#"{
  "version": "0.0.0",
  "name": "overrides",
  "scope": {
    "id": "global",
    "channels": {
      "messages": { "plane": "data", "policies": { "loss": { "kind": "drop_oldest", "params": { "capacity": 4 } } } },
      "errors": { "policies": { "unrouted": "drop", "execution": { "kind": "on_arrival", "params": { "budget": 2 } } } }
    },
    "blocks": [{ "id": "log", "type": "message_log" }]
  }
}"#;

fn check_overrides(fg: &Flowgraph) {
    let messages = fg.channel("messages").unwrap();
    assert_eq!(messages.plane_name(), "data");
    assert_eq!(messages.loss_policy().name(), "drop_oldest");
    let errors = fg.channel("errors").unwrap();
    assert_eq!(errors.unrouted_policy().name(), "drop");
    assert_eq!(errors.execution_policy().budget(), Some(2));
    let aspects: Vec<(String, Vec<&str>)> = fg
        .channel_overrides()
        .iter()
        .map(|(name, o)| (name.clone(), o.aspects()))
        .collect();
    assert_eq!(
        aspects,
        [
            ("errors".to_string(), vec!["execution", "unrouted"]),
            ("messages".to_string(), vec!["plane", "loss"]),
        ]
    );
}

#[test]
fn specs_override_channels() {
    let loaded = aether::spec::from_json(CHANNELS_JSON).unwrap();
    check_overrides(&loaded.flowgraph);
}

#[test]
fn channel_overrides_round_trip_through_every_format() {
    use aether::spec::{self, SpecFormat};
    let parsed = spec::parse(CHANNELS_JSON, SpecFormat::Json).unwrap();
    for format in [SpecFormat::Json, SpecFormat::Toml, SpecFormat::Xml] {
        let text = spec::serialize(&parsed, format).unwrap();
        let again =
            spec::parse(&text, format).unwrap_or_else(|e| panic!("{format:?}: {e}\n{text}"));
        assert_eq!(again, parsed, "{format:?}:\n{text}");
        check_overrides(&spec::build(again).unwrap().flowgraph);
    }
}

#[test]
fn bad_channel_overrides_fail_to_load() {
    let load = |channels: &str, scopes: &str| {
        aether::spec::from_json(&format!(
            r#"{{ "version": "0.0.0", "name": "bad", "scope": {{ "id": "global",
              "channels": {{ {channels} }}, "scopes": [{scopes}] }} }}"#
        ))
        .map(drop)
        .unwrap_err()
        .to_string()
    };
    assert_eq!(
        load(r#""nope": { "plane": "data" }"#, ""),
        "channel 'nope': no channel by that name"
    );
    assert_eq!(
        load(r#""messages": { "plane": "moon" }"#, ""),
        "channel 'messages': channel 'messages' is on plane 'moon', which isn't defined"
    );
    assert_eq!(
        load(r#""messages": { "policies": { "loss": "leaky" } }"#, ""),
        "channel 'messages': no loss policy named 'leaky'"
    );
    assert_eq!(
        load(
            r#""messages": { "policies": { "lifecycle": "all_closed" } }"#,
            ""
        ),
        "channel 'messages': channel 'messages' is indirect, and listeners never close: its lifecycle must be 'none', not 'all_closed'"
    );
    assert_eq!(
        load(
            "",
            r#"{ "id": "inner", "channels": { "errors": { "plane": "data" } } }"#
        ),
        "channel 'errors': scope 'inner' can't override channels; only the root scope can"
    );
    let parse = aether::spec::from_json(
        r#"{ "version": "0.0.0", "name": "bad", "scope": { "id": "global",
          "channels": { "messages": { "plain": "data" } } } }"#,
    )
    .map(drop)
    .unwrap_err()
    .to_string();
    assert!(parse.contains("unknown field `plain`"), "{parse}");
}
