//! A small DSP-flavored pipeline: generate a tone, scale it, smooth it
//! with a moving average, and capture the result.

use aether::Flowgraph;
use aether::blocks::{MovingAverage, Scale, SignalSource, VectorSink};

fn main() {
    let mut fg = Flowgraph::new();

    let source = fg.add(SignalSource::new("tone", 5.0, 100.0, 1.0, 20));
    let scaled = fg.add(Scale::new("gain", 0.5));
    let smoothed = fg.add(MovingAverage::new("smooth", 4));
    let sink = fg.add(VectorSink::<f32>::new("capture"));

    fg.connect(source, 0, scaled, 0).unwrap();
    fg.connect(scaled, 0, smoothed, 0).unwrap();
    fg.connect(smoothed, 0, sink, 0).unwrap();

    fg.run();

    let captured = fg.get::<VectorSink<f32>>(sink).unwrap().data();
    println!("captured {} samples:", captured.len());
    for (i, sample) in captured.iter().enumerate() {
        println!("  [{i:02}] {sample:+.4}");
    }
}
