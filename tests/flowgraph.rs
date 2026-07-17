//! Integration tests for [`aether::Flowgraph`]: wiring, scheduling, and
//! fan-out, exercised entirely through the public API.

use aether::Flowgraph;
use aether::blocks::{Add, Map, VectorSink, VectorSource};

#[test]
fn connect_rejects_type_mismatch() {
    let mut fg = Flowgraph::new();
    let source = fg.add(VectorSource::new("ints", vec![1i32, 2, 3]));
    let sink = fg.add(VectorSink::<f32>::new("floats"));

    let err = fg.connect(source, 0, sink, 0).unwrap_err();
    assert!(err.to_string().contains("type mismatch"));
}

#[test]
fn run_terminates_on_unconnected_input_instead_of_hanging() {
    // `sink` is added but never connected to anything: its input port
    // will never close. `run()` must still return instead of looping
    // forever.
    let mut fg = Flowgraph::new();
    let _source = fg.add(VectorSource::new("ints", vec![1i32, 2, 3]));
    let sink = fg.add(VectorSink::<i32>::new("orphan"));

    fg.run();

    assert!(fg.get::<VectorSink<i32>>(sink).unwrap().data().is_empty());
}

#[test]
fn get_recovers_concrete_block_after_run() {
    let mut fg = Flowgraph::new();
    let source = fg.add(VectorSource::new("ints", vec![1i32, 2, 3]));
    let doubled = fg.add(Map::new("double", |x: i32| x * 2));
    let sink = fg.add(VectorSink::<i32>::new("collector"));

    fg.connect(source, 0, doubled, 0).unwrap();
    fg.connect(doubled, 0, sink, 0).unwrap();
    fg.run();

    assert_eq!(fg.get::<VectorSink<i32>>(sink).unwrap().data(), &[2, 4, 6]);
    assert!(fg.get::<VectorSource<i32>>(sink).is_none());
}

#[test]
fn fresh_flowgraph_runs_and_returns_immediately() {
    Flowgraph::new().run();
}

#[test]
fn output_fans_out_to_multiple_inputs() {
    let mut fg = Flowgraph::new();
    let source = fg.add(VectorSource::new("ints", vec![1i32, 2, 3]));
    let a = fg.add(VectorSink::<i32>::new("a"));
    let b = fg.add(VectorSink::<i32>::new("b"));

    // Same output, two destinations: both should see every item.
    fg.connect(source, 0, a, 0).unwrap();
    fg.connect(source, 0, b, 0).unwrap();
    fg.run();

    assert_eq!(fg.get::<VectorSink<i32>>(a).unwrap().data(), &[1, 2, 3]);
    assert_eq!(fg.get::<VectorSink<i32>>(b).unwrap().data(), &[1, 2, 3]);

    // `Add` has two independent input ports, wired from two sources.
    let mut fg = Flowgraph::new();
    let x = fg.add(VectorSource::new("x", vec![1.0f32, 2.0, 3.0]));
    let y = fg.add(VectorSource::new("y", vec![10.0f32, 20.0, 30.0]));
    let add = fg.add(Add::new("add"));
    let sink = fg.add(VectorSink::<f32>::new("sum"));

    fg.connect(x, 0, add, 0).unwrap();
    fg.connect(y, 0, add, 1).unwrap();
    fg.connect(add, 0, sink, 0).unwrap();
    fg.run();

    assert_eq!(
        fg.get::<VectorSink<f32>>(sink).unwrap().data(),
        &[11.0, 22.0, 33.0]
    );
}
