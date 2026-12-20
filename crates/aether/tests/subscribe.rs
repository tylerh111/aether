//! Hooks subscribed to live params and variables: when they run, what
//! they hear, and how their own changes are applied.

use std::sync::{Arc, Mutex};
use std::thread;

use aether::blocks::{VectorSink, VectorSource};
use aether::control::{Change, ControlError, HOOK_DEPTH, Target};
use aether::spec::{self, Params};
use aether::variable::Value;
use aether::{BlockId, Flowgraph};

/// `src -> amp -> dst`, with `amp` a catalog `scale` block.
fn pipeline(items: Vec<f32>) -> (Flowgraph, BlockId) {
    let mut fg = Flowgraph::new();
    let src = fg.add(VectorSource::new("src", items));
    let amp = fg
        .add_kind("scale", "amp", &Params::new().with("gain", "1"), None)
        .unwrap();
    let dst = fg.add(VectorSink::<f32>::new("dst"));
    fg.connect(src, 0, amp, 0).unwrap();
    fg.connect(amp, 0, dst, 0).unwrap();
    (fg, dst)
}

/// A hook that records what it hears, and the log it writes to.
#[allow(clippy::type_complexity)]
fn recorder() -> (
    Arc<Mutex<Vec<Change>>>,
    impl FnMut(&Change, &aether::control::Handle) -> Result<(), ControlError> + Send + 'static,
) {
    let log = Arc::new(Mutex::new(Vec::new()));
    let writer = log.clone();
    (log, move |change: &Change, _: &aether::control::Handle| {
        writer.lock().unwrap().push(change.clone());
        Ok(())
    })
}

#[test]
fn a_hook_hears_each_change_once_it_is_applied() {
    let (mut fg, _) = pipeline(vec![1.0, 2.0]);
    let handle = fg.handle();
    let (log, hook) = recorder();
    handle.subscribe("amp:gain", hook).unwrap();

    handle.set("amp:gain", 2).unwrap();
    handle.set("amp:gain", 3).unwrap();
    // Queued, so not heard yet.
    assert!(log.lock().unwrap().is_empty());
    fg.run();
    let heard = log.lock().unwrap().clone();
    assert_eq!(
        heard,
        [
            Change {
                target: Target::param("amp", "gain"),
                value: Value::F32(2.0),
            },
            Change {
                target: Target::param("amp", "gain"),
                value: Value::F32(3.0),
            },
        ]
    );
    assert_eq!(heard[0].target.to_string(), "amp:gain");

    // A change made directly runs its hooks before the call returns.
    fg.set("amp:gain", 4).unwrap();
    assert_eq!(log.lock().unwrap().len(), 3);
}

#[test]
fn hooks_run_on_the_thread_that_runs_the_flowgraph() {
    let (mut fg, _) = pipeline(vec![1.0]);
    let handle = fg.handle();
    let ran_on = Arc::new(Mutex::new(None));
    let seen = ran_on.clone();
    handle
        .subscribe("amp:gain", move |_, _| {
            *seen.lock().unwrap() = Some(thread::current().id());
            Ok(())
        })
        .unwrap();
    // Set from another thread...
    let other = handle.clone();
    thread::spawn(move || other.set("amp:gain", 2).unwrap())
        .join()
        .unwrap();
    // ...heard on this one.
    fg.run();
    assert_eq!(*ran_on.lock().unwrap(), Some(thread::current().id()));
}

#[test]
fn a_hooks_changes_are_applied_in_the_same_step() {
    let (mut fg, dst) = pipeline(vec![1.0, 2.0]);
    fg.add_variable("volume", 1.0_f32).unwrap();
    let handle = fg.handle();
    // Whenever the volume changes, the gain follows at twice the value.
    handle
        .subscribe("volume", |change, ctl| {
            let gain = change.value.to_f32().unwrap() * 2.0;
            ctl.set("amp:gain", gain)
        })
        .unwrap();
    let (log, hook) = recorder();
    handle.subscribe("amp:gain", hook).unwrap();

    handle.set("volume", 5).unwrap();
    fg.run();
    // The gain changed before the first round's work, so every sample
    // saw it, and its own hook ran too.
    assert_eq!(
        fg.get::<VectorSink<f32>>(dst).unwrap().data(),
        &[10.0, 20.0]
    );
    assert_eq!(log.lock().unwrap().len(), 1);
    assert!(fg.take_control_errors().is_empty());
}

#[test]
fn a_cycle_of_hooks_stops_after_the_depth_limit() {
    let (mut fg, _) = pipeline(vec![1.0]);
    let handle = fg.handle();
    let calls = Arc::new(Mutex::new(0));
    let count = calls.clone();
    handle
        .subscribe("amp:gain", move |change, ctl| {
            *count.lock().unwrap() += 1;
            ctl.set("amp:gain", change.value.to_f32().unwrap() + 1.0)
        })
        .unwrap();
    handle.set("amp:gain", 1).unwrap();
    fg.run();
    assert_eq!(*calls.lock().unwrap(), HOOK_DEPTH);
    let errors = fg.take_control_errors();
    assert_eq!(errors, [ControlError::HookLoop]);
    assert!(errors[0].to_string().contains("8 rounds in a row"));
}

#[test]
fn a_failing_hook_is_reported() {
    let (mut fg, _) = pipeline(vec![1.0]);
    let handle = fg.handle();
    handle
        .subscribe("amp:gain", |_, ctl| ctl.set("amp:nope", 1))
        .unwrap();
    fg.set("amp:gain", 2).unwrap();
    let errors = fg.take_control_errors();
    assert_eq!(errors.len(), 1);
    assert!(
        matches!(&errors[0], ControlError::HookFailed { target, message }
            if target == "amp:gain" && message.contains("no param 'nope'")),
        "{errors:?}"
    );
}

#[test]
fn unsubscribing_stops_a_hook() {
    let (mut fg, _) = pipeline(vec![1.0]);
    let handle = fg.handle();
    let (log, hook) = recorder();
    let id = handle.subscribe("amp:gain", hook).unwrap();
    fg.set("amp:gain", 2).unwrap();
    assert!(handle.unsubscribe(id));
    assert!(!handle.unsubscribe(id));
    fg.set("amp:gain", 3).unwrap();
    assert_eq!(log.lock().unwrap().len(), 1);
}

#[test]
fn only_live_values_can_be_subscribed_to() {
    let (fg, _) = pipeline(vec![1.0]);
    let handle = fg.handle();
    let hook = |_: &Change, _: &aether::control::Handle| Ok(());
    assert!(matches!(
        handle.subscribe("volume", hook),
        Err(ControlError::UnknownVariable(_))
    ));
    assert!(matches!(
        handle.subscribe("amp:volume", hook),
        Err(ControlError::NotTunable { .. })
    ));
    assert!(matches!(
        handle.subscribe("nope:gain", hook),
        Err(ControlError::UnknownBlock(_))
    ));
    // A block that declares nothing may take any param.
    handle.subscribe("dst:anything", hook).unwrap();
}

/// The example from the design: a setter mutes the volume on the first
/// peak, and code hears it through the gain that follows the volume.
#[test]
fn a_follower_hears_changes_made_by_the_graph() {
    let text = format!(
        r#"{{ "version": "{}", "name": "radio", "scope": {{ "id": "global",
        "variables": [{{ "id": "volume", "type": "f32", "value": "0.5", "live": true }}],
        "blocks": [
            {{ "id": "tone", "type": "signal_source",
               "params": {{ "frequency_hz": 5.0, "sample_rate_hz": 100.0, "amplitude": 1.0, "num_samples": 40 }} }},
            {{ "id": "amp", "type": "scale", "params": {{ "gain": "$volume" }} }},
            {{ "id": "watch", "type": "threshold", "params": {{ "threshold": 0.4 }} }},
            {{ "id": "out", "type": "vector_sink_f32" }},
            {{ "id": "mute", "type": "setter", "params": {{ "target": "volume", "value": "0" }} }}
        ],
        "connections": [
            {{ "from_block": "tone", "to_block": "amp" }},
            {{ "from_block": "amp", "to_block": "watch" }},
            {{ "from_block": "watch", "to_block": "out" }}
        ],
        "message_connections": [{{ "from_block": "watch", "to_block": "mute" }}]
    }} }}"#,
        spec::LIBRARY_VERSION
    );
    let mut radio = spec::from_json(&text).unwrap();
    // Deliver messages in the same rounds as data, so the first alert
    // mutes the tone before the next peak (see `aether::plane`).
    radio
        .flowgraph
        .override_channel(
            aether::channel::MESSAGES,
            aether::channel::Override::new().plane(aether::plane::DATA),
        )
        .unwrap();
    let (log, hook) = recorder();
    radio.handle().subscribe("amp:gain", hook).unwrap();
    radio.run();
    let heard = log.lock().unwrap().clone();
    assert_eq!(heard.len(), 1, "{heard:?}");
    assert_eq!(heard[0].value, Value::F32(0.0));
    assert!(radio.flowgraph.take_control_errors().is_empty());
}
