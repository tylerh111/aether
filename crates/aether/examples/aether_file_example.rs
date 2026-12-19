//! Generates a few samples, writes them to examples/data/samples.dat
//! via [`AetherFileSink`] (aether's own self-describing format -- a
//! small header records the item type), reads them back via
//! [`AetherFileSource`] to confirm the round trip, and shows that
//! reading the file back as the wrong type is rejected instead of
//! silently misreading it.
//!
//! ```text
//! cargo run --example aether_file_example
//! ```

use aether::Flowgraph;
use aether::blocks::{AetherFileSink, AetherFileSource, VectorSink, VectorSource};

fn main() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/data/samples.dat");

    let mut fg = Flowgraph::new();
    let source = fg.add(VectorSource::new("src", vec![10.0f32, 20.0, 30.0]));
    let sink = fg.add(AetherFileSink::<f32>::new("aether_out", path).unwrap());
    fg.connect(source, 0, sink, 0).unwrap();
    fg.run();

    let mut fg = Flowgraph::new();
    let source = fg.add(AetherFileSource::<f32>::new("aether_in", path).unwrap());
    let sink = fg.add(VectorSink::<f32>::new("collector"));
    fg.connect(source, 0, sink, 0).unwrap();
    fg.run();
    println!(
        "read back: {:?}",
        fg.get::<VectorSink<f32>>(sink).unwrap().data()
    );

    match AetherFileSource::<i32>::new("wrong_type", path) {
        Ok(_) => println!("unexpected: reading as i32 should have failed"),
        Err(e) => println!("reading as i32 correctly fails: {e}"),
    }
}
