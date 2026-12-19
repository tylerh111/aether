//! Loads `examples/specs/message_pipeline.json`: a tone generator
//! watched by a `threshold` block whose alert messages are wired (via
//! the spec's `message_connections`, separate from `connections`) to a
//! `message_log` sink, while the data itself keeps flowing unaffected
//! to a `vector_sink_f32`.
//!
//! ```text
//! cargo run --example message_pipeline_example
//! ```

use aether::blocks::VectorSink;

fn main() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/examples/specs/message_pipeline.json"
    );
    let mut loaded = aether::spec::from_file(path).unwrap_or_else(|e| {
        eprintln!("failed to load {path}: {e}");
        std::process::exit(1);
    });

    loaded.run();

    let captured = loaded.get::<VectorSink<f32>>("capture").unwrap().data();
    println!("(alert messages from `watch` were printed above by `log`)");
    println!(
        "captured {} samples unaffected by the alerts:",
        captured.len()
    );
    for (i, sample) in captured.iter().enumerate() {
        println!("  [{i:02}] {sample:+.4}");
    }
}
