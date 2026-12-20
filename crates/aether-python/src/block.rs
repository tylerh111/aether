//! [`PyBlock`]: runs a Python object as an Aether block.

use std::any::Any;
use std::sync::{Arc, Mutex};

use aether::control::ParamError;
use aether::indirect::{Emitter, Listener};
use aether::variable::Value;
use aether::{Block, BlockReport, InputPort, OutputPort, WorkStatus};
use pyo3::exceptions::{PyLookupError, PyTypeError};
use pyo3::prelude::*;
use pyo3::types::PyString;

use crate::flowgraph::{Report, Status, value_to_python};
use crate::ports::Ports;
use crate::types::{PortType, PyItem};

/// The first exception a Python block raised, kept until
/// `Flowgraph.run` re-raises it.
pub type ErrorSlot = Arc<Mutex<Option<PyErr>>>;

pub struct PyBlock {
    name: String,
    object: Py<PyAny>,
    ports: Py<Ports>,
    // Clones of the ports inside `ports`. They share their queues, so
    // `Flowgraph::connect` on these wires up what Python sees.
    inputs: Vec<InputPort>,
    outputs: Vec<OutputPort>,
    inboxes: Vec<Listener>,
    inbox_types: Vec<PortType>,
    outboxes: Vec<Emitter>,
    has_handle_messages: bool,
    has_report: bool,
    has_set_param: bool,
    error: ErrorSlot,
    failed: bool,
}

fn type_list(object: &Bound<'_, PyAny>, attr: &str) -> PyResult<Vec<PortType>> {
    let Some(value) = object.getattr_opt(attr)? else {
        return Ok(Vec::new());
    };
    if value.is_none() {
        return Ok(Vec::new());
    }
    if value.is_instance_of::<PyString>() {
        return Err(PyTypeError::new_err(format!(
            "'{attr}' must be a list of type names, not a single string"
        )));
    }
    value
        .try_iter()?
        .map(|t| PortType::parse(&t?.extract::<String>()?))
        .collect()
}

impl PyBlock {
    /// Wraps `object`, reading its port declarations (`inputs`,
    /// `outputs`, `message_inputs`, `message_outputs`, each a list of
    /// type names).
    pub fn new(
        name: String,
        object: &Bound<'_, PyAny>,
        message_capacity: Option<usize>,
        error: ErrorSlot,
    ) -> PyResult<Self> {
        let py = object.py();
        if !object.hasattr("work")? {
            return Err(PyTypeError::new_err(
                "a Python block needs a work(ports) method",
            ));
        }
        let inputs: Vec<_> = type_list(object, "inputs")?
            .into_iter()
            .map(|t| (t.input_port(), t))
            .collect();
        let outputs: Vec<_> = type_list(object, "outputs")?
            .into_iter()
            .map(|t| (t.output_port(), t))
            .collect();
        let inboxes: Vec<_> = type_list(object, "message_inputs")?
            .into_iter()
            .map(|t| (t.inbox(message_capacity), t))
            .collect();
        let outboxes: Vec<_> = type_list(object, "message_outputs")?
            .into_iter()
            .map(|t| (t.outbox(), t))
            .collect();
        let block = Self {
            name,
            object: object.clone().unbind(),
            inputs: inputs.iter().map(|(p, _)| p.clone()).collect(),
            outputs: outputs.iter().map(|(p, _)| p.clone()).collect(),
            inboxes: inboxes.iter().map(|(p, _)| p.clone()).collect(),
            inbox_types: inboxes.iter().map(|(_, t)| *t).collect(),
            outboxes: outboxes.iter().map(|(p, _)| p.clone()).collect(),
            ports: Py::new(
                py,
                Ports {
                    inputs,
                    outputs,
                    inboxes,
                    outboxes,
                },
            )?,
            has_handle_messages: object.hasattr("handle_messages")?,
            has_report: object.hasattr("report")?,
            has_set_param: object.hasattr("set_param")?,
            error,
            failed: false,
        };
        Ok(block)
    }

    /// Records the first error, stops the block, and closes its outputs
    /// so downstream blocks still finish.
    fn fail(&mut self, py: Python<'_>, err: PyErr, method: &str) {
        let note = format!("raised in {method}() of block '{}'", self.name);
        let _ = err.value(py).call_method1("add_note", (note,));
        self.error
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_or_insert(err);
        self.failed = true;
        self.outputs.iter().for_each(OutputPort::close);
    }

    fn drain_inboxes(&self) {
        // A block that can't read its messages must still consume them,
        // or the scheduler would see pending messages forever.
        for (inbox, ty) in self.inboxes.iter().zip(&self.inbox_types) {
            while !inbox.is_empty() {
                match ty {
                    PortType::Object => drop(inbox.try_recv::<PyItem>()),
                    PortType::Item(_) => drop(aether::dynamic::recv(inbox)),
                }
            }
        }
    }
}

impl Block for PyBlock {
    fn name(&self) -> &str {
        &self.name
    }

    fn num_inputs(&self) -> usize {
        self.inputs.len()
    }

    fn num_outputs(&self) -> usize {
        self.outputs.len()
    }

    fn input(&self, idx: usize) -> &InputPort {
        &self.inputs[idx]
    }

    fn output(&self, idx: usize) -> &OutputPort {
        &self.outputs[idx]
    }

    fn num_listeners(&self) -> usize {
        self.inboxes.len()
    }

    fn num_emitters(&self) -> usize {
        self.outboxes.len()
    }

    fn listener(&self, idx: usize) -> &Listener {
        &self.inboxes[idx]
    }

    fn emitter(&self, idx: usize) -> &Emitter {
        &self.outboxes[idx]
    }

    fn work(&mut self) -> WorkStatus {
        if self.failed {
            return WorkStatus::Done;
        }
        Python::attach(|py| {
            let result = self
                .object
                .bind(py)
                .call_method1("work", (self.ports.bind(py),))
                .and_then(|r| {
                    r.cast::<Status>().map(|s| *s.borrow()).map_err(|_| {
                        PyTypeError::new_err(format!(
                            "work() must return an aether.WorkStatus, not {}",
                            r.repr().map(|s| s.to_string()).unwrap_or_default()
                        ))
                    })
                });
            match result {
                Ok(status) => status.into(),
                Err(err) => {
                    self.fail(py, err, "work");
                    WorkStatus::Done
                }
            }
        })
    }

    fn handle_messages(&mut self) {
        if self.failed || !self.has_handle_messages {
            self.drain_inboxes();
            return;
        }
        Python::attach(|py| {
            let result = self
                .object
                .bind(py)
                .call_method1("handle_messages", (self.ports.bind(py),));
            if let Err(err) = result {
                self.fail(py, err, "handle_messages");
                self.drain_inboxes();
            }
        });
    }

    fn report(&self) -> Option<BlockReport> {
        if !self.has_report {
            return None;
        }
        Python::attach(|py| {
            let result = self
                .object
                .bind(py)
                .call_method0("report")
                .and_then(|r| Report::from_python(&r));
            match result {
                Ok(report) => report.map(Into::into),
                Err(err) => {
                    self.error
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .get_or_insert(err);
                    None
                }
            }
        })
    }

    fn set_param(&mut self, name: &str, value: &Value) -> Result<(), ParamError> {
        if !self.has_set_param {
            return Err(ParamError::Unknown);
        }
        Python::attach(|py| {
            let value =
                value_to_python(py, value).map_err(|e| ParamError::Invalid(e.to_string()))?;
            match self
                .object
                .bind(py)
                .call_method1("set_param", (name, value))
            {
                Ok(_) => Ok(()),
                // A LookupError (KeyError, IndexError) means "no such
                // param"; anything else means the value was refused.
                Err(e) if e.is_instance_of::<PyLookupError>(py) => Err(ParamError::Unknown),
                Err(e) => Err(ParamError::Invalid(
                    e.value(py)
                        .str()
                        .map(|s| s.to_string())
                        .unwrap_or_else(|_| e.to_string()),
                )),
            }
        })
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}
