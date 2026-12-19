//! Generates a few samples, writes them to examples/data/samples.csv via
//! [`CsvFileSink`] (a standard, single-column CSV -- openable directly
//! in a spreadsheet or `pandas.read_csv`), then reads it back via
//! [`CsvFileSource`] to confirm the round trip.
//!
//! ```text
//! cargo run --example csv_file_example
//! ```

use aether::Flowgraph;
use aether::blocks::{CsvFileSink, CsvFileSource, VectorSink, VectorSource};

fn main() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/data/samples.csv");

    let mut fg = Flowgraph::new();
    let source = fg.add(VectorSource::new("src", vec![1.0f32, 2.0, 3.0, 4.0]));
    let sink = fg.add(CsvFileSink::<f32>::new("csv_out", path).unwrap());
    fg.connect(source, 0, sink, 0).unwrap();
    fg.run();

    println!("wrote {path}:");
    print!("{}", std::fs::read_to_string(path).unwrap());

    let mut fg = Flowgraph::new();
    let source = fg.add(CsvFileSource::<f32>::new("csv_in", path).unwrap());
    let sink = fg.add(VectorSink::<f32>::new("collector"));
    fg.connect(source, 0, sink, 0).unwrap();
    fg.run();

    let data = fg.get::<VectorSink<f32>>(sink).unwrap().data();
    println!("read back: {data:?}");
}
