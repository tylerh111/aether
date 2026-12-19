//! [`Ports`]: what a Python block's `work` and `handle_messages` receive.

use aether::message::{MessageInbox, MessageOutbox};
use aether::{InputPort, OutputPort};
use pyo3::exceptions::PyIndexError;
use pyo3::prelude::*;
use pyo3::types::PyList;

use crate::types::{self, PortType};

/// The data and message ports of one Python block.
///
/// Every method takes a port index that defaults to 0, so a block with
/// one input and one output rarely needs to pass one.
#[pyclass(unsendable, module = "aether")]
pub struct Ports {
    pub inputs: Vec<(InputPort, PortType)>,
    pub outputs: Vec<(OutputPort, PortType)>,
    pub inboxes: Vec<(MessageInbox, PortType)>,
    pub outboxes: Vec<(MessageOutbox, PortType)>,
}

fn get<'a, T>(list: &'a [T], idx: usize, what: &str) -> PyResult<&'a T> {
    list.get(idx).ok_or_else(|| {
        PyIndexError::new_err(format!(
            "no {what} {idx} (this block has {} {what}s)",
            list.len()
        ))
    })
}

#[pymethods]
impl Ports {
    /// How many data inputs the block has.
    #[getter]
    fn num_inputs(&self) -> usize {
        self.inputs.len()
    }

    /// How many data outputs the block has.
    #[getter]
    fn num_outputs(&self) -> usize {
        self.outputs.len()
    }

    /// How many message inputs the block has.
    #[getter]
    fn num_message_inputs(&self) -> usize {
        self.inboxes.len()
    }

    /// How many message outputs the block has.
    #[getter]
    fn num_message_outputs(&self) -> usize {
        self.outboxes.len()
    }

    /// Removes and returns the oldest item on input `port`, or `None` if
    /// it is empty.
    #[pyo3(signature = (port = 0))]
    fn pop(&self, py: Python<'_>, port: usize) -> PyResult<Option<Py<PyAny>>> {
        let (input, ty) = get(&self.inputs, port, "input")?;
        types::pop(py, input, *ty)
    }

    /// Removes and returns every item waiting on input `port`, oldest
    /// first.
    #[pyo3(signature = (port = 0))]
    fn pop_all<'py>(&self, py: Python<'py>, port: usize) -> PyResult<Bound<'py, PyList>> {
        let (input, ty) = get(&self.inputs, port, "input")?;
        let list = PyList::empty(py);
        while let Some(item) = types::pop(py, input, *ty)? {
            list.append(item)?;
        }
        Ok(list)
    }

    /// How many items are waiting on input `port`.
    #[pyo3(signature = (port = 0))]
    fn input_len(&self, port: usize) -> PyResult<usize> {
        Ok(get(&self.inputs, port, "input")?.0.len())
    }

    /// Whether every output feeding input `port` has closed, so no more
    /// items will arrive once the waiting ones are popped. An input that
    /// was never connected is never closed.
    #[pyo3(signature = (port = 0))]
    fn is_closed(&self, port: usize) -> PyResult<bool> {
        Ok(get(&self.inputs, port, "input")?.0.is_closed())
    }

    /// Whether every input is closed and empty: the usual test for a
    /// transform or sink being finished. True for a block with no inputs.
    fn inputs_done(&self) -> bool {
        self.inputs
            .iter()
            .all(|(port, _)| port.is_closed() && port.is_empty())
    }

    /// Sends `value` to every input connected to output `port`. The
    /// value must match the port's type.
    #[pyo3(signature = (value, port = 0))]
    fn push(&self, value: &Bound<'_, PyAny>, port: usize) -> PyResult<()> {
        let (output, ty) = get(&self.outputs, port, "output")?;
        types::push(output, *ty, value)
    }

    /// Pushes every value of an iterable to output `port`, in order.
    #[pyo3(signature = (values, port = 0))]
    fn push_all(&self, values: &Bound<'_, PyAny>, port: usize) -> PyResult<usize> {
        let (output, ty) = get(&self.outputs, port, "output")?;
        let mut n = 0;
        for value in values.try_iter()? {
            types::push(output, *ty, &value?)?;
            n += 1;
        }
        Ok(n)
    }

    /// Closes output `port`, or every output if `port` is `None`, telling
    /// downstream blocks that no more items will come.
    #[pyo3(signature = (port = None))]
    fn close(&self, port: Option<usize>) -> PyResult<()> {
        match port {
            Some(p) => get(&self.outputs, p, "output")?.0.close(),
            None => self.outputs.iter().for_each(|(o, _)| o.close()),
        }
        Ok(())
    }

    /// Removes and returns the oldest message on message input `port`,
    /// or `None` if there is none.
    #[pyo3(signature = (port = 0))]
    fn recv(&self, py: Python<'_>, port: usize) -> PyResult<Option<Py<PyAny>>> {
        let (inbox, ty) = get(&self.inboxes, port, "message input")?;
        types::recv(py, inbox, *ty)
    }

    /// Removes and returns every message waiting on message input
    /// `port`, oldest first.
    #[pyo3(signature = (port = 0))]
    fn recv_all<'py>(&self, py: Python<'py>, port: usize) -> PyResult<Bound<'py, PyList>> {
        let (inbox, ty) = get(&self.inboxes, port, "message input")?;
        let list = PyList::empty(py);
        while let Some(m) = types::recv(py, inbox, *ty)? {
            list.append(m)?;
        }
        Ok(list)
    }

    /// Sends `message` to every inbox connected to message output `port`.
    #[pyo3(signature = (message, port = 0))]
    fn send(&self, message: &Bound<'_, PyAny>, port: usize) -> PyResult<()> {
        let (outbox, ty) = get(&self.outboxes, port, "message output")?;
        types::send(outbox, *ty, message)
    }

    fn __repr__(&self) -> String {
        format!(
            "<aether.Ports inputs={} outputs={} message_inputs={} message_outputs={}>",
            self.inputs.len(),
            self.outputs.len(),
            self.inboxes.len(),
            self.outboxes.len()
        )
    }
}
