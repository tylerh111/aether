//! Routing indirect flow with filters ([`aether::filter`],
//! [`aether::Flowgraph::listen`]): which emitters a listener hears.

use std::any::Any;

use aether::channel::DropOldest;
use aether::filter::{self, Filter, UPSTREAM};
use aether::flowgraph::{ConnectionKind, EditError};
use aether::indirect::{Emitter, Envelope, Listener, Source};
use aether::{Block, BlockId, Flowgraph, InputPort, OutputPort, WorkStatus};

/// What a talker sends: an `i32` or a `String`, on one of its emitters.
#[derive(Clone)]
enum Say {
    Int(usize, i32),
    Text(usize, &'static str),
}

/// Has a data output (closed at once, so it can sit upstream of an
/// [`Ear`]) and emitters, and sends its script from `work`.
struct Talker {
    name: String,
    output: OutputPort,
    emitters: Vec<Emitter>,
    script: Vec<Say>,
}

impl Talker {
    fn new(name: &str, emitters: Vec<Emitter>, script: Vec<Say>) -> Self {
        Talker {
            name: name.into(),
            output: OutputPort::new::<f32>(),
            emitters,
            script,
        }
    }

    /// One `i32` emitter, named `alerts`, sending `values`.
    fn alerts(name: &str, values: &[i32]) -> Self {
        Self::new(
            name,
            vec![Emitter::new::<i32>().named("alerts")],
            values.iter().map(|v| Say::Int(0, *v)).collect(),
        )
    }
}

impl Block for Talker {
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
    fn num_emitters(&self) -> usize {
        self.emitters.len()
    }
    fn emitter(&self, idx: usize) -> &Emitter {
        &self.emitters[idx]
    }
    fn work(&mut self) -> WorkStatus {
        for say in self.script.drain(..) {
            match say {
                Say::Int(port, v) => self.emitters[port].send(v),
                Say::Text(port, t) => self.emitters[port].send(t.to_string()),
            }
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

/// Has a data input and listeners, and writes down every message it
/// hears: `(listener, text, source)`.
struct Ear {
    name: String,
    input: InputPort,
    listeners: Vec<Listener>,
    heard: Vec<(usize, String, Option<Source>)>,
}

impl Ear {
    fn new(name: &str, listeners: Vec<Listener>) -> Self {
        Ear {
            name: name.into(),
            input: InputPort::new::<f32>(),
            listeners,
            heard: Vec::new(),
        }
    }

    fn ints(name: &str) -> Self {
        Self::new(name, vec![Listener::new::<i32>()])
    }

    fn texts(&self) -> Vec<String> {
        self.heard.iter().map(|(_, t, _)| t.clone()).collect()
    }
}

fn text(envelope: &Envelope) -> String {
    if let Some(v) = envelope.downcast_ref::<i32>() {
        v.to_string()
    } else if let Some(t) = envelope.downcast_ref::<String>() {
        t.clone()
    } else {
        format!("<{}>", envelope.type_name())
    }
}

impl Block for Ear {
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
    fn num_listeners(&self) -> usize {
        self.listeners.len()
    }
    fn listener(&self, idx: usize) -> &Listener {
        &self.listeners[idx]
    }
    fn work(&mut self) -> WorkStatus {
        while self.input.pop::<f32>().is_some() {}
        if self.input.is_closed() {
            WorkStatus::Done
        } else {
            WorkStatus::Idle
        }
    }
    fn handle_messages(&mut self) {
        for (i, listener) in self.listeners.iter().enumerate() {
            while let Some(envelope) = listener.try_recv_envelope() {
                self.heard.push((i, text(&envelope), envelope.source()));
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

fn heard(fg: &Flowgraph, ear: BlockId) -> Vec<String> {
    fg.get::<Ear>(ear).unwrap().texts()
}

#[test]
fn upstream_hears_only_blocks_wired_into_the_listener() {
    let mut fg = Flowgraph::new();
    let near = fg.add(Talker::alerts("near", &[1]));
    let far = fg.add(Talker::alerts("far", &[2]));
    let ear = fg.add(Ear::ints("ear"));
    fg.connect(near, 0, ear, 0).unwrap();
    fg.listen(ear, 0, [UPSTREAM]).unwrap();
    assert_eq!(fg.streams().len(), 1);
    assert_eq!(fg.streams()[0].src, near);
    assert_eq!(fg.streams()[0].kind, ConnectionKind::Indirect);
    fg.run();
    assert_eq!(heard(&fg, ear), vec!["1"]);
    // `connections` lists the wire, then the stream.
    let all = fg.connections();
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].kind, ConnectionKind::Direct);
    assert_eq!(all[1].kind, ConnectionKind::Indirect);
    let _ = far;
}

#[test]
fn depth_reaches_further_upstream() {
    struct Pass {
        input: InputPort,
        output: OutputPort,
    }
    impl Block for Pass {
        fn name(&self) -> &str {
            "pass"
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
        fn work(&mut self) -> WorkStatus {
            if self.input.is_closed() {
                self.output.close();
                return WorkStatus::Done;
            }
            WorkStatus::Idle
        }
        fn as_any(&self) -> &dyn Any {
            self
        }
        fn as_any_mut(&mut self) -> &mut dyn Any {
            self
        }
    }
    let build = |depth: usize| {
        let mut fg = Flowgraph::new();
        let src = fg.add(Talker::alerts("src", &[7]));
        let pass = fg.add(Pass {
            input: InputPort::new::<f32>(),
            output: OutputPort::new::<f32>(),
        });
        let ear = fg.add(Ear::ints("ear"));
        fg.connect(src, 0, pass, 0).unwrap();
        fg.connect(pass, 0, ear, 0).unwrap();
        fg.listen(ear, 0, [Filter::Upstream(depth)]).unwrap();
        fg.run();
        heard(&fg, ear)
    };
    assert!(build(1).is_empty());
    assert_eq!(build(2), vec!["7"]);
}

#[test]
fn filters_by_block_port_and_type() {
    let mut fg = Flowgraph::new();
    let a = fg.add(Talker::new(
        "a",
        vec![
            Emitter::new::<i32>().named("alerts"),
            Emitter::new::<i32>().named("noise"),
            Emitter::new::<String>().named("notes"),
        ],
        vec![Say::Int(0, 1), Say::Int(1, 2), Say::Text(2, "hi")],
    ));
    let b = fg.add(Talker::alerts("b", &[3]));
    let ears = fg.add(Ear::new(
        "ears",
        vec![
            Listener::new::<i32>(), // a's alerts only
            Listener::any(),        // everything not from b
            Listener::any(),        // strings, by type
            Listener::new::<i32>(), // "emit1" (unnamed default) never matches
        ],
    ));
    fg.listen(ears, 0, [Filter::from([a]).and(Filter::ports(["alerts"]))])
        .unwrap();
    fg.listen(ears, 1, [Filter::from(["b"]).not()]).unwrap();
    fg.listen(ears, 2, [Filter::of_type::<String>()]).unwrap();
    fg.listen(ears, 3, [Filter::ports(["emit1"])]).unwrap();
    fg.run();

    let ear = fg.get::<Ear>(ears).unwrap();
    let on = |i: usize| {
        ear.heard
            .iter()
            .filter(|(l, _, _)| *l == i)
            .map(|(_, t, _)| t.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(on(0), vec!["1"]);
    assert_eq!(on(1), vec!["1", "2", "hi"]);
    assert_eq!(on(2), vec!["hi"]);
    assert!(on(3).is_empty());
    // Each message says which stream it came by.
    let (_, _, source) = &ear.heard.iter().find(|(l, _, _)| *l == 2).unwrap();
    assert_eq!(*source, Some(Source { block: a, port: 2 }));
    assert!(
        fg.route_warnings()
            .iter()
            .any(|w| w.contains("'ears:listen3' hears nothing")),
        "{:?}",
        fg.route_warnings()
    );
    let _ = b;
}

#[test]
fn a_typed_listener_hears_only_its_type() {
    let mut fg = Flowgraph::new();
    fg.add(Talker::new(
        "t",
        vec![Emitter::new::<String>(), Emitter::new::<i32>()],
        vec![Say::Text(0, "no"), Say::Int(1, 5)],
    ));
    let ear = fg.add(Ear::ints("ear"));
    fg.listen(ear, 0, [filter::EVERYTHING]).unwrap();
    assert_eq!(fg.streams().len(), 1);
    fg.run();
    assert_eq!(heard(&fg, ear), vec!["5"]);
}

#[test]
fn payload_filters_run_per_message() {
    let mut fg = Flowgraph::new();
    let src = fg.add(Talker::alerts("src", &[1, 5, 2, 9]));
    let ear = fg.add(Ear::ints("ear"));
    let big = Filter::payload(|e| e.downcast_ref::<i32>().is_some_and(|v| *v > 3));
    // Only from src, and only the big ones.
    fg.listen(ear, 0, [Filter::from([src]).and(big)]).unwrap();
    fg.run();
    assert_eq!(heard(&fg, ear), vec!["5", "9"]);
}

#[test]
fn a_payload_filter_or_a_plain_one() {
    let mut fg = Flowgraph::new();
    let src = fg.add(Talker::alerts("src", &[1, 5]));
    let ear = fg.add(Ear::ints("ear"));
    let big = Filter::payload(|e| e.downcast_ref::<i32>().is_some_and(|v| *v > 3));
    // Two subscriptions: one passing everything wins.
    fg.listen(ear, 0, [big]).unwrap();
    fg.connect_message(src, 0, ear, 0).unwrap();
    fg.run();
    assert_eq!(heard(&fg, ear), vec!["1", "5"]);
}

#[test]
fn streams_follow_blocks_that_come_and_go() {
    let mut fg = Flowgraph::new();
    let ear = fg.add(Ear::ints("ear"));
    fg.listen(ear, 0, [Filter::from(["late"])]).unwrap();
    assert!(fg.streams().is_empty());
    assert_eq!(fg.route_warnings().len(), 1);

    let late = fg.add(Talker::alerts("late", &[4]));
    assert_eq!(fg.streams().len(), 1);
    assert!(fg.route_warnings().is_empty());
    fg.run();
    assert_eq!(heard(&fg, ear), vec!["4"]);

    fg.remove(late).unwrap();
    assert!(fg.streams().is_empty());
    // A new block with the name is heard too.
    let mut edit = fg.edit();
    edit.add_with("late", || Talker::alerts("late", &[8]))
        .unwrap();
    fg.apply(edit).unwrap();
    fg.run();
    assert_eq!(heard(&fg, ear), vec!["4", "8"]);
}

#[test]
fn connect_message_is_one_exact_subscription() {
    let mut fg = Flowgraph::new();
    let src = fg.add(Talker::alerts("src", &[1]));
    let ear = fg.add(Ear::ints("ear"));
    fg.connect_message(src, 0, ear, 0).unwrap();
    assert!(matches!(
        fg.connect_message(src, 0, ear, 0),
        Err(e) if e.to_string().contains("already connected")
    ));
    let listens = fg.listens();
    assert_eq!(listens.len(), 1);
    assert!(matches!(listens[0].2, Filter::Emitter(_, _)));

    fg.disconnect_message(src, 0, ear, 0).unwrap();
    assert!(fg.streams().is_empty());
    assert!(matches!(
        fg.disconnect_message(src, 0, ear, 0),
        Err(EditError::NotConnected(_))
    ));

    // A strings emitter can't be connected to an i32 listener.
    let words = fg.add(Talker::new("words", vec![Emitter::new::<String>()], vec![]));
    let err = fg
        .connect_message(words, 0, ear, 0)
        .unwrap_err()
        .to_string();
    assert!(err.contains("message type mismatch"), "{err}");
    // But an untyped listener hears it.
    let any = fg.add(Ear::new("any", vec![Listener::any()]));
    fg.connect_message(words, 0, any, 0).unwrap();
}

#[test]
fn unlisten_takes_everything_away() {
    let mut fg = Flowgraph::new();
    let src = fg.add(Talker::alerts("src", &[1]));
    let ear = fg.add(Ear::ints("ear"));
    fg.connect_message(src, 0, ear, 0).unwrap();
    fg.listen(ear, "listen0", [filter::EVERYTHING]).unwrap();
    assert_eq!(fg.listens().len(), 2);
    assert_eq!(fg.streams().len(), 1, "one stream, however many reasons");
    fg.unlisten(ear, 0).unwrap();
    assert!(fg.listens().is_empty());
    assert!(fg.streams().is_empty());
    fg.run();
    assert!(heard(&fg, ear).is_empty());
}

#[test]
fn a_bad_listen_fails_the_whole_edit() {
    let mut fg = Flowgraph::new();
    let src = fg.add(Talker::alerts("src", &[1]));
    let ear = fg.add(Ear::ints("ear"));
    let mut edit = fg.edit();
    edit.listen(ear, 0, [filter::EVERYTHING])
        .listen(ear, "nope", [filter::EVERYTHING]);
    let err = fg.apply(edit).unwrap_err();
    assert_eq!(
        err,
        EditError::NoPort {
            block: "ear".into(),
            port: "listener 'nope'".into()
        }
    );
    assert!(fg.listens().is_empty());
    let _ = src;
}

#[test]
fn a_replacement_keeps_its_listeners_subscriptions() {
    let mut fg = Flowgraph::new();
    fg.add(Talker::alerts("src", &[1]));
    let ear = fg.add(Ear::ints("ear"));
    fg.listen(ear, 0, [filter::EVERYTHING]).unwrap();
    fg.replace(ear, Ear::ints("ear")).unwrap();
    assert_eq!(fg.streams().len(), 1);
    fg.run();
    assert_eq!(heard(&fg, ear), vec!["1"]);

    // A replacement without the listener is refused.
    let err = fg
        .replace(ear, Ear::new("ear", vec![]))
        .map(drop)
        .unwrap_err();
    assert!(
        matches!(&err, EditError::Incompatible { message, .. } if message.contains("listener 0")),
        "{err}"
    );
}

#[test]
fn a_listener_can_have_its_own_loss() {
    let mut fg = Flowgraph::new();
    let src = fg.add(Talker::alerts("src", &[1, 2, 3]));
    let ear = fg.add(Ear::ints("ear"));
    fg.connect_message(src, 0, ear, 0).unwrap();
    fg.set_listener_loss(
        ear,
        0,
        Some(std::sync::Arc::new(DropOldest { capacity: 1 })),
    )
    .unwrap();
    fg.run();
    assert_eq!(heard(&fg, ear), vec!["3"]);
}

#[test]
fn a_handle_queues_listening() {
    let mut fg = Flowgraph::new();
    fg.add(Talker::alerts("src", &[6]));
    let ear = fg.add(Ear::ints("ear"));
    let handle = fg.handle();
    handle.listen("ear", 0, [Filter::from(["src"])]);
    assert!(fg.streams().is_empty(), "queued until the run");
    fg.run();
    assert_eq!(heard(&fg, ear), vec!["6"]);
    handle.unlisten("ear", 0);
    fg.run();
    assert!(fg.listens().is_empty());
}

#[test]
fn named_filters() {
    let names = filter::names();
    for name in ["everything", "upstream", "downstream", "same_scope"] {
        assert!(names.contains(&name.to_string()), "{name}");
    }
    let deep = filter::named("upstream", &aether::spec::Params::new().with("depth", "3")).unwrap();
    assert!(matches!(deep, Filter::Upstream(3)));
    assert!(filter::named("nope", &aether::spec::Params::new()).is_err());
    filter::register("test_alerts", |_| Ok(Filter::ports(["alerts"])));
    assert!(matches!(
        filter::named("test_alerts", &aether::spec::Params::new()).unwrap(),
        Filter::Ports(_)
    ));
}

#[test]
fn specs_route_with_listen_entries() {
    let mut loaded = aether::spec::from_json(
        r#"{
          "version": "0.0.0",
          "name": "routes",
          "scope": {
            "id": "global",
            "blocks": [
              { "id": "src", "type": "vector_source_f32", "params": { "items_f32": [0.5, 2.0, 3.0] } },
              { "id": "watch", "type": "threshold", "params": { "threshold": 1.0 } },
              { "id": "quiet", "type": "threshold", "params": { "threshold": 2.5 } },
              { "id": "all", "type": "message_log" },
              { "id": "some", "type": "message_log" },
              { "id": "none", "type": "message_log" }
            ],
            "connections": [
              { "from_block": "src", "to_block": "watch" },
              { "from_block": "src", "to_block": "quiet" }
            ],
            "listen": [
              { "block": "all", "filters": ["everything"] },
              { "block": "some", "port": 0, "filters": [{ "from": ["watch"] }],
                "policies": { "loss": { "kind": "drop_oldest", "params": { "capacity": 1 } } } },
              { "block": "none", "filters": [{ "not": "everything" }] }
            ]
          }
        }"#,
    )
    .unwrap();
    let fg = &mut loaded.flowgraph;
    assert_eq!(fg.streams().len(), 3, "{:?}", fg.streams());
    // `some` holds one message at a time: deliver in rounds, so it reads
    // each before the next arrives.
    fg.override_channel(
        aether::channel::MESSAGES,
        aether::channel::Override::new().plane(aether::plane::DATA),
    )
    .unwrap();
    fg.run();
    let count = |name: &str| {
        let id = fg.find(name).unwrap();
        let summary = fg.block(id).report().unwrap().summary;
        summary.split(',').next().unwrap().to_string()
    };
    assert_eq!(count("all"), "3 messages");
    assert_eq!(count("some"), "2 messages");
    assert_eq!(count("none"), "0 messages");

    let err = aether::spec::from_json(
        r#"{ "version": "0.0.0", "name": "bad", "scope": { "id": "global",
          "blocks": [{ "id": "log", "type": "message_log" }],
          "listen": [{ "block": "log", "filters": ["nope"] }] } }"#,
    )
    .unwrap_err()
    .to_string();
    assert_eq!(err, "'log' listen entry: no filter named 'nope'");
}

#[test]
fn toml_specs_route_too() {
    let loaded = aether::spec::from_toml(
        r#"
version = "0.0.0"
name = "routes"

[scope]
id = "global"

[[scope.blocks]]
id = "src"
type = "vector_source_f32"
params = { items_f32 = [2.0] }

[[scope.blocks]]
id = "watch"
type = "threshold"
params = { threshold = 1.0 }

[[scope.blocks]]
id = "log"
type = "message_log"

[[scope.connections]]
from_block = "src"
to_block = "watch"

[[scope.listen]]
block = "log"
filters = [{ types = ["string"], upstream = 1 }, "everything"]
"#,
    )
    .unwrap();
    assert_eq!(loaded.flowgraph.streams().len(), 1);
}

#[test]
fn xml_specs_route_too() {
    let loaded = aether::spec::from_xml(
        r#"<flowgraph>
  <version>0.0.0</version>
  <name>routes</name>
  <scope>
    <id>global</id>
    <blocks><id>src</id><type>vector_source_f32</type><params><items_f32>2.0</items_f32></params></blocks>
    <blocks><id>watch</id><type>threshold</type><params><threshold>1.0</threshold></params></blocks>
    <blocks><id>log</id><type>message_log</type></blocks>
    <blocks><id>other</id><type>message_log</type></blocks>
    <connections><from_block>src</from_block><to_block>watch</to_block></connections>
    <listen>
      <block>log</block>
      <port>0</port>
      <filters><from>watch</from><upstream>2</upstream></filters>
    </listen>
    <listen>
      <block>other</block>
      <filters>everything</filters>
    </listen>
  </scope>
</flowgraph>"#,
    )
    .unwrap();
    // log's filter needs watch to be upstream of it too, which it isn't.
    let streams = loaded.flowgraph.streams();
    assert_eq!(streams.len(), 1, "{streams:?}");
    assert_eq!(streams[0].dst, loaded.flowgraph.find("other").unwrap());
}

#[test]
fn spec_listeners_hear_into_scopes() {
    let mut loaded = aether::spec::from_json(
        r#"{
          "version": "0.0.0",
          "name": "scoped",
          "scope": {
            "id": "global",
            "scopes": [{
              "id": "watcher",
              "blocks": [
                { "id": "in", "type": "entry" },
                { "id": "watch", "type": "threshold", "params": { "threshold": 1.0 } },
                { "id": "out", "type": "exit" }
              ],
              "connections": [
                { "from_block": "in", "to_block": "watch" },
                { "from_block": "watch", "to_block": "out" }
              ]
            }],
            "blocks": [
              { "id": "src", "type": "vector_source_f32", "params": { "items_f32": [0.5, 2.0, 3.0] } },
              { "id": "one", "type": "scope_ref", "params": { "scope": "watcher" } },
              { "id": "two", "type": "scope_ref", "params": { "scope": "watcher" } },
              { "id": "sink", "type": "vector_sink_f32" },
              { "id": "by_path", "type": "message_log" },
              { "id": "by_scope", "type": "message_log" }
            ],
            "connections": [
              { "from_block": "src", "to_block": "one" },
              { "from_block": "one", "to_block": "two" },
              { "from_block": "two", "to_block": "sink" }
            ],
            "listen": [
              { "block": "by_path", "filters": [{ "from": ["one.watch"] }] },
              { "block": "by_scope", "filters": [{ "scope": "one" }, { "scope": "two" }] }
            ]
          }
        }"#,
    )
    .unwrap();
    let fg = &mut loaded.flowgraph;
    assert_eq!(fg.streams().len(), 3, "{:?}", fg.streams());
    fg.run();
    let count = |name: &str| {
        let id = fg.find(name).unwrap();
        let summary = fg.block(id).report().unwrap().summary;
        summary.split(',').next().unwrap().to_string()
    };
    assert_eq!(count("by_path"), "2 messages");
    assert_eq!(count("by_scope"), "4 messages");
}
