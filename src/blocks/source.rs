//! Source blocks: no inputs, one or more outputs.

use std::any::Any;
use std::f32::consts::TAU;

use crate::block::{Block, WorkStatus};
use crate::port::Port;

/// Replays a fixed, in-memory sequence of items, one item per
/// [`Block::work`] call, closing its output once exhausted.
///
/// Mirrors GNU Radio's `blocks.vector_source`.
pub struct VectorSource<T: 'static> {
    name: String,
    items: std::vec::IntoIter<T>,
    output: Port,
}

impl<T: 'static> VectorSource<T> {
    /// Creates a source that will emit `items` in order, one per call to
    /// [`Block::work`].
    pub fn new(name: impl Into<String>, items: Vec<T>) -> Self {
        Self {
            name: name.into(),
            items: items.into_iter(),
            output: Port::new::<T>(),
        }
    }
}

impl<T: 'static> Block for VectorSource<T> {
    fn name(&self) -> &str {
        &self.name
    }

    fn num_inputs(&self) -> usize {
        0
    }

    fn num_outputs(&self) -> usize {
        1
    }

    fn input(&self, idx: usize) -> &Port {
        panic!(
            "{}: no input port {idx} (source blocks have none)",
            self.name
        )
    }

    fn output(&self, idx: usize) -> &Port {
        assert_eq!(idx, 0, "{}: only has output port 0", self.name);
        &self.output
    }

    fn set_input(&mut self, idx: usize, _port: Port) {
        panic!(
            "{}: no input port {idx} (source blocks have none)",
            self.name
        )
    }

    fn work(&mut self) -> WorkStatus {
        match self.items.next() {
            Some(item) => {
                self.output.push(item);
                WorkStatus::Ok
            }
            None => {
                self.output.close();
                WorkStatus::Done
            }
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

/// Generates `num_samples` of a sine wave, one sample per [`Block::work`]
/// call.
///
/// Mirrors GNU Radio's `analog.sig_source_f`.
pub struct SignalSource {
    name: String,
    frequency_hz: f32,
    sample_rate_hz: f32,
    amplitude: f32,
    remaining: usize,
    sample_index: u64,
    output: Port,
}

impl SignalSource {
    /// Creates a source that will emit `num_samples` samples of a sine
    /// wave with the given `frequency_hz`, `sample_rate_hz`, and peak
    /// `amplitude`.
    pub fn new(
        name: impl Into<String>,
        frequency_hz: f32,
        sample_rate_hz: f32,
        amplitude: f32,
        num_samples: usize,
    ) -> Self {
        Self {
            name: name.into(),
            frequency_hz,
            sample_rate_hz,
            amplitude,
            remaining: num_samples,
            sample_index: 0,
            output: Port::new::<f32>(),
        }
    }
}

impl Block for SignalSource {
    fn name(&self) -> &str {
        &self.name
    }

    fn num_inputs(&self) -> usize {
        0
    }

    fn num_outputs(&self) -> usize {
        1
    }

    fn input(&self, idx: usize) -> &Port {
        panic!(
            "{}: no input port {idx} (source blocks have none)",
            self.name
        )
    }

    fn output(&self, idx: usize) -> &Port {
        assert_eq!(idx, 0, "{}: only has output port 0", self.name);
        &self.output
    }

    fn set_input(&mut self, idx: usize, _port: Port) {
        panic!(
            "{}: no input port {idx} (source blocks have none)",
            self.name
        )
    }

    fn work(&mut self) -> WorkStatus {
        if self.remaining == 0 {
            self.output.close();
            return WorkStatus::Done;
        }
        let t = self.sample_index as f32 / self.sample_rate_hz;
        let sample = self.amplitude * (TAU * self.frequency_hz * t).sin();
        self.output.push(sample);
        self.sample_index += 1;
        self.remaining -= 1;
        WorkStatus::Ok
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}
