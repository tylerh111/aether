//! Generates a small tone and writes it as raw binary (the same
//! encoding as [`aether::io::binary`]) to the process's standard output
//! via [`StdoutSink`]. Pairs with `read_stdin`:
//!
//! ```text
//! cargo run --example write_stdout -q | cargo run --example read_stdin -q
//! ```

use aether::Flowgraph;
use aether::blocks::{SignalSource, StdoutSink};

fn main() {
    let mut fg = Flowgraph::new();
    let source = fg.add(SignalSource::new("tone", 5.0, 100.0, 1.0, 10));
    let sink = fg.add(StdoutSink::<f32>::new("stdout"));
    fg.connect(source, 0, sink, 0).unwrap();
    fg.run();
}
