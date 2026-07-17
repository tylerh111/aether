//! A minimal source -> transform -> sink pipeline over plain integers.

use aether::Flowgraph;
use aether::blocks::{Map, PrintSink, VectorSource};

fn main() {
    let mut fg = Flowgraph::new();

    let source = fg.add(VectorSource::new("numbers", vec![1, 2, 3, 4, 5]));
    let doubled = fg.add(Map::new("double", |x: i32| x * 2));
    let sink = fg.add(PrintSink::<i32>::new("printer"));

    fg.connect(source, 0, doubled, 0).unwrap();
    fg.connect(doubled, 0, sink, 0).unwrap();

    fg.run();
}
