//! Changing a flowgraph while it runs: live params, live variables,
//! handles, stopping, and the blocks built on them (`param_setter`,
//! `variable_setter`, `select`, `route`).

use std::any::Any;

use aether::blocks::{Route, Scale, Select, VectorSink, VectorSource};
use aether::control::{ControlError, Handle, Writer, Writers};
use aether::spec::{self, LoadError};
use aether::variable::Value;
use aether::{Block, Flowgraph, InputPort, OutputPort, WorkStatus};

type Hook = Box<dyn FnMut(f32, &Handle) + Send>;

/// Emits 1.0, 2.0, ... one item per round, and calls `hook` with the
/// flowgraph handle after each item.
struct Counter {
    name: String,
    next: f32,
    limit: Option<f32>,
    output: OutputPort,
    hook: Hook,
    handle: Handle,
}

impl Counter {
    fn new(
        fg: &Flowgraph,
        limit: Option<f32>,
        hook: impl FnMut(f32, &Handle) + Send + 'static,
    ) -> Self {
        Self {
            name: "count".into(),
            next: 1.0,
            limit,
            output: OutputPort::new::<f32>(),
            hook: Box::new(hook),
            handle: fg.handle(),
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
        1
    }
    fn input(&self, _: usize) -> &InputPort {
        unreachable!()
    }
    fn output(&self, _: usize) -> &OutputPort {
        &self.output
    }
    fn work(&mut self) -> WorkStatus {
        if self.limit.is_some_and(|limit| self.next > limit) {
            self.output.close();
            return WorkStatus::Done;
        }
        self.output.push(self.next);
        (self.hook)(self.next, &self.handle);
        self.next += 1.0;
        WorkStatus::Ok
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

/// counter -> scale "amp" -> sink, returning the sink's id.
fn chain(fg: &mut Flowgraph, counter: Counter, gain: f32) -> aether::BlockId {
    let src = fg.add(counter);
    let amp = fg.add(Scale::new("amp", gain));
    let dst = fg.add(VectorSink::<f32>::new("dst"));
    fg.connect(src, 0, amp, 0).unwrap();
    fg.connect(amp, 0, dst, 0).unwrap();
    dst
}

fn data(fg: &Flowgraph, sink: aether::BlockId) -> Vec<f32> {
    fg.get::<VectorSink<f32>>(sink).unwrap().data().to_vec()
}

#[test]
fn set_param_takes_effect_at_once() {
    let mut fg = Flowgraph::new();
    let counter = Counter::new(&fg, Some(2.0), |_, _| {});
    let dst = chain(&mut fg, counter, 1.0);
    fg.set_param("amp", "gain", 3.0_f32).unwrap();
    fg.run();
    assert_eq!(data(&fg, dst), [3.0, 6.0]);
}

#[test]
fn handle_changes_apply_at_the_start_of_the_next_round() {
    let mut fg = Flowgraph::new();
    let counter = Counter::new(&fg, Some(6.0), |n, handle| {
        if n == 3.0 {
            handle.set_param("amp", "gain", 10.0_f32).unwrap();
        }
    });
    let dst = chain(&mut fg, counter, 1.0);
    fg.run();
    assert_eq!(data(&fg, dst), [1.0, 2.0, 3.0, 40.0, 50.0, 60.0]);
}

#[test]
fn changes_queued_from_another_thread_apply_in_the_first_round() {
    let mut fg = Flowgraph::new();
    let handle = fg.handle();
    let counter = Counter::new(&fg, Some(3.0), |_, _| {});
    let dst = chain(&mut fg, counter, 1.0);
    std::thread::spawn(move || handle.set_param("amp", "gain", 0.5_f32).unwrap())
        .join()
        .unwrap();
    fg.run();
    assert_eq!(data(&fg, dst), [0.5, 1.0, 1.5]);
}

#[test]
fn another_thread_can_stop_a_run() {
    let mut fg = Flowgraph::new();
    let handle = fg.handle();
    let counter = Counter::new(&fg, None, |_, _| {});
    let dst = chain(&mut fg, counter, 1.0);
    let stopper = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(20));
        handle.stop();
    });
    fg.run();
    stopper.join().unwrap();
    assert!(!data(&fg, dst).is_empty());
}

#[test]
fn a_stop_requested_before_a_run_ends_it_at_once() {
    let mut fg = Flowgraph::new();
    let counter = Counter::new(&fg, None, |_, _| {});
    let dst = chain(&mut fg, counter, 1.0);
    fg.handle().stop();
    fg.run();
    assert!(data(&fg, dst).is_empty());
}

#[test]
fn stop_ends_a_run_that_would_never_finish() {
    let mut fg = Flowgraph::new();
    let counter = Counter::new(&fg, None, |n, handle| {
        if n == 5.0 {
            handle.stop();
        }
    });
    let dst = chain(&mut fg, counter, 1.0);
    fg.run();
    assert_eq!(data(&fg, dst), [1.0, 2.0, 3.0, 4.0, 5.0]);
}

#[test]
fn changes_are_checked_when_they_are_made() {
    let mut fg = Flowgraph::new();
    fg.add_kind(
        "moving_average",
        "avg",
        &spec::Params::new().with("window", "4"),
        None,
    )
    .unwrap();
    fg.add_kind(
        "vector_source_f32",
        "src",
        &spec::Params::new().with("items_f32", "1.0"),
        None,
    )
    .unwrap();
    let handle = fg.handle();

    let err = handle.set_param("nope", "window", 2).unwrap_err();
    assert_eq!(err, ControlError::UnknownBlock("nope".into()));
    let err = handle.set_param("src", "items_f32", "2.0").unwrap_err();
    assert!(matches!(err, ControlError::NotTunable { .. }), "{err}");
    let err = handle.set_param("avg", "window", "four").unwrap_err();
    assert!(matches!(err, ControlError::InvalidValue { .. }), "{err}");
    let err = handle.set_param("avg", "window", -1).unwrap_err();
    assert!(matches!(err, ControlError::InvalidValue { .. }), "{err}");
    // Text and integers are converted to the param's type.
    handle.set_param("avg", "window", "2").unwrap();
    handle.set_param("avg", "window", 3).unwrap();
    // So is a value outside the param's limits.
    let err = handle.set_param("avg", "window", 0).unwrap_err();
    assert!(
        err.to_string().contains("less than the minimum, 1"),
        "{err}"
    );
}

#[test]
fn blocks_without_a_catalog_entry_check_changes_when_applied() {
    let mut fg = Flowgraph::new();
    let counter = Counter::new(&fg, Some(1.0), |_, _| {});
    chain(&mut fg, counter, 1.0);
    // "count" is a custom block: the handle can't know its params.
    fg.handle().set_param("count", "speed", 2).unwrap();
    // "amp" was added directly, not through the catalog, so its value
    // is checked by the block too.
    fg.handle().set_param("amp", "gain", "loud").unwrap();
    fg.run();
    let errors = fg.take_control_errors();
    assert_eq!(errors.len(), 2, "{errors:?}");
    assert!(matches!(errors[0], ControlError::NotTunable { ref block, .. } if block == "count"));
    assert!(matches!(errors[1], ControlError::InvalidValue { ref block, .. } if block == "amp"));
    assert!(fg.take_control_errors().is_empty());
}

#[test]
fn live_variables_in_code() {
    let mut fg = Flowgraph::new();
    let counter = Counter::new(&fg, Some(4.0), |n, handle| {
        if n == 2.0 {
            handle.set_variable("volume", 5).unwrap();
        }
    });
    let dst = chain(&mut fg, counter, 1.0);
    fg.add_variable("volume", 2.0_f32).unwrap();
    assert_eq!(
        fg.add_variable("volume", 1.0_f32),
        Err(ControlError::DuplicateVariable("volume".into()))
    );
    fg.bind_variable("volume", "amp", "gain").unwrap();
    let err = fg.bind_variable("missing", "amp", "gain").unwrap_err();
    assert_eq!(err, ControlError::UnknownVariable("missing".into()));
    fg.run();
    assert_eq!(data(&fg, dst), [2.0, 4.0, 15.0, 20.0]);
    assert_eq!(fg.variable("volume"), Some(Value::F32(5.0)));
    let err = fg.set_variable("volume", true).unwrap_err();
    assert!(matches!(err, ControlError::VariableType { .. }), "{err}");
    assert_eq!(fg.variables(), [("volume".to_string(), Value::F32(5.0))]);
}

fn wrap(scope: &str) -> String {
    format!(r#"{{ "version": "0.0.0", "name": "t", "scope": {scope} }}"#)
}

#[test]
fn live_spec_variables_drive_every_param_that_uses_them() {
    let scope = r#"{
        "id": "global",
        "variables": [
            { "id": "gain", "type": "f32", "value": "2.0", "live": true },
            { "id": "fixed", "type": "f32", "value": "1.0" }
        ],
        "blocks": [
            { "id": "src", "type": "vector_source_f32", "params": { "items_f32": [1.0] } },
            { "id": "a", "type": "scale", "params": { "gain": "$gain" } },
            { "id": "b", "type": "scale", "params": { "gain": "$gain" } },
            { "id": "c", "type": "scale", "params": { "gain": "$fixed" } },
            { "id": "dst", "type": "vector_sink_f32" }
        ],
        "connections": [
            { "from_block": "src", "to_block": "a" },
            { "from_block": "a", "to_block": "b" },
            { "from_block": "b", "to_block": "c" },
            { "from_block": "c", "to_block": "dst" }
        ]
    }"#;
    let mut loaded = spec::from_json(&wrap(scope)).unwrap();
    assert!(loaded.is_live("gain"));
    assert!(!loaded.is_live("fixed"));
    loaded.set_variable("gain", 3.0_f32).unwrap();
    assert_eq!(loaded.variable("gain"), Some(Value::F32(3.0)));
    // A variable that isn't live can't be changed.
    let err = loaded.set_variable("fixed", 5.0_f32).unwrap_err();
    assert_eq!(err, ControlError::UnknownVariable("fixed".into()));
    loaded.run();
    let dst = loaded.get::<VectorSink<f32>>("dst").unwrap();
    assert_eq!(dst.data(), &[9.0]);
}

#[test]
fn a_live_variable_can_only_drive_live_params() {
    let scope = r#"{
        "id": "global",
        "variables": [{ "id": "n", "type": "i32", "value": "4", "live": true }],
        "blocks": [{ "id": "tone", "type": "signal_source", "params": {
            "frequency_hz": 1.0, "sample_rate_hz": 10.0, "amplitude": 1.0, "num_samples": "$n"
        } }]
    }"#;
    let err = spec::from_json(&wrap(scope)).unwrap_err();
    assert!(
        matches!(err, LoadError::LiveParam { ref param, .. } if param == "num_samples"),
        "{err}"
    );
    assert!(
        err.to_string().contains("can't follow live variable"),
        "{err}"
    );
}

#[test]
fn live_variables_inside_scope_instances_are_separate() {
    let scope = r#"{
        "id": "global",
        "scopes": [{
            "id": "amp",
            "variables": [{ "id": "factor", "type": "f32", "value": "2.0", "live": true }],
            "blocks": [
                { "id": "in", "type": "entry" },
                { "id": "gain", "type": "scale", "params": { "gain": "$factor" } },
                { "id": "out", "type": "exit" }
            ],
            "connections": [
                { "from_block": "in", "to_block": "gain" },
                { "from_block": "gain", "to_block": "out" }
            ]
        }],
        "blocks": [
            { "id": "src", "type": "vector_source_f32", "params": { "items_f32": [1.0] } },
            { "id": "one", "type": "scope_ref", "params": { "scope": "amp" } },
            { "id": "two", "type": "scope_ref", "params": { "scope": "amp" } },
            { "id": "dst", "type": "vector_sink_f32" }
        ],
        "connections": [
            { "from_block": "src", "to_block": "one" },
            { "from_block": "one", "to_block": "two" },
            { "from_block": "two", "to_block": "dst" }
        ]
    }"#;
    let mut loaded = spec::from_json(&wrap(scope)).unwrap();
    loaded.set_variable("two.factor", 10.0_f32).unwrap();
    loaded.run();
    assert_eq!(
        loaded.get::<VectorSink<f32>>("dst").unwrap().data(),
        &[20.0]
    );
    assert_eq!(loaded.variable("one.factor"), Some(Value::F32(2.0)));
}

/// A tone through a threshold; `extra` adds blocks and message wiring.
fn alert_spec(extra_vars: &str, extra_blocks: &str, gain: &str) -> String {
    wrap(&format!(
        r#"{{
        "id": "global",
        "variables": [{extra_vars}],
        "blocks": [
            {{ "id": "tone", "type": "signal_source", "params": {{
                "frequency_hz": 5.0, "sample_rate_hz": 100.0, "amplitude": 1.0, "num_samples": 10
            }} }},
            {{ "id": "watch", "type": "threshold", "params": {{ "threshold": 0.9 }} }},
            {{ "id": "gain", "type": "scale", "params": {{ "gain": {gain} }} }},
            {{ "id": "dst", "type": "vector_sink_f32" }},
            {extra_blocks}
        ],
        "connections": [
            {{ "from_block": "tone", "to_block": "watch" }},
            {{ "from_block": "watch", "to_block": "gain" }},
            {{ "from_block": "gain", "to_block": "dst" }}
        ],
        "message_connections": [{{ "from_block": "watch", "to_block": "set" }}]
    }}"#
    ))
}

/// The flowgraph with `messages` on the data plane, so messages are
/// delivered in the same rounds as data and a change lands on an exact
/// sample (see `aether::plane`).
fn in_rounds(mut loaded: spec::LoadedFlowgraph) -> spec::LoadedFlowgraph {
    loaded
        .flowgraph
        .override_channel(
            aether::channel::MESSAGES,
            aether::channel::Override::new().plane(aether::plane::DATA),
        )
        .unwrap();
    loaded
}

/// The tone crosses 0.9 at sample 4; from the next round on the gain is 0.
fn assert_muted_after_the_alert(loaded: &spec::LoadedFlowgraph) {
    let out = loaded.get::<VectorSink<f32>>("dst").unwrap().data();
    assert_eq!(out.len(), 10);
    assert!(out[1..5].iter().all(|&x| x > 0.0), "{out:?}");
    assert!(out[5..].iter().all(|&x| x == 0.0), "{out:?}");
}

#[test]
fn param_setter_turns_messages_into_param_changes() {
    let text = alert_spec(
        "",
        r#"{ "id": "set", "type": "param_setter", "params": { "block": "gain", "param": "gain", "value": "0" } }"#,
        "1.0",
    );
    let mut loaded = in_rounds(spec::from_json(&text).unwrap());
    loaded.run();
    assert_muted_after_the_alert(&loaded);
    assert!(loaded.flowgraph.take_control_errors().is_empty());
    let report = loaded
        .flowgraph
        .block(loaded.block_id("set").unwrap())
        .report();
    assert!(report.unwrap().summary.ends_with("last 0"));
}

#[test]
fn variable_setter_turns_messages_into_variable_changes() {
    let text = alert_spec(
        r#"{ "id": "volume", "type": "f32", "value": "1.0", "live": true }"#,
        r#"{ "id": "set", "type": "variable_setter", "params": { "variable": "volume", "value": "0" } }"#,
        r#""$volume""#,
    );
    let mut loaded = in_rounds(spec::from_json(&text).unwrap());
    loaded.run();
    assert_muted_after_the_alert(&loaded);
    assert_eq!(loaded.variable("volume"), Some(Value::F32(0.0)));
}

#[test]
fn variable_setter_needs_a_visible_live_variable() {
    let text = alert_spec(
        r#"{ "id": "volume", "type": "f32", "value": "1.0" }"#,
        r#"{ "id": "set", "type": "variable_setter", "params": { "variable": "volume" } }"#,
        "1.0",
    );
    let err = spec::from_json(&text).unwrap_err();
    assert!(
        err.to_string().contains("no live variable 'volume'"),
        "{err}"
    );
}

#[test]
fn a_failed_setter_change_is_kept_as_a_control_error() {
    let text = alert_spec(
        "",
        r#"{ "id": "set", "type": "param_setter", "params": { "block": "gain", "param": "gain" } }"#,
        "1.0",
    );
    // Without a fixed value, the alert text itself is the new gain, which
    // isn't a number.
    let mut loaded = spec::from_json(&text).unwrap();
    loaded.run();
    let errors = loaded.flowgraph.take_control_errors();
    assert!(!errors.is_empty());
    assert!(
        matches!(errors[0], ControlError::InvalidValue { .. }),
        "{errors:?}"
    );
}

#[test]
fn setter_changes_a_param_named_block_colon_param() {
    let text = alert_spec(
        "",
        r#"{ "id": "set", "type": "setter", "params": { "target": "gain:gain", "value": "0" } }"#,
        "1.0",
    );
    let mut loaded = in_rounds(spec::from_json(&text).unwrap());
    loaded.run();
    assert_muted_after_the_alert(&loaded);
    assert_eq!(loaded.value("gain:gain"), Ok(Some(Value::F32(0.0))));
}

#[test]
fn setter_changes_a_live_variable_named_on_its_own() {
    let text = alert_spec(
        r#"{ "id": "volume", "type": "f32", "value": "1.0", "live": true }"#,
        r#"{ "id": "set", "type": "setter", "params": { "target": "volume", "value": "0" } }"#,
        r#""$volume""#,
    );
    let mut loaded = in_rounds(spec::from_json(&text).unwrap());
    loaded.run();
    assert_muted_after_the_alert(&loaded);
    assert_eq!(loaded.value("volume"), Ok(Some(Value::F32(0.0))));
}

#[test]
fn setter_targets_are_checked_at_load_time() {
    for (target, expected) in [
        ("gain:", "a param is written block:param"),
        ("volume", "no live variable 'volume'"),
    ] {
        let text = alert_spec(
            "",
            &format!(
                r#"{{ "id": "set", "type": "setter", "params": {{ "target": "{target}" }} }}"#
            ),
            "1.0",
        );
        let err = spec::from_json(&text).unwrap_err();
        assert!(err.to_string().contains(expected), "{target}: {err}");
    }
}

#[test]
fn set_and_value_take_either_kind_of_target() {
    let text = alert_spec(
        r#"{ "id": "volume", "type": "f32", "value": "1.0", "live": true },
           { "id": "fixed", "type": "i32", "value": "7" }"#,
        r#"{ "id": "set", "type": "setter", "params": { "target": "watch:threshold" } }"#,
        r#""$volume""#,
    );
    let mut loaded = spec::from_json(&text).unwrap();
    let handle = loaded.handle();
    handle.set("volume", 2).unwrap();
    assert_eq!(handle.value("volume"), Ok(Some(Value::F32(2.0))));
    loaded.set("watch:threshold", 0.5_f32).unwrap();
    assert_eq!(loaded.value("watch:threshold"), Ok(Some(Value::F32(0.5))));
    // A param that follows a variable is still refused.
    let err = loaded.set("gain:gain", 3).unwrap_err();
    assert!(
        matches!(
            err,
            ControlError::NotPermitted {
                follows: Some(_),
                ..
            }
        ),
        "{err}"
    );
    // A spec variable that isn't live can be read, but not set.
    assert_eq!(loaded.value("fixed"), Ok(Some(Value::I32(7))));
    assert!(matches!(
        loaded.set("fixed", 1),
        Err(ControlError::UnknownVariable(_))
    ));
    assert!(matches!(
        handle.value("nope"),
        Err(ControlError::UnknownVariable(_))
    ));
    assert!(matches!(
        handle.set(":gain", 1),
        Err(ControlError::InvalidTarget(_))
    ));
    // Targets can name blocks by id too.
    let id = loaded.block_id("watch").unwrap();
    handle
        .set(aether::control::Target::param(id, "threshold"), 0.25_f32)
        .unwrap();
}

#[test]
fn select_passes_the_active_input_and_drops_the_rest() {
    let mut fg = Flowgraph::new();
    let a = fg.add(VectorSource::new("a", vec![1.0_f32, 2.0]));
    let b = fg.add(VectorSource::new("b", vec![10.0_f32, 20.0]));
    let sel = fg.add(Select::<f32>::new("sel", 2, 0));
    let dst = fg.add(VectorSink::<f32>::new("dst"));
    fg.connect(a, 0, sel, 0).unwrap();
    fg.connect(b, 0, sel, 1).unwrap();
    fg.connect(sel, 0, dst, 0).unwrap();
    fg.set_param(sel, "active", 1).unwrap();
    let err = fg.set_param(sel, "active", 2).unwrap_err();
    assert!(err.to_string().contains("only 2 ports"), "{err}");
    fg.run();
    assert_eq!(data(&fg, dst), [10.0, 20.0]);
    assert_eq!(fg.get::<Select<f32>>(sel).unwrap().active(), 1);
}

#[test]
fn select_finishes_when_its_connected_inputs_do() {
    let mut fg = Flowgraph::new();
    let a = fg.add(VectorSource::new("a", vec![1.0_f32]));
    let sel = fg.add(Select::<f32>::new("sel", 2, 0));
    let dst = fg.add(VectorSink::<f32>::new("dst"));
    fg.connect(a, 0, sel, 0).unwrap();
    fg.connect(sel, 0, dst, 0).unwrap();
    fg.run();
    assert_eq!(data(&fg, dst), [1.0]);
    assert!(fg.block(dst).input(0).is_closed());
}

#[test]
fn select_switches_while_running() {
    let mut fg = Flowgraph::new();
    let counter = Counter::new(&fg, Some(4.0), |n, handle| {
        if n == 2.0 {
            handle.set_param("sel", "active", 1).unwrap();
        }
    });
    let src = fg.add(counter);
    let tens = fg.add(Scale::new("tens", 10.0));
    let sel = fg.add(Select::<f32>::new("sel", 2, 0));
    let dst = fg.add(VectorSink::<f32>::new("dst"));
    fg.connect(src, 0, sel, 0).unwrap();
    fg.connect(src, 0, tens, 0).unwrap();
    fg.connect(tens, 0, sel, 1).unwrap();
    fg.connect(sel, 0, dst, 0).unwrap();
    fg.run();
    assert_eq!(data(&fg, dst), [1.0, 2.0, 30.0, 40.0]);
}

#[test]
fn route_sends_to_the_active_output() {
    let mut fg = Flowgraph::new();
    let src = fg.add(VectorSource::new("src", vec![1_i32, 2]));
    let route = fg.add(Route::<i32>::new("route", 2, 1));
    let a = fg.add(VectorSink::<i32>::new("a"));
    let b = fg.add(VectorSink::<i32>::new("b"));
    fg.connect(src, 0, route, 0).unwrap();
    fg.connect(route, 0, a, 0).unwrap();
    fg.connect(route, 1, b, 0).unwrap();
    fg.run();
    assert!(fg.get::<VectorSink<i32>>(a).unwrap().data().is_empty());
    assert_eq!(fg.get::<VectorSink<i32>>(b).unwrap().data(), &[1, 2]);
    assert!(fg.block(a).input(0).is_closed());
}

#[test]
fn select_follows_a_live_spec_variable() {
    let scope = r#"{
        "id": "global",
        "variables": [{ "id": "source", "type": "i32", "value": "0", "live": true }],
        "blocks": [
            { "id": "a", "type": "vector_source_i32", "params": { "items_i32": [1] } },
            { "id": "b", "type": "vector_source_i32", "params": { "items_i32": [2] } },
            { "id": "pick", "type": "select_i32", "params": { "active": "$source" } },
            { "id": "dst", "type": "vector_sink_i32" }
        ],
        "connections": [
            { "from_block": "a", "to_block": "pick" },
            { "from_block": "b", "to_block": "pick", "to_port": 1 },
            { "from_block": "pick", "to_block": "dst" }
        ]
    }"#;
    let mut loaded = spec::from_json(&wrap(scope)).unwrap();
    loaded.set_variable("source", 1).unwrap();
    let err = loaded.set_variable("source", 5).unwrap_err();
    assert!(
        err.to_string().contains("more than the maximum, 1"),
        "{err}"
    );
    loaded.run();
    assert_eq!(loaded.get::<VectorSink<i32>>("dst").unwrap().data(), &[2]);
}

#[test]
fn select_rejects_a_starting_port_that_does_not_exist() {
    let scope = r#"{
        "id": "global",
        "blocks": [{ "id": "pick", "type": "select_f32", "params": { "active": 2 } }]
    }"#;
    let err = spec::from_json(&wrap(scope)).unwrap_err();
    assert!(
        err.to_string().contains("more than the maximum, 1"),
        "{err}"
    );
}

#[test]
fn a_variable_only_code_may_set_refuses_setters() {
    let text = alert_spec(
        r#"{ "id": "volume", "type": "f32", "value": "1.0", "live": true, "writers": ["external"] }"#,
        r#"{ "id": "set", "type": "setter", "params": { "target": "volume", "value": "0" } }"#,
        r#""$volume""#,
    );
    let err = spec::from_json(&text).unwrap_err();
    assert!(
        err.to_string()
            .contains("can't be set by blocks in the flowgraph (graph); its writers are: external"),
        "{err}"
    );
}

#[test]
fn a_variable_only_the_graph_may_set_refuses_code() {
    let text = alert_spec(
        r#"{ "id": "volume", "type": "f32", "value": "1.0", "live": true, "writers": ["graph"] }"#,
        r#"{ "id": "set", "type": "setter", "params": { "target": "volume", "value": "0" } }"#,
        r#""$volume""#,
    );
    let mut loaded = in_rounds(spec::from_json(&text).unwrap());
    let err = loaded.set("volume", 2).unwrap_err();
    assert_eq!(
        err,
        ControlError::NotPermitted {
            target: "volume".into(),
            writer: Writer::External,
            allowed: Writers::GRAPH,
            follows: None,
        }
    );
    assert_eq!(
        err.to_string(),
        "'volume' can't be set by external; its writers are: graph"
    );
    assert!(loaded.handle().set("volume", 2).is_err());
    loaded.run();
    assert_muted_after_the_alert(&loaded);
    assert!(loaded.flowgraph.take_control_errors().is_empty());
}

/// A spec with just these variables.
fn variables_spec(variables: &str) -> String {
    format!(
        r#"{{ "version": "{}", "name": "t", "scope": {{ "id": "global", "variables": [{variables}] }} }}"#,
        spec::LIBRARY_VERSION
    )
}

#[test]
fn variable_writers_are_checked_when_loading() {
    for (variable, message) in [
        (
            r#"{ "id": "v", "type": "f32", "value": "1", "writers": ["external"] }"#,
            "only a live variable has writers",
        ),
        (
            r#"{ "id": "v", "type": "f32", "value": "1", "live": true, "writers": ["owner"] }"#,
            "a variable has no owner",
        ),
        (
            r#"{ "id": "v", "type": "f32", "value": "1", "live": true, "writers": ["code"] }"#,
            "unknown writer 'code'",
        ),
    ] {
        let err = spec::from_json(&variables_spec(variable)).unwrap_err();
        assert!(
            matches!(err, LoadError::InvalidVariableWriters { .. }),
            "{err}"
        );
        assert!(err.to_string().contains(message), "{err}");
    }
}

#[test]
fn variable_limits_are_checked_when_loading_and_when_set() {
    let spec_with = variables_spec;
    let err = spec::from_json(&spec_with(
        r#"{ "id": "v", "type": "f32", "value": "2", "at_most": 1 }"#,
    ))
    .unwrap_err();
    assert!(
        err.to_string().contains("2 is more than the maximum, 1"),
        "{err}"
    );
    let err = spec::from_json(&spec_with(
        r#"{ "id": "mode", "type": "string", "value": "fast", "one_of": ["slow", "steady"] }"#,
    ))
    .unwrap_err();
    assert!(
        err.to_string().contains("not one of: slow, steady"),
        "{err}"
    );

    let mut loaded = spec::from_json(&spec_with(
        r#"{ "id": "v", "type": "f32", "value": "0.5", "live": true, "doc": "A level.", "at_least": 0, "at_most": 1 }"#,
    ))
    .unwrap();
    let err = loaded.set("v", 1.5_f32).unwrap_err();
    assert!(
        matches!(&err, ControlError::VariableType { message, .. } if message.contains("maximum")),
        "{err}"
    );
    loaded.set("v", 1).unwrap();
    assert_eq!(loaded.value("v"), Ok(Some(Value::F32(1.0))));
    // A value given when loading is checked too.
    let options = spec::LoadOptions::new().variable("v", "-1");
    let parsed = spec::parse(
        &spec_with(r#"{ "id": "v", "type": "f32", "value": "0.5", "at_least": 0 }"#),
        spec::SpecFormat::Json,
    )
    .unwrap();
    let err = spec::build_with(parsed, &options).unwrap_err();
    assert!(err.to_string().contains("less than the minimum"), "{err}");
}

#[test]
fn a_shared_variable_can_be_read_from_another_thread() {
    let text = alert_spec(
        r#"{ "id": "volume", "type": "f32", "value": "1.0", "live": true, "access": "atomic" }"#,
        r#"{ "id": "set", "type": "setter", "params": { "target": "volume", "value": "0" } }"#,
        r#""$volume""#,
    );
    let mut loaded = in_rounds(spec::from_json(&text).unwrap());
    let volume = loaded.shared::<f32>("volume").unwrap();
    assert_eq!(volume.get(), 1.0);
    loaded.handle().set("volume", 0.5_f32).unwrap();
    // Visible at once, before the follower is updated between rounds.
    let reader = volume.clone();
    assert_eq!(
        std::thread::spawn(move || reader.get()).join().unwrap(),
        0.5
    );
    // The setter in the graph writes through, too.
    loaded.run();
    assert_muted_after_the_alert(&loaded);
    assert_eq!(volume.get(), 0.0);
}

#[test]
fn shared_variables_take_safe_or_atomic_access() {
    let loaded = spec::from_json(&variables_spec(
        r#"{ "id": "name", "type": "string", "value": "a", "live": true, "access": "safe" },
           { "id": "count", "type": "usize", "value": "3", "live": true, "access": "unsafe" },
           { "id": "plain", "type": "f32", "value": "1", "live": true },
           { "id": "fixed", "type": "f32", "value": "1", "access": "atomic" }"#,
    ))
    .unwrap();
    assert_eq!(loaded.shared::<String>("name").unwrap().get(), "a");
    // "unsafe" is the older name for "atomic".
    assert_eq!(loaded.shared::<usize>("count").unwrap().get(), 3);
    assert_eq!(
        loaded.shared::<f32>("plain").unwrap_err(),
        ControlError::NotShared("plain".into())
    );
    assert!(matches!(
        loaded.shared::<i32>("count").unwrap_err(),
        ControlError::VariableType { .. }
    ));
    // A variable that isn't live has nothing to share.
    assert!(matches!(
        loaded.shared::<f32>("fixed").unwrap_err(),
        ControlError::UnknownVariable(_)
    ));

    let err = spec::from_json(&variables_spec(
        r#"{ "id": "name", "type": "string", "value": "a", "live": true, "access": "atomic" }"#,
    ))
    .unwrap_err();
    assert!(
        matches!(&err, LoadError::InvalidVariableAccess { .. })
            && err.to_string().contains("a string has no atomic form"),
        "{err}"
    );
}
