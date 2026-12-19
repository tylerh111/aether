//! Reads raw binary f32 samples (the same encoding as
//! [`aether::io::binary`]) from the process's standard input via
//! [`StdinSource`] and prints each one. Pairs with `write_stdout`:
//!
//! ```text
//! cargo run --example write_stdout -q | cargo run --example read_stdin -q
//! ```

use aether::Flowgraph;
use aether::blocks::{PrintSink, StdinSource};

fn main() {
    let mut fg = Flowgraph::new();
    let source = fg.add(StdinSource::<f32>::new("stdin"));
    let sink = fg.add(PrintSink::<f32>::new("sample"));
    fg.connect(source, 0, sink, 0).unwrap();
    fg.run();
}
