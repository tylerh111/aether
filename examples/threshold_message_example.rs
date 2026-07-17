//! Wires a `Threshold` transform's message output straight to a
//! `MessageLog` sink, alongside its ordinary (unaffected) data
//! passthrough to a `VectorSink` -- messages and data are independent
//! channels, both driven by the same `Flowgraph::run`.
//!
//! ```text
//! cargo run --example threshold_message_example
//! ```

use aether::Flowgraph;
use aether::blocks::{MessageLog, Threshold, VectorSink, VectorSource};

fn main() {
    let mut fg = Flowgraph::new();

    let source = fg.add(VectorSource::new(
        "src",
        vec![0.1f32, 0.9, 0.4, 1.5, -2.0, 0.7],
    ));
    let watch = fg.add(Threshold::new("watch", 0.5));
    let capture = fg.add(VectorSink::<f32>::new("capture"));
    let log = fg.add(MessageLog::new("log"));

    fg.connect(source, 0, watch, 0).unwrap();
    fg.connect(watch, 0, capture, 0).unwrap();
    fg.connect_message(watch, 0, log, 0).unwrap();

    fg.run();

    let data = fg.get::<VectorSink<f32>>(capture).unwrap().data();
    println!("data passed through unchanged: {data:?}");
    println!("(alert messages for samples above 0.5 were printed above by `log`)");
}
