//! Loads the same tone -> gain -> smooth -> capture pipeline as
//! `signal_pipeline.rs`, but from a JSON/TOML/XML spec file on disk
//! instead of being wired up in code.
//!
//! ```text
//! cargo run --example from_spec                                  # defaults to examples/specs/signal_pipeline.json
//! cargo run --example from_spec -- crates/aether/examples/specs/signal_pipeline.toml
//! cargo run --example from_spec -- crates/aether/examples/specs/signal_pipeline.xml
//! ```

use aether::blocks::VectorSink;

fn main() {
    let path = std::env::args().nth(1).unwrap_or_else(|| {
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/examples/specs/signal_pipeline.json"
        )
        .to_string()
    });

    let mut loaded = aether::spec::from_file(&path).unwrap_or_else(|e| {
        eprintln!("failed to load {path}: {e}");
        std::process::exit(1);
    });

    loaded.run();

    let captured = loaded.get::<VectorSink<f32>>("capture").unwrap().data();
    println!("loaded flowgraph from {path}");
    println!("captured {} samples:", captured.len());
    for (i, sample) in captured.iter().enumerate() {
        println!("  [{i:02}] {sample:+.4}");
    }
}
