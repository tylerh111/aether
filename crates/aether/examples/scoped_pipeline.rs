//! Loads a spec that declares a reusable `double_it` scope (entry ->
//! scale -> exit) and instantiates it twice in series via `scope_ref`
//! blocks, the second instance overriding the scope's default gain.
//! Demonstrates that entry/exit are virtual (never show up as runtime
//! blocks) and that each instance's blocks/variables are still reachable
//! by dotted path.
//!
//! ```text
//! cargo run --example scoped_pipeline
//! ```

use aether::blocks::VectorSink;
use aether::variable::Value;

fn main() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/examples/specs/scoped_pipeline.json"
    );
    let mut loaded = aether::spec::from_file(path).unwrap_or_else(|e| {
        eprintln!("failed to load {path}: {e}");
        std::process::exit(1);
    });

    println!(
        "stage1.factor = {:?}, stage2.factor = {:?}",
        loaded.variable("stage1.factor").unwrap(),
        loaded.variable("stage2.factor").unwrap(),
    );
    assert!(matches!(loaded.variable("stage1.factor"), Some(Value::F32(f)) if *f == 2.0));
    assert!(matches!(loaded.variable("stage2.factor"), Some(Value::F32(f)) if *f == 10.0));

    // entry/exit are virtual: they never become real blocks.
    assert!(loaded.block_id("stage1.in").is_none());
    assert!(loaded.block_id("stage1.out").is_none());

    loaded.run();

    let data = loaded.get::<VectorSink<f32>>("dst").unwrap().data();
    println!("dst = {data:?}");
}
