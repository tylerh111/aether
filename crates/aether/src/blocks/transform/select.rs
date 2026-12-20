use std::any::Any;

use crate::block::{Block, WorkStatus};
use crate::control::ParamError;
use crate::port::{InputPort, OutputPort};
use crate::variable::Value;

fn port_index(value: &Value, count: usize) -> Result<usize, ParamError> {
    let index = value.to_usize()?;
    if index >= count {
        return Err(ParamError::Invalid(format!(
            "there are only {count} ports (0 to {})",
            count - 1
        )));
    }
    Ok(index)
}

/// Passes one of several inputs through to its output: whichever
/// `active` names. Items arriving on the other inputs are dropped, so a
/// source that isn't selected doesn't pile up.
///
/// `active` is a live param, so the choice can change while the
/// flowgraph runs (see [`crate::control`]). The block finishes once every
/// connected input has closed; inputs that aren't connected are ignored.
pub struct Select<T: Clone + Send + 'static> {
    name: String,
    active: usize,
    inputs: Vec<InputPort>,
    output: OutputPort,
    _marker: std::marker::PhantomData<fn() -> T>,
}

impl<T: Clone + Send + 'static> Select<T> {
    /// A select over `inputs` inputs (at least one) that starts on input
    /// `active`.
    pub fn new(name: impl Into<String>, inputs: usize, active: usize) -> Self {
        assert!(inputs > 0, "Select needs at least one input");
        assert!(active < inputs, "Select's active input must exist");
        Self {
            name: name.into(),
            active,
            inputs: (0..inputs).map(|_| InputPort::new::<T>()).collect(),
            output: OutputPort::new::<T>(),
            _marker: std::marker::PhantomData,
        }
    }

    /// The input currently passed through.
    pub fn active(&self) -> usize {
        self.active
    }
}

impl<T: Clone + Send + 'static> Block for Select<T> {
    fn name(&self) -> &str {
        &self.name
    }

    fn num_inputs(&self) -> usize {
        self.inputs.len()
    }

    fn num_outputs(&self) -> usize {
        1
    }

    fn input(&self, idx: usize) -> &InputPort {
        &self.inputs[idx]
    }

    fn output(&self, idx: usize) -> &OutputPort {
        assert_eq!(idx, 0, "{}: only has output port 0", self.name);
        &self.output
    }

    fn work(&mut self) -> WorkStatus {
        let mut moved = false;
        for (i, input) in self.inputs.iter().enumerate() {
            while let Some(item) = input.pop::<T>() {
                if i == self.active {
                    self.output.push(item);
                }
                moved = true;
            }
        }
        let finished = self
            .inputs
            .iter()
            .filter(|input| input.is_connected())
            .all(InputPort::is_closed);
        if finished {
            self.output.close();
            WorkStatus::Done
        } else if moved {
            WorkStatus::Ok
        } else {
            WorkStatus::Idle
        }
    }

    fn set_param(&mut self, name: &str, value: &Value) -> Result<(), ParamError> {
        match name {
            "active" => self.active = port_index(value, self.inputs.len())?,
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

/// Sends its input to one of several outputs: whichever `active` names.
/// The other outputs get nothing.
///
/// `active` is a live param, so the choice can change while the
/// flowgraph runs (see [`crate::control`]). When the input closes, every
/// output closes.
pub struct Route<T: Clone + Send + 'static> {
    name: String,
    active: usize,
    input: InputPort,
    outputs: Vec<OutputPort>,
    _marker: std::marker::PhantomData<fn() -> T>,
}

impl<T: Clone + Send + 'static> Route<T> {
    /// A route to `outputs` outputs (at least one) that starts on output
    /// `active`.
    pub fn new(name: impl Into<String>, outputs: usize, active: usize) -> Self {
        assert!(outputs > 0, "Route needs at least one output");
        assert!(active < outputs, "Route's active output must exist");
        Self {
            name: name.into(),
            active,
            input: InputPort::new::<T>(),
            outputs: (0..outputs).map(|_| OutputPort::new::<T>()).collect(),
            _marker: std::marker::PhantomData,
        }
    }

    /// The output currently fed.
    pub fn active(&self) -> usize {
        self.active
    }
}

impl<T: Clone + Send + 'static> Block for Route<T> {
    fn name(&self) -> &str {
        &self.name
    }

    fn num_inputs(&self) -> usize {
        1
    }

    fn num_outputs(&self) -> usize {
        self.outputs.len()
    }

    fn input(&self, idx: usize) -> &InputPort {
        assert_eq!(idx, 0, "{}: only has input port 0", self.name);
        &self.input
    }

    fn output(&self, idx: usize) -> &OutputPort {
        &self.outputs[idx]
    }

    fn work(&mut self) -> WorkStatus {
        let mut moved = false;
        while let Some(item) = self.input.pop::<T>() {
            self.outputs[self.active].push(item);
            moved = true;
        }
        if self.input.is_closed() {
            self.outputs.iter().for_each(OutputPort::close);
            WorkStatus::Done
        } else if moved {
            WorkStatus::Ok
        } else {
            WorkStatus::Idle
        }
    }

    fn set_param(&mut self, name: &str, value: &Value) -> Result<(), ParamError> {
        match name {
            "active" => self.active = port_index(value, self.outputs.len())?,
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
