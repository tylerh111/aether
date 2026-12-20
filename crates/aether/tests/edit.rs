//! Changing a flowgraph's shape: adding, removing and replacing blocks,
//! connecting and disconnecting, before and while it runs.

use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use aether::Flowgraph;
use aether::blocks::{Scale, Threshold, VectorSink, VectorSource};
use aether::control::ControlError;
use aether::flowgraph::{Connection, ConnectionKind, EditError};
use aether::spec::{self, Params};

fn data(fg: &Flowgraph, id: aether::BlockId) -> Vec<f32> {
    fg.get::<VectorSink<f32>>(id).unwrap().data().to_vec()
}

/// src -> amp -> dst, with amp's gain 1.
fn chain(items: Vec<f32>) -> (Flowgraph, [aether::BlockId; 3]) {
    let mut fg = Flowgraph::new();
    let src = fg.add(VectorSource::new("src", items));
    let amp = fg
        .add_kind("scale", "amp", &Params::new().with("gain", "1"), None)
        .unwrap();
    let dst = fg.add(VectorSink::<f32>::new("dst"));
    fg.connect(src, 0, amp, 0).unwrap();
    fg.connect(amp, 0, dst, 0).unwrap();
    (fg, [src, amp, dst])
}

#[test]
fn connections_are_listed_and_can_be_undone() {
    let (mut fg, [src, amp, dst]) = chain(vec![1.0]);
    let data_link = |src, dst| Connection {
        kind: ConnectionKind::Direct,
        src,
        src_port: 0,
        dst,
        dst_port: 0,
    };
    assert_eq!(
        fg.connections(),
        &[data_link(src, amp), data_link(amp, dst)]
    );

    fg.disconnect(src, 0, amp, 0).unwrap();
    assert_eq!(fg.connections(), &[data_link(amp, dst)]);
    assert!(matches!(
        fg.disconnect(src, 0, amp, 0),
        Err(EditError::NotConnected(c)) if c == "src:0 -> amp:0"
    ));
    let err = fg.connect("amp", 0, "dst", 0).unwrap_err();
    assert!(err.to_string().contains("already connected"), "{err}");
    let err = fg.connect("amp", 3, "dst", 0).unwrap_err();
    assert_eq!(err.to_string(), "block 'amp' has no output 3");
    let err = fg.connect("nope", 0, "dst", 0).unwrap_err();
    assert_eq!(err.to_string(), "no block named 'nope'");
}

#[test]
fn a_disconnected_input_waits_instead_of_closing() {
    let (mut fg, [src, amp, dst]) = chain(vec![1.0, 2.0]);
    fg.disconnect(src, 0, amp, 0).unwrap();
    fg.run();
    // amp has no upstream, so it never closes and never finishes.
    assert!(!fg.is_done(amp));
    assert!(!fg.is_done(dst));
    assert!(data(&fg, dst).is_empty());

    // Give it an upstream again and it carries on.
    let more = fg.add(VectorSource::new("more", vec![5.0_f32]));
    fg.connect(more, 0, amp, 0).unwrap();
    fg.run();
    assert_eq!(data(&fg, dst), [5.0]);
    assert!(fg.is_done(dst));
}

#[test]
fn an_input_fed_by_two_outputs_closes_after_both() {
    let mut fg = Flowgraph::new();
    let a = fg.add(VectorSource::new("a", vec![1.0_f32]));
    let b = fg.add(VectorSource::new("b", vec![2.0_f32, 3.0]));
    let dst = fg.add(VectorSink::<f32>::new("dst"));
    fg.connect(a, 0, dst, 0).unwrap();
    fg.connect(b, 0, dst, 0).unwrap();
    fg.run();
    let mut got = data(&fg, dst);
    got.sort_by(f32::total_cmp);
    assert_eq!(got, [1.0, 2.0, 3.0]);
}

#[test]
fn removing_a_block_frees_its_name_but_never_its_id() {
    let (mut fg, [src, amp, dst]) = chain(vec![1.0]);
    let removed = fg.remove("amp").unwrap();
    assert_eq!(removed.name(), "amp");
    assert!(!fg.contains(amp));
    assert!(fg.get::<Scale>(amp).is_none());
    assert_eq!(fg.find("amp"), None);
    assert!(fg.connections().is_empty());
    assert_eq!(
        fg.named_blocks(),
        [("src".to_string(), src), ("dst".to_string(), dst)]
    );
    assert!(matches!(
        fg.set_param(amp, "gain", 2.0_f32),
        Err(ControlError::UnknownBlock(_))
    ));

    let again = fg
        .add_kind("scale", "amp", &Params::new().with("gain", "3"), None)
        .unwrap();
    assert_ne!(again, amp);
    fg.connect(src, 0, again, 0).unwrap();
    fg.connect(again, 0, dst, 0).unwrap();
    fg.run();
    assert_eq!(data(&fg, dst), [3.0]);
}

#[test]
fn a_finished_chain_starts_again_when_its_input_reopens() {
    let (mut fg, [src, amp, dst]) = chain(vec![1.0]);
    fg.run();
    assert!(fg.is_done(amp) && fg.is_done(dst));

    // Taking the finished source away reopens amp's input, so amp and
    // dst start again, and wait.
    fg.remove(src).unwrap();
    assert!(!fg.is_done(amp) && !fg.is_done(dst));

    let next = fg.add(VectorSource::new("next", vec![2.0_f32]));
    fg.connect(next, 0, amp, 0).unwrap();
    fg.run();
    assert_eq!(data(&fg, dst), [1.0, 2.0]);
    assert!(fg.is_done(dst));
}

#[test]
fn an_edit_applies_all_its_changes_or_none() {
    let (mut fg, [src, amp, dst]) = chain(vec![1.0]);
    let before = fg.connections().to_vec();

    let mut edit = fg.edit();
    let extra = edit
        .add_kind("scale", "extra", &Params::new().with("gain", "2"))
        .unwrap();
    edit.disconnect(amp, 0, dst, 0)
        .connect(amp, 0, extra, 0)
        // dst has one input: this one fails.
        .connect(extra, 0, dst, 5);
    let err = fg.apply(edit).unwrap_err();
    assert_eq!(
        err,
        EditError::NoPort {
            block: "dst".into(),
            port: "input 5".into()
        }
    );
    assert_eq!(fg.connections(), before);
    assert!(!fg.contains(extra));
    assert_eq!(
        fg.find("extra"),
        None,
        "the failed edit gives its name back"
    );

    // An edit dropped without being applied gives its names back too.
    let mut edit = fg.edit();
    edit.add_kind("scale", "extra", &Params::new()).unwrap();
    drop(edit);
    assert_eq!(fg.find("extra"), None);

    let mut edit = fg.edit();
    assert!(matches!(
        edit.add_kind("scale", "amp", &Params::new()),
        Err(EditError::DuplicateName(n)) if n == "amp"
    ));
    assert!(matches!(
        edit.add_kind("nope", "x", &Params::new()),
        Err(EditError::UnknownKind(_))
    ));
    drop(edit);

    fg.run();
    assert_eq!(data(&fg, dst), [1.0]);
    let _ = src;
}

#[test]
fn a_replacement_keeps_the_connections_and_waiting_items() {
    let (mut fg, [src, amp, dst]) = chain(vec![]);
    // Two items wait in amp's input.
    fg.block(src).output(0).push(1.0_f32);
    fg.block(src).output(0).push(2.0_f32);
    assert_eq!(fg.block(amp).input(0).len(), 2);

    let old = fg.replace(amp, Scale::new("amp", 10.0)).unwrap();
    assert_eq!(old.input(0).len(), 0, "the items moved");
    assert_eq!(fg.block(amp).input(0).len(), 2);
    assert_eq!(fg.find("amp"), Some(amp));
    fg.run();
    assert_eq!(data(&fg, dst), [10.0, 20.0]);
}

#[test]
fn a_replacement_must_fit_the_connections() {
    let (mut fg, [_, amp, _]) = chain(vec![1.0]);
    let err = fg
        .replace(amp, VectorSink::<f32>::new("amp"))
        .map(drop)
        .unwrap_err();
    assert_eq!(
        err.to_string(),
        "can't replace block 'amp': amp:0 -> dst:0: block 'amp' has no output 0"
    );
    let err = fg.replace(amp, Threshold::new("amp", 0.5)).map(drop).err();
    // Threshold has an f32 input and output too, so it fits.
    assert_eq!(err, None);
    let err = fg
        .replace(amp, aether::blocks::Map::new("amp", |x: i32| x))
        .map(drop)
        .unwrap_err();
    assert!(err.to_string().contains("type mismatch"), "{err}");
}

#[test]
fn a_replacement_follows_the_same_variables() {
    let (mut fg, [_, amp, dst]) = chain(vec![1.0]);
    fg.add_variable("volume", 4.0_f32).unwrap();
    fg.bind_variable("volume", amp, "gain").unwrap();

    fg.replace_kind(amp, "scale", &Params::new().with("gain", "1"))
        .unwrap();
    assert_eq!(fg.param(amp, "gain").unwrap(), Some(4.0_f32.into()));
    fg.set_variable("volume", 5.0_f32).unwrap();
    fg.run();
    assert_eq!(data(&fg, dst), [5.0]);
}

#[test]
fn a_hook_replaces_a_source_that_ran_out() {
    let (mut fg, [_, _, dst]) = chain(vec![1.0]);
    let rounds = Arc::new(Mutex::new(0));
    let count = rounds.clone();
    fg.handle()
        .on_finished("src", move |finished, handle| {
            assert_eq!(finished.block, "src");
            let mut n = count.lock().unwrap();
            *n += 1;
            if *n < 3 {
                let next = *n as f32 + 1.0;
                handle.replace_kind(
                    "src",
                    "vector_source_f32",
                    &Params::new().with("items_f32", next.to_string()),
                )?;
            }
            Ok(())
        })
        .unwrap();
    fg.run();
    assert_eq!(data(&fg, dst), [1.0, 2.0, 3.0]);
    assert_eq!(*rounds.lock().unwrap(), 3);
}

#[test]
fn a_queued_edit_that_fails_is_reported() {
    let (mut fg, _) = chain(vec![1.0]);
    let handle = fg.handle();
    handle.connect("src", 0, "nope", 0);
    handle.remove("src");
    handle.remove("src");
    fg.run();
    assert_eq!(
        fg.take_control_errors(),
        [
            ControlError::Edit(EditError::UnknownBlock("nope".into())),
            ControlError::Edit(EditError::UnknownBlock("src".into())),
        ]
    );
}

#[test]
fn another_thread_reshapes_a_running_flowgraph() {
    let mut fg = Flowgraph::new();
    let dst = fg.add(VectorSink::<f32>::new("dst"));
    let handle = fg.handle();
    // Stop once the source the other thread adds has finished.
    let stopper = handle.clone();
    let worker = thread::spawn(move || {
        let mut edit = handle.edit();
        let src = edit
            .add_kind(
                "vector_source_f32",
                "src",
                &Params::new().with("items_f32", "1, 2"),
            )
            .unwrap();
        let amp = edit.add_with("amp", || Scale::new("amp", 3.0)).unwrap();
        edit.connect(src, 0, amp, 0).connect(amp, 0, "dst", 0);
        handle
            .on_finished(src, move |_, h| {
                h.stop();
                Ok(())
            })
            .unwrap();
        handle.apply(edit);
    });
    let started = Instant::now();
    fg.run_until_stopped();
    worker.join().unwrap();
    assert!(started.elapsed() < Duration::from_secs(5));
    let _ = stopper;
    assert_eq!(data(&fg, dst), [3.0, 6.0]);
}

#[test]
fn run_until_stopped_waits_for_a_stop() {
    let mut fg = Flowgraph::new();
    fg.add(VectorSink::<f32>::new("dst"));
    let handle = fg.handle();
    let stopper = thread::spawn(move || {
        thread::sleep(Duration::from_millis(30));
        handle.stop();
    });
    let started = Instant::now();
    fg.run_until_stopped();
    assert!(started.elapsed() >= Duration::from_millis(30));
    stopper.join().unwrap();
}

#[test]
fn message_connections_can_be_undone() {
    let mut fg = Flowgraph::new();
    let src = fg.add(VectorSource::new("src", vec![0.0_f32, 1.0]));
    let th = fg.add(Threshold::new("th", 0.5));
    let log = fg.add(aether::blocks::MessageLog::new("log"));
    fg.connect(src, 0, th, 0).unwrap();
    fg.connect_message(th, 0, log, 0).unwrap();
    assert_eq!(fg.connections().len(), 2);
    fg.disconnect_message(th, 0, log, 0).unwrap();
    assert_eq!(fg.connections().len(), 1);
    assert!(fg.disconnect_message(th, 0, log, 0).is_err());
}

#[test]
fn a_loaded_flowgraph_finds_blocks_added_later() {
    let mut loaded = spec::from_json(&format!(
        r#"{{ "version": "{}", "name": "chain", "scope": {{
            "id": "global",
            "blocks": [
                {{ "id": "src", "type": "vector_source_f32", "params": {{ "items_f32": "1, 2" }} }},
                {{ "id": "dst", "type": "vector_sink_f32" }}
            ],
            "connections": [ {{ "from_block": "src", "to_block": "dst" }} ]
        }} }}"#,
        spec::LIBRARY_VERSION
    ))
    .unwrap();
    let mut edit = loaded.edit();
    let amp = edit
        .add_kind("scale", "amp", &Params::new().with("gain", "2"))
        .unwrap();
    edit.disconnect("src", 0, "dst", 0)
        .connect("src", 0, amp, 0)
        .connect(amp, 0, "dst", 0);
    loaded.apply(edit).unwrap();
    assert_eq!(loaded.block_id("amp"), Some(amp));
    assert_eq!(
        loaded
            .blocks()
            .iter()
            .map(|(n, _)| n.as_str())
            .collect::<Vec<_>>(),
        ["src", "dst", "amp"]
    );
    loaded.run();
    assert_eq!(
        loaded.get::<VectorSink<f32>>("dst").unwrap().data(),
        &[2.0, 4.0]
    );
}
