use std::any::Any;
use std::f32::consts::TAU;

use crate::block::{Block, WorkStatus};
use crate::control::ParamError;
use crate::port::{InputPort, OutputPort};
use crate::variable::Value;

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
    /// The phase at `phase_start`, so that a frequency change carries on
    /// from the current phase instead of jumping.
    phase_offset: f32,
    phase_start: u64,
    output: OutputPort,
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
            phase_offset: 0.0,
            phase_start: 0,
            output: OutputPort::new::<f32>(),
        }
    }
}

impl SignalSource {
    /// The phase of the next sample.
    fn phase(&self) -> f32 {
        let t = (self.sample_index - self.phase_start) as f32 / self.sample_rate_hz;
        self.phase_offset + TAU * self.frequency_hz * t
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

    fn input(&self, idx: usize) -> &InputPort {
        panic!(
            "{}: no input port {idx} (source blocks have none)",
            self.name
        )
    }

    fn output(&self, idx: usize) -> &OutputPort {
        assert_eq!(idx, 0, "{}: only has output port 0", self.name);
        &self.output
    }

    fn work(&mut self) -> WorkStatus {
        if self.remaining == 0 {
            self.output.close();
            return WorkStatus::Done;
        }
        let sample = self.amplitude * self.phase().sin();
        self.output.push(sample);
        self.sample_index += 1;
        self.remaining -= 1;
        WorkStatus::Ok
    }

    fn set_param(&mut self, name: &str, value: &Value) -> Result<(), ParamError> {
        match name {
            "frequency_hz" => {
                let frequency = value.to_f32()?;
                self.phase_offset = self.phase() % TAU;
                self.phase_start = self.sample_index;
                self.frequency_hz = frequency;
            }
            "amplitude" => self.amplitude = value.to_f32()?,
            _ => return Err(ParamError::Unknown),
        }
        Ok(())
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}
