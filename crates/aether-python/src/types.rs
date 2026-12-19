//! Port item types as Python sees them, and conversion between Python
//! objects and port items.

use aether::dynamic::{self, Item, ItemType};
use aether::message::{MessageInbox, MessageOutbox};
use aether::{InputPort, OutputPort};
use pyo3::IntoPyObjectExt;
use pyo3::exceptions::{PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyByteArray, PyBytes};

/// The item type of one port of a Python block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortType {
    /// A type shared with Rust blocks (`f32`, `string`, …).
    Item(ItemType),
    /// Any Python object. Only connects to other `object` ports.
    Object,
}

/// Every type name a Python block can declare, in display order.
pub fn type_names() -> Vec<&'static str> {
    ItemType::ALL
        .iter()
        .map(ItemType::name)
        .chain(["object"])
        .collect()
}

/// A Python object carried on an `object` port.
pub struct PyItem(pub Py<PyAny>);

impl Clone for PyItem {
    fn clone(&self) -> Self {
        Python::attach(|py| PyItem(self.0.clone_ref(py)))
    }
}

impl PortType {
    pub fn parse(name: &str) -> PyResult<Self> {
        if name == "object" {
            return Ok(PortType::Object);
        }
        name.parse::<ItemType>()
            .map(PortType::Item)
            .map_err(|e| PyValueError::new_err(format!("{e}, or object")))
    }

    pub fn input_port(self) -> InputPort {
        match self {
            PortType::Item(t) => t.input_port(),
            PortType::Object => InputPort::new::<PyItem>(),
        }
    }

    pub fn output_port(self) -> OutputPort {
        match self {
            PortType::Item(t) => t.output_port(),
            PortType::Object => OutputPort::new::<PyItem>(),
        }
    }

    pub fn inbox(self, capacity: Option<usize>) -> MessageInbox {
        match self {
            PortType::Item(t) => t.message_inbox(capacity),
            PortType::Object => MessageInbox::with_capacity::<PyItem>(capacity),
        }
    }

    pub fn outbox(self) -> MessageOutbox {
        match self {
            PortType::Item(t) => t.message_outbox(),
            PortType::Object => MessageOutbox::new::<PyItem>(),
        }
    }
}

/// Converts a Python value to an item of type `ty`.
pub fn to_item(ty: ItemType, value: &Bound<'_, PyAny>) -> PyResult<Item> {
    let wrong = |e: PyErr| {
        let found = value
            .get_type()
            .name()
            .map(|n| n.to_string())
            .unwrap_or_else(|_| "?".into());
        let err =
            PyTypeError::new_err(format!("a {} port can't carry a Python {found}", ty.name()));
        err.set_cause(value.py(), Some(e));
        err
    };
    Ok(match ty {
        ItemType::F32 => Item::F32(value.extract().map_err(wrong)?),
        ItemType::I32 => Item::I32(value.extract().map_err(wrong)?),
        ItemType::F64 => Item::F64(value.extract().map_err(wrong)?),
        ItemType::Bool => Item::Bool(value.extract().map_err(wrong)?),
        ItemType::String => Item::String(value.extract().map_err(wrong)?),
        ItemType::Bytes => {
            if let Ok(b) = value.cast::<PyBytes>() {
                Item::Bytes(b.as_bytes().to_vec())
            } else if let Ok(b) = value.cast::<PyByteArray>() {
                Item::Bytes(b.to_vec())
            } else {
                return Err(wrong(PyTypeError::new_err("expected bytes or bytearray")));
            }
        }
    })
}

/// Converts an item to the matching Python value.
pub fn from_item(py: Python<'_>, item: Item) -> PyResult<Py<PyAny>> {
    match item {
        Item::F32(v) => f64::from(v).into_py_any(py),
        Item::I32(v) => v.into_py_any(py),
        Item::F64(v) => v.into_py_any(py),
        Item::Bool(v) => v.into_py_any(py),
        Item::String(v) => v.into_py_any(py),
        Item::Bytes(v) => Ok(PyBytes::new(py, &v).into_any().unbind()),
    }
}

pub fn pop(py: Python<'_>, port: &InputPort, ty: PortType) -> PyResult<Option<Py<PyAny>>> {
    match ty {
        PortType::Object => Ok(port.pop::<PyItem>().map(|i| i.0)),
        PortType::Item(_) => dynamic::pop(port).map(|i| from_item(py, i)).transpose(),
    }
}

pub fn push(port: &OutputPort, ty: PortType, value: &Bound<'_, PyAny>) -> PyResult<()> {
    match ty {
        PortType::Object => {
            port.push(PyItem(value.clone().unbind()));
            Ok(())
        }
        PortType::Item(t) => {
            dynamic::push(port, to_item(t, value)?).map_err(|e| PyTypeError::new_err(e.to_string()))
        }
    }
}

pub fn recv(py: Python<'_>, inbox: &MessageInbox, ty: PortType) -> PyResult<Option<Py<PyAny>>> {
    match ty {
        PortType::Object => Ok(inbox.try_recv::<PyItem>().map(|i| i.0)),
        PortType::Item(_) => dynamic::recv(inbox).map(|i| from_item(py, i)).transpose(),
    }
}

pub fn send(outbox: &MessageOutbox, ty: PortType, value: &Bound<'_, PyAny>) -> PyResult<()> {
    match ty {
        PortType::Object => {
            outbox.send(PyItem(value.clone().unbind()));
            Ok(())
        }
        PortType::Item(t) => dynamic::send(outbox, to_item(t, value)?)
            .map_err(|e| PyTypeError::new_err(e.to_string())),
    }
}
