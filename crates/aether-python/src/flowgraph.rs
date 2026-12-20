//! The Python `Flowgraph`, `Report`, and `WorkStatus` classes.

use std::sync::{Arc, Mutex};

use aether::control::{
    Change, ControlError, Finished, LiveVariable, SubscriptionId, Target, Writer, Writers,
};
use aether::flowgraph::{BlockId, Connection, ConnectionKind, Edit};
use aether::spec::{self, LoadOptions, ParamValue, Params, SpecFormat};
use aether::variable::Value;
use aether::{BlockReport, WorkStatus};
use pyo3::IntoPyObjectExt;
use pyo3::exceptions::{PyKeyError, PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::PyInt;
use pyo3::types::{PyBool, PyDict, PyFloat, PyList, PyString, PyTuple};

use crate::AetherError;
use crate::block::{ErrorSlot, PyBlock};

/// What a block's `work()` returns.
#[pyclass(name = "WorkStatus", module = "aether", eq, eq_int, frozen)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Consumed or produced something, and may have more to do.
    #[pyo3(name = "OK")]
    Ok,
    /// Nothing to do right now (for example, an open but empty input).
    #[pyo3(name = "IDLE")]
    Idle,
    /// Finished for good. `work()` won't be called again.
    #[pyo3(name = "DONE")]
    Done,
}

impl From<Status> for WorkStatus {
    fn from(s: Status) -> Self {
        match s {
            Status::Ok => WorkStatus::Ok,
            Status::Idle => WorkStatus::Idle,
            Status::Done => WorkStatus::Done,
        }
    }
}

/// What a block says about itself after a run.
#[pyclass(module = "aether", get_all, set_all, eq, from_py_object)]
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    /// A short summary, such as "20 items".
    pub summary: String,
    /// Numbers worth plotting, oldest first. Often empty.
    pub series: Vec<f64>,
}

#[pymethods]
impl Report {
    #[new]
    #[pyo3(signature = (summary, series = Vec::new()))]
    fn new(summary: String, series: Vec<f64>) -> Self {
        Self { summary, series }
    }

    fn __repr__(&self) -> String {
        format!(
            "Report(summary={:?}, series=[{} values])",
            self.summary,
            self.series.len()
        )
    }
}

impl Report {
    /// Reads what a Python block's `report()` returned: `None`, a
    /// `Report`, a summary string, or a `(summary, series)` tuple.
    pub fn from_python(value: &Bound<'_, PyAny>) -> PyResult<Option<Report>> {
        if value.is_none() {
            Ok(None)
        } else if let Ok(r) = value.cast::<Report>() {
            Ok(Some(r.borrow().clone()))
        } else if let Ok(s) = value.cast::<PyString>() {
            Ok(Some(Report::new(s.to_string(), Vec::new())))
        } else if let Ok(t) = value.cast::<PyTuple>() {
            let (summary, series): (String, Vec<f64>) = t.extract()?;
            Ok(Some(Report::new(summary, series)))
        } else {
            Err(PyTypeError::new_err(
                "report() must return None, an aether.Report, a str, or a (summary, series) tuple",
            ))
        }
    }
}

impl From<Report> for BlockReport {
    fn from(r: Report) -> Self {
        BlockReport {
            summary: r.summary,
            series: r.series,
        }
    }
}

impl From<BlockReport> for Report {
    fn from(r: BlockReport) -> Self {
        Report {
            summary: r.summary,
            series: r.series,
        }
    }
}

fn aether_err(e: impl std::fmt::Display) -> PyErr {
    AetherError::new_err(e.to_string())
}

/// Reads `value` (dicts, lists, strings, numbers) the way a JSON spec
/// would hold it, by way of Python's `json` module.
fn from_python<T: serde::de::DeserializeOwned>(value: &Bound<'_, PyAny>) -> PyResult<T> {
    let text: String = value
        .py()
        .import("json")?
        .call_method1("dumps", (value,))?
        .extract()?;
    serde_json::from_str(&text).map_err(|e| PyValueError::new_err(e.to_string()))
}

/// A port given as an index or a name.
fn port_ref(port: &Bound<'_, PyAny>) -> PyResult<aether::filter::PortRef> {
    if let Ok(i) = port.extract::<usize>() {
        return Ok(aether::filter::PortRef::Index(i));
    }
    port.extract::<String>()
        .map(aether::filter::PortRef::Name)
        .map_err(|_| PyTypeError::new_err("a port is an index or a name"))
}

/// The filters of a `listen` call: one name, one dict, or a list of
/// them, as a spec's `filters` holds them.
fn filters(value: &Bound<'_, PyAny>) -> PyResult<Vec<aether::filter::Filter>> {
    let specs: Vec<aether::spec::FilterSpec> =
        if value.is_instance_of::<PyString>() || value.is_instance_of::<PyDict>() {
            vec![from_python(value)?]
        } else {
            from_python(value)?
        };
    specs
        .iter()
        .map(|f| f.to_filter().map_err(PyValueError::new_err))
        .collect()
}

/// The text form of a param value, as a spec file would hold it.
fn param_text(value: &Bound<'_, PyAny>) -> PyResult<String> {
    if let Ok(b) = value.cast::<PyBool>() {
        Ok(if b.is_true() { "true" } else { "false" }.to_string())
    } else if value.is_instance_of::<PyFloat>() {
        Ok(value.repr()?.to_string())
    } else {
        Ok(value.str()?.to_string())
    }
}

fn params_from(kwargs: Option<&Bound<'_, PyDict>>) -> PyResult<Params> {
    let mut params = Params::new();
    for (key, value) in kwargs.into_iter().flatten() {
        let key: String = key.extract()?;
        let is_list = value.is_instance_of::<PyList>() || value.is_instance_of::<PyTuple>();
        let value = if is_list {
            ParamValue::List(
                value
                    .try_iter()?
                    .map(|v| param_text(&v?))
                    .collect::<PyResult<_>>()?,
            )
        } else {
            ParamValue::Scalar(param_text(&value)?)
        };
        params.set(key, value);
    }
    Ok(params)
}

/// A Python `bool`, `int`, `float`, or `str` as a [`Value`].
pub(crate) fn value_from_python(value: &Bound<'_, PyAny>) -> PyResult<Value> {
    if let Ok(b) = value.cast::<PyBool>() {
        Ok(Value::Bool(b.is_true()))
    } else if value.is_instance_of::<PyInt>() {
        // Past i32's range, a non-negative int can still be a usize.
        match value.extract::<i32>() {
            Ok(i) => Ok(Value::I32(i)),
            Err(e) => value.extract::<usize>().map(Value::Usize).map_err(|_| e),
        }
    } else if value.is_instance_of::<PyFloat>() {
        Ok(Value::F32(value.extract::<f64>()? as f32))
    } else if let Ok(s) = value.cast::<PyString>() {
        Ok(Value::String(s.to_string()))
    } else if value.is_instance_of::<PyList>() || value.is_instance_of::<PyTuple>() {
        // A list of ints is an i32_list (which widens to an f32_list
        // where one is needed); any float makes it an f32_list.
        let items: Vec<Bound<'_, PyAny>> = value.extract()?;
        let mut ints = Vec::with_capacity(items.len());
        let mut floats = Vec::with_capacity(items.len());
        let mut all_ints = true;
        for item in &items {
            if item.is_instance_of::<PyBool>() {
                return Err(PyTypeError::new_err(
                    "a list value holds numbers, not bools",
                ));
            } else if item.is_instance_of::<PyInt>() {
                let i: i32 = item.extract()?;
                ints.push(i);
                floats.push(i as f32);
            } else if item.is_instance_of::<PyFloat>() {
                all_ints = false;
                floats.push(item.extract::<f64>()? as f32);
            } else {
                return Err(PyTypeError::new_err(format!(
                    "a list value holds ints or floats, not {}",
                    item.get_type().name()?
                )));
            }
        }
        Ok(if all_ints {
            Value::I32List(ints)
        } else {
            Value::F32List(floats)
        })
    } else if value.hasattr("__fspath__")? {
        Ok(Value::String(value.call_method0("__fspath__")?.extract()?))
    } else {
        Err(PyTypeError::new_err(format!(
            "expected a bool, int, float, str, path, or list of numbers, not {}",
            value.get_type().name()?
        )))
    }
}

/// An unknown block or variable is a `KeyError`; anything else an
/// `AetherError`.
pub(crate) fn control_err(e: ControlError) -> PyErr {
    match e {
        ControlError::UnknownBlock(_) | ControlError::UnknownVariable(_) => {
            PyKeyError::new_err(e.to_string())
        }
        ControlError::InvalidTarget(_) => PyValueError::new_err(e.to_string()),
        other => aether_err(other),
    }
}

fn load_options(variables: Option<&Bound<'_, PyDict>>) -> PyResult<LoadOptions> {
    let mut options = LoadOptions::new();
    for (key, value) in variables.into_iter().flatten() {
        options.set_variable(
            key.extract::<String>()?,
            value_from_python(&value)?.to_string(),
        );
    }
    Ok(options)
}

fn parse_format(format: &str) -> PyResult<SpecFormat> {
    match format {
        "json" => Ok(SpecFormat::Json),
        "toml" => Ok(SpecFormat::Toml),
        "xml" => Ok(SpecFormat::Xml),
        other => Err(PyValueError::new_err(format!(
            "unknown spec format '{other}' (expected json, toml, or xml)"
        ))),
    }
}

/// Lets a `&mut` cross into [`Python::detach`]. The flowgraph never
/// leaves this thread: `detach` runs the closure here, with the GIL
/// released, and every Python block takes the GIL back
/// (`Python::attach`) before it touches a Python object.
struct OnThisThread<T>(T);

// SAFETY: see the type's docs. The value is only used on the thread
// that created it.
unsafe impl<T> Send for OnThisThread<T> {}

impl<T> OnThisThread<T> {
    fn into_inner(self) -> T {
        self.0
    }
}

/// A handle for changing a running flowgraph: `aether.Handle`.
#[pyclass(name = "Handle", module = "aether", frozen)]
pub struct PyHandle {
    inner: aether::control::Handle,
}

#[pymethods]
impl PyHandle {
    fn set(&self, target: &str, value: &Bound<'_, PyAny>) -> PyResult<()> {
        self.inner
            .set(target, value_from_python(value)?)
            .map_err(control_err)
    }

    fn value(&self, py: Python<'_>, target: &str) -> PyResult<Option<Py<PyAny>>> {
        optional_value(py, self.inner.value(target).map_err(control_err)?)
    }

    fn param(&self, py: Python<'_>, block: &str, param: &str) -> PyResult<Option<Py<PyAny>>> {
        optional_value(py, self.inner.param(block, param).map_err(control_err)?)
    }

    fn set_param(&self, block: &str, param: &str, value: &Bound<'_, PyAny>) -> PyResult<()> {
        self.inner
            .set_param(block, param, value_from_python(value)?)
            .map_err(control_err)
    }

    fn set_variable(&self, name: &str, value: &Bound<'_, PyAny>) -> PyResult<()> {
        self.inner
            .set_variable(name, value_from_python(value)?)
            .map_err(control_err)
    }

    fn variable(&self, py: Python<'_>, name: &str) -> PyResult<Option<Py<PyAny>>> {
        self.inner
            .variable(name)
            .map(|v| value_to_python(py, &v))
            .transpose()
    }

    fn variables<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let dict = PyDict::new(py);
        for (name, value) in self.inner.variables() {
            dict.set_item(name, value_to_python(py, &value)?)?;
        }
        Ok(dict)
    }

    fn stop(&self) {
        self.inner.stop();
    }

    /// Calls `callback(target, value)` after every change to `target`.
    fn subscribe(&self, target: &str, callback: Py<PyAny>) -> PyResult<u64> {
        let hook = move |change: &Change, _: &aether::control::Handle| {
            Python::attach(|py| {
                let value = value_to_python(py, &change.value)?;
                callback.call1(py, (change.target.to_string(), value))?;
                Ok::<_, PyErr>(())
            })
            .map_err(|e| ControlError::HookFailed {
                target: change.target.to_string(),
                message: e.to_string(),
            })
        };
        self.inner
            .subscribe(target, hook)
            .map(|id| id.as_u64())
            .map_err(control_err)
    }

    fn unsubscribe(&self, id: u64) -> bool {
        self.inner.unsubscribe(SubscriptionId::from_u64(id))
    }

    /// Calls `callback(block)` each time block `block` finishes.
    fn on_finished(&self, block: &str, callback: Py<PyAny>) -> PyResult<u64> {
        let hook = move |finished: &Finished, _: &aether::control::Handle| {
            Python::attach(|py| {
                callback.call1(py, (finished.block.clone(),))?;
                Ok::<_, PyErr>(())
            })
            .map_err(|e| ControlError::HookFailed {
                target: finished.block.clone(),
                message: e.to_string(),
            })
        };
        self.inner
            .on_finished(block, hook)
            .map(|id| id.as_u64())
            .map_err(control_err)
    }

    /// An empty `Edit`, to queue with `apply()`.
    fn edit(&self) -> PyEdit {
        PyEdit::new(self.inner.edit())
    }

    /// Queues `edit` for the flowgraph to apply between rounds, all of it
    /// or none. A failure is reported by `take_control_errors()`.
    fn apply(&self, edit: &PyEdit) -> PyResult<()> {
        self.inner.apply(edit.take()?);
        Ok(())
    }

    /// Queues adding a block of catalog kind `kind` called `name`.
    #[pyo3(signature = (kind, name, /, **params))]
    fn add(&self, kind: &str, name: &str, params: Option<&Bound<'_, PyDict>>) -> PyResult<()> {
        self.inner
            .add_kind(kind, name, &params_from(params)?)
            .map(drop)
            .map_err(control_err)
    }

    /// Queues replacing block `block` with a new block of catalog kind
    /// `kind`.
    #[pyo3(signature = (block, kind, /, **params))]
    fn replace(&self, block: &str, kind: &str, params: Option<&Bound<'_, PyDict>>) -> PyResult<()> {
        self.inner
            .replace_kind(block, kind, &params_from(params)?)
            .map_err(control_err)
    }

    /// Queues removing block `block`.
    fn remove(&self, block: &str) {
        self.inner.remove(block);
    }

    /// Queues connecting data output `src_port` of `src` to input
    /// `dst_port` of `dst`.
    #[pyo3(signature = (src, dst, *, src_port = 0, dst_port = 0))]
    fn connect(&self, src: &str, dst: &str, src_port: usize, dst_port: usize) {
        self.inner.connect(src, src_port, dst, dst_port);
    }

    /// Queues disconnecting data output `src_port` of `src` from input
    /// `dst_port` of `dst`.
    #[pyo3(signature = (src, dst, *, src_port = 0, dst_port = 0))]
    fn disconnect(&self, src: &str, dst: &str, src_port: usize, dst_port: usize) {
        self.inner.disconnect(src, src_port, dst, dst_port);
    }

    /// Queues connecting message output `src_port` of `src` to message
    /// input `dst_port` of `dst`.
    #[pyo3(signature = (src, dst, *, src_port = 0, dst_port = 0))]
    fn connect_message(&self, src: &str, dst: &str, src_port: usize, dst_port: usize) {
        self.inner.connect_message(src, src_port, dst, dst_port);
    }

    /// Queues disconnecting message output `src_port` of `src` from
    /// message input `dst_port` of `dst`.
    #[pyo3(signature = (src, dst, *, src_port = 0, dst_port = 0))]
    fn disconnect_message(&self, src: &str, dst: &str, src_port: usize, dst_port: usize) {
        self.inner.disconnect_message(src, src_port, dst, dst_port);
    }

    fn __repr__(&self) -> String {
        "<aether.Handle>".to_string()
    }
}

/// Changes to a flowgraph's shape, applied together or not at all:
/// `aether.Edit`, from `Flowgraph.edit()` or `Handle.edit()`. Blocks are
/// named by name, and a block the edit adds by the name it's added
/// with. An edit can be applied once.
#[pyclass(name = "Edit", module = "aether", frozen)]
pub struct PyEdit {
    inner: std::sync::Mutex<Option<Edit>>,
}

impl PyEdit {
    fn new(edit: Edit) -> Self {
        Self {
            inner: std::sync::Mutex::new(Some(edit)),
        }
    }

    fn with<R>(&self, f: impl FnOnce(&mut Edit) -> R) -> PyResult<R> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        match guard.as_mut() {
            Some(edit) => Ok(f(edit)),
            None => Err(PyValueError::new_err("this edit was already applied")),
        }
    }

    fn take(&self) -> PyResult<Edit> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .ok_or_else(|| PyValueError::new_err("this edit was already applied"))
    }
}

#[pymethods]
impl PyEdit {
    /// Adds a block of catalog kind `kind` called `name`.
    #[pyo3(signature = (kind, name, /, **params))]
    fn add(&self, kind: &str, name: &str, params: Option<&Bound<'_, PyDict>>) -> PyResult<()> {
        let params = params_from(params)?;
        self.with(|e| e.add_kind(kind, name, &params).map(drop))?
            .map_err(aether_err)
    }

    /// Replaces block `block` with a new block of catalog kind `kind`.
    #[pyo3(signature = (block, kind, /, **params))]
    fn replace(&self, block: &str, kind: &str, params: Option<&Bound<'_, PyDict>>) -> PyResult<()> {
        let params = params_from(params)?;
        self.with(|e| e.replace_kind(block, kind, &params).map(drop))?
            .map_err(aether_err)
    }

    /// Removes block `block`.
    fn remove(&self, block: &str) -> PyResult<()> {
        self.with(|e| {
            e.remove(block);
        })
    }

    #[pyo3(signature = (src, dst, *, src_port = 0, dst_port = 0))]
    fn connect(&self, src: &str, dst: &str, src_port: usize, dst_port: usize) -> PyResult<()> {
        self.with(|e| {
            e.connect(src, src_port, dst, dst_port);
        })
    }

    #[pyo3(signature = (src, dst, *, src_port = 0, dst_port = 0))]
    fn disconnect(&self, src: &str, dst: &str, src_port: usize, dst_port: usize) -> PyResult<()> {
        self.with(|e| {
            e.disconnect(src, src_port, dst, dst_port);
        })
    }

    #[pyo3(signature = (src, dst, *, src_port = 0, dst_port = 0))]
    fn connect_message(
        &self,
        src: &str,
        dst: &str,
        src_port: usize,
        dst_port: usize,
    ) -> PyResult<()> {
        self.with(|e| {
            e.connect_message(src, src_port, dst, dst_port);
        })
    }

    #[pyo3(signature = (src, dst, *, src_port = 0, dst_port = 0))]
    fn disconnect_message(
        &self,
        src: &str,
        dst: &str,
        src_port: usize,
        dst_port: usize,
    ) -> PyResult<()> {
        self.with(|e| {
            e.disconnect_message(src, src_port, dst, dst_port);
        })
    }

    fn __len__(&self) -> PyResult<usize> {
        self.with(|e| e.len())
    }

    fn __repr__(&self) -> String {
        match self.with(|e| e.len()) {
            Ok(n) => format!("<aether.Edit with {n} changes>"),
            Err(_) => "<aether.Edit (applied)>".to_string(),
        }
    }
}

fn optional_value(py: Python<'_>, value: Option<Value>) -> PyResult<Option<Py<PyAny>>> {
    value.map(|v| value_to_python(py, &v)).transpose()
}

pub(crate) fn value_to_python(py: Python<'_>, value: &Value) -> PyResult<Py<PyAny>> {
    match value {
        Value::I32(v) => v.into_py_any(py),
        Value::F32(v) => f64::from(*v).into_py_any(py),
        Value::Bool(v) => v.into_py_any(py),
        Value::Usize(v) => v.into_py_any(py),
        Value::String(v) => v.into_py_any(py),
        Value::F32List(v) => v
            .iter()
            .map(|&f| f64::from(f))
            .collect::<Vec<_>>()
            .into_py_any(py),
        Value::I32List(v) => v.into_py_any(py),
    }
}

/// A flowgraph: blocks (built-in or written in Python), the connections
/// between them, and a scheduler to run them.
#[pyclass(unsendable, module = "aether")]
pub struct Flowgraph {
    inner: aether::Flowgraph,
    variables: Vec<(String, Value)>,
    errors: Vec<ErrorSlot>,
}

impl Flowgraph {
    fn empty() -> Self {
        Self {
            inner: aether::Flowgraph::new(),
            variables: Vec::new(),
            errors: Vec::new(),
        }
    }

    fn from_loaded(loaded: spec::LoadedFlowgraph) -> Self {
        let variables = loaded.variables();
        Self {
            variables,
            inner: loaded.flowgraph,
            errors: Vec::new(),
        }
    }

    /// The name of a block given as a name or as a Python block object.
    fn name_of(block: &Bound<'_, PyAny>) -> PyResult<String> {
        if let Ok(s) = block.cast::<PyString>() {
            return Ok(s.to_string());
        }
        block
            .getattr("name")
            .and_then(|n| n.extract())
            .map_err(|_| PyTypeError::new_err("expected a block name or a block with a .name"))
    }

    fn id_of(&self, block: &Bound<'_, PyAny>) -> PyResult<(String, BlockId)> {
        let name = Self::name_of(block)?;
        match self.find(&name) {
            Some(id) => Ok((name, id)),
            None => Err(PyKeyError::new_err(format!("no block named '{name}'"))),
        }
    }

    fn find(&self, name: &str) -> Option<BlockId> {
        self.inner.find(name).filter(|&id| self.inner.contains(id))
    }

    fn unique_name(&self, base: &str) -> String {
        if self.find(base).is_none() {
            return base.to_string();
        }
        (2..)
            .map(|n| format!("{base}_{n}"))
            .find(|n| self.find(n).is_none())
            .expect("some suffix is free")
    }

    fn refuse_taken(&self, name: &str) -> PyResult<()> {
        match self.find(name) {
            Some(_) => Err(PyValueError::new_err(format!(
                "a block named '{name}' already exists"
            ))),
            None => Ok(()),
        }
    }

    /// Wraps a Python block object for the core.
    fn adapt(
        &mut self,
        name: &str,
        block: &Bound<'_, PyAny>,
        message_buffer: Option<usize>,
    ) -> PyResult<PyBlock> {
        let capacity = match message_buffer {
            Some(c) => Some(c),
            None => block
                .getattr_opt("message_buffer")?
                .filter(|v| !v.is_none())
                .map(|v| v.extract())
                .transpose()?,
        };
        let slot: ErrorSlot = Arc::new(Mutex::new(None));
        let adapter = PyBlock::new(name.to_string(), block, capacity, slot.clone())?;
        self.errors.push(slot);
        Ok(adapter)
    }

    fn connection_list(&self, kind: ConnectionKind) -> Vec<(String, usize, String, usize)> {
        self.inner
            .connections()
            .iter()
            .filter(|c| c.kind == kind)
            .map(|c: &Connection| {
                (
                    self.inner.name(c.src).unwrap_or_default(),
                    c.src_port,
                    self.inner.name(c.dst).unwrap_or_default(),
                    c.dst_port,
                )
            })
            .collect()
    }

    /// Checks port indices before calling into the core, which panics on
    /// an out-of-range port.
    fn check_ports(
        &self,
        (src_name, src): (&str, BlockId),
        src_port: usize,
        (dst_name, dst): (&str, BlockId),
        dst_port: usize,
        message: bool,
    ) -> PyResult<()> {
        let (s, d) = (self.inner.block(src), self.inner.block(dst));
        let (outs, ins, kind) = if message {
            (s.num_emitters(), d.num_listeners(), "message ")
        } else {
            (s.num_outputs(), d.num_inputs(), "")
        };
        if src_port >= outs {
            return Err(PyValueError::new_err(format!(
                "'{src_name}' has no {kind}output {src_port} (it has {outs})"
            )));
        }
        if dst_port >= ins {
            return Err(PyValueError::new_err(format!(
                "'{dst_name}' has no {kind}input {dst_port} (it has {ins})"
            )));
        }
        Ok(())
    }

    fn take_error(&self) -> Option<PyErr> {
        self.errors
            .iter()
            .find_map(|slot| slot.lock().unwrap_or_else(|e| e.into_inner()).take())
    }
}

#[pymethods]
impl Flowgraph {
    #[new]
    fn new() -> Self {
        Self::empty()
    }

    /// Builds a flowgraph from spec text in `format` ("json", "toml", or
    /// "xml"). More blocks can be added to it afterwards.
    #[staticmethod]
    #[pyo3(signature = (text, format = "json", *, variables = None))]
    fn from_spec(
        text: &str,
        format: &str,
        variables: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<Self> {
        let parsed = spec::parse(text, parse_format(format)?).map_err(aether_err)?;
        let loaded = spec::build_with(parsed, &load_options(variables)?).map_err(aether_err)?;
        Ok(Self::from_loaded(loaded))
    }

    /// Builds a flowgraph from a spec file, choosing the format from its
    /// extension.
    #[staticmethod]
    #[pyo3(signature = (path, *, variables = None))]
    fn from_spec_file(
        path: std::path::PathBuf,
        variables: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<Self> {
        let loaded = spec::from_file_with(path, &load_options(variables)?).map_err(aether_err)?;
        Ok(Self::from_loaded(loaded))
    }

    /// Adds a block and returns its name.
    ///
    /// `block` is either a catalog kind such as "scale", configured by
    /// keyword params (`gain=0.5`), or a Python block object. `name`
    /// defaults to the kind (made unique) or the object's `.name`.
    // The first two parameters are positional-only and named so that no
    // catalog param can clash with them: `block=` and `name=` keywords
    // land in `params` (PyO3 matches keywords against positional-only
    // names too).
    #[pyo3(signature = (block_, name_ = None, /, *, message_buffer = None, **params))]
    fn add(
        &mut self,
        block_: &Bound<'_, PyAny>,
        name_: Option<String>,
        message_buffer: Option<usize>,
        params: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<String> {
        let (block, name) = (block_, name_);
        if let Ok(kind) = block.cast::<PyString>() {
            let kind = kind.to_str()?;
            let name = name.unwrap_or_else(|| self.unique_name(kind));
            self.refuse_taken(&name)?;
            self.inner
                .add_kind(kind, &name, &params_from(params)?, message_buffer)
                .map_err(aether_err)?;
            return Ok(name);
        }

        if params.is_some_and(|p| !p.is_empty()) {
            return Err(PyTypeError::new_err(
                "keyword params only apply to catalog kinds; configure a Python block in its constructor",
            ));
        }
        let name = match name {
            Some(n) => n,
            None => Self::name_of(block)?,
        };
        self.refuse_taken(&name)?;
        let adapter = self.adapt(&name, block, message_buffer)?;
        self.inner.add_boxed(Box::new(adapter));
        Ok(name)
    }

    /// Replaces block `block` with a new one: a catalog kind configured
    /// by keyword params, or a Python block object. The new block keeps
    /// the old one's name and connections, so it needs the ports they
    /// use; waiting items move to it.
    #[pyo3(signature = (block_, new, /, *, message_buffer = None, **params))]
    fn replace(
        &mut self,
        block_: &Bound<'_, PyAny>,
        new: &Bound<'_, PyAny>,
        message_buffer: Option<usize>,
        params: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<()> {
        let (name, id) = self.id_of(block_)?;
        if let Ok(kind) = new.cast::<PyString>() {
            self.inner
                .replace_kind(id, kind.to_str()?, &params_from(params)?)
                .map_err(aether_err)?;
            return Ok(());
        }
        if params.is_some_and(|p| !p.is_empty()) {
            return Err(PyTypeError::new_err(
                "keyword params only apply to catalog kinds; configure a Python block in its constructor",
            ));
        }
        let adapter = self.adapt(&name, new, message_buffer)?;
        self.inner.replace(id, adapter).map_err(aether_err)?;
        Ok(())
    }

    /// Removes block `block` and its connections. Nothing downstream of
    /// it closes: their inputs wait for a new upstream.
    fn remove(&mut self, block: &Bound<'_, PyAny>) -> PyResult<()> {
        let (_, id) = self.id_of(block)?;
        self.inner.remove(id).map_err(aether_err)?;
        Ok(())
    }

    /// Disconnects data output `src_port` of `src` from input `dst_port`
    /// of `dst`.
    #[pyo3(signature = (src, dst, *, src_port = 0, dst_port = 0))]
    fn disconnect(
        &mut self,
        src: &Bound<'_, PyAny>,
        dst: &Bound<'_, PyAny>,
        src_port: usize,
        dst_port: usize,
    ) -> PyResult<()> {
        let (_, s) = self.id_of(src)?;
        let (_, d) = self.id_of(dst)?;
        self.inner
            .disconnect(s, src_port, d, dst_port)
            .map_err(aether_err)
    }

    /// Disconnects message output `src_port` of `src` from message input
    /// `dst_port` of `dst`.
    #[pyo3(signature = (src, dst, *, src_port = 0, dst_port = 0))]
    fn disconnect_message(
        &mut self,
        src: &Bound<'_, PyAny>,
        dst: &Bound<'_, PyAny>,
        src_port: usize,
        dst_port: usize,
    ) -> PyResult<()> {
        let (_, s) = self.id_of(src)?;
        let (_, d) = self.id_of(dst)?;
        self.inner
            .disconnect_message(s, src_port, d, dst_port)
            .map_err(aether_err)
    }

    /// Every data connection, as `(src, src_port, dst, dst_port)`.
    #[getter]
    fn connections(&self) -> Vec<(String, usize, String, usize)> {
        self.connection_list(ConnectionKind::Direct)
    }

    /// Every message connection, as `(src, src_port, dst, dst_port)`.
    #[getter]
    fn message_connections(&self) -> Vec<(String, usize, String, usize)> {
        self.connection_list(ConnectionKind::Indirect)
    }

    /// An empty `Edit`, applied with `apply()` now or `Handle.apply()`
    /// while the flowgraph runs.
    fn edit(&self) -> PyEdit {
        PyEdit::new(self.inner.edit())
    }

    /// Applies `edit` now: all of its changes, or none of them.
    fn apply(&mut self, edit: &PyEdit) -> PyResult<()> {
        self.inner.apply(edit.take()?).map_err(aether_err)
    }

    /// Whether block `name` has finished.
    fn is_done(&self, name: &Bound<'_, PyAny>) -> PyResult<bool> {
        let (_, id) = self.id_of(name)?;
        Ok(self.inner.is_done(id))
    }

    /// Connects data output `src_port` of `src` to input `dst_port` of
    /// `dst`. Blocks are given by name or as Python block objects.
    #[pyo3(signature = (src, dst, *, src_port = 0, dst_port = 0))]
    fn connect(
        &mut self,
        src: &Bound<'_, PyAny>,
        dst: &Bound<'_, PyAny>,
        src_port: usize,
        dst_port: usize,
    ) -> PyResult<()> {
        let (sn, s) = self.id_of(src)?;
        let (dn, d) = self.id_of(dst)?;
        self.check_ports((&sn, s), src_port, (&dn, d), dst_port, false)?;
        self.inner
            .connect(s, src_port, d, dst_port)
            .map_err(aether_err)
    }

    /// Connects message output `src_port` of `src` to message input
    /// `dst_port` of `dst`.
    #[pyo3(signature = (src, dst, *, src_port = 0, dst_port = 0))]
    fn connect_message(
        &mut self,
        src: &Bound<'_, PyAny>,
        dst: &Bound<'_, PyAny>,
        src_port: usize,
        dst_port: usize,
    ) -> PyResult<()> {
        let (sn, s) = self.id_of(src)?;
        let (dn, d) = self.id_of(dst)?;
        self.check_ports((&sn, s), src_port, (&dn, d), dst_port, true)?;
        self.inner
            .connect_message(s, src_port, d, dst_port)
            .map_err(aether_err)
    }

    /// Makes listener `port` of `block` hear every emitter that any of
    /// `filters` admits: a filter's name (`"everything"`, `"upstream"`),
    /// a dict written as in a spec's `listen` entries, or a list of them.
    #[pyo3(signature = (block, filters, *, port = None))]
    fn listen(
        &mut self,
        block: &Bound<'_, PyAny>,
        filters: &Bound<'_, PyAny>,
        port: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<()> {
        let (_, id) = self.id_of(block)?;
        let port = match port {
            Some(p) => port_ref(p)?,
            None => aether::filter::PortRef::Index(0),
        };
        let filters = self::filters(filters)?;
        self.inner.listen(id, port, filters).map_err(aether_err)
    }

    /// Takes away everything listener `port` of `block` was made to hear,
    /// message connections included.
    #[pyo3(signature = (block, *, port = None))]
    fn unlisten(
        &mut self,
        block: &Bound<'_, PyAny>,
        port: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<()> {
        let (_, id) = self.id_of(block)?;
        let port = match port {
            Some(p) => port_ref(p)?,
            None => aether::filter::PortRef::Index(0),
        };
        self.inner.unlisten(id, port).map_err(aether_err)
    }

    /// Listeners whose filters admit no emitter, which is usually a typo.
    fn route_warnings(&self) -> Vec<String> {
        self.inner.route_warnings()
    }

    /// Overrides channel `channel`'s plane or policies for this
    /// flowgraph. Each policy is a name (`"drop_oldest"`), or a dict
    /// `{"kind": ..., "params": {...}}`, as in a spec's `channels`.
    #[pyo3(signature = (channel, *, plane = None, lifecycle = None, loss = None, execution = None, unrouted = None))]
    #[allow(clippy::too_many_arguments)]
    fn override_channel(
        &mut self,
        channel: &str,
        plane: Option<String>,
        lifecycle: Option<&Bound<'_, PyAny>>,
        loss: Option<&Bound<'_, PyAny>>,
        execution: Option<&Bound<'_, PyAny>>,
        unrouted: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<()> {
        let policy = |p: Option<&Bound<'_, PyAny>>| -> PyResult<Option<aether::spec::PolicySpec>> {
            p.map(from_python).transpose()
        };
        let spec = aether::spec::ChannelSpec {
            plane,
            policies: aether::spec::ChannelPolicies {
                lifecycle: policy(lifecycle)?,
                loss: policy(loss)?,
                execution: policy(execution)?,
                unrouted: policy(unrouted)?,
            },
        };
        let o = spec.to_override().map_err(PyValueError::new_err)?;
        self.inner
            .override_channel(channel, o)
            .map_err(|e| PyValueError::new_err(e.to_string()))
    }

    /// Every channel this flowgraph overrides, with what it overrides,
    /// in the order first overridden: `[("messages", ["plane"])]`.
    #[getter]
    fn channel_overrides(&self) -> Vec<(String, Vec<String>)> {
        self.inner
            .channel_overrides()
            .into_iter()
            .map(|(name, o)| (name, o.aspects().into_iter().map(str::to_string).collect()))
            .collect()
    }

    /// Runs every block until the flowgraph settles. If a Python block
    /// raised, its exception is re-raised here, with a note naming the
    /// block, after the rest of the graph has finished.
    fn run(&mut self, py: Python<'_>) -> PyResult<()> {
        let fg = OnThisThread(&mut self.inner);
        py.detach(move || fg.into_inner().run());
        match self.take_error() {
            Some(err) => Err(err),
            None => Ok(()),
        }
    }

    /// Runs until `Handle.stop()` is called, from another thread or a
    /// callback, sleeping while nothing has work. Use it for a flowgraph
    /// changed through a `Handle` while it runs.
    fn run_until_stopped(&mut self, py: Python<'_>) -> PyResult<()> {
        let fg = OnThisThread(&mut self.inner);
        py.detach(move || fg.into_inner().run_until_stopped());
        match self.take_error() {
            Some(err) => Err(err),
            None => Ok(()),
        }
    }

    /// The report of block `name`, or `None` if it reports nothing.
    fn report(&self, name: &Bound<'_, PyAny>) -> PyResult<Option<Report>> {
        let (_, id) = self.id_of(name)?;
        let report = self.inner.block(id).report().map(Report::from);
        match self.take_error() {
            Some(err) => Err(err),
            None => Ok(report),
        }
    }

    /// Every block's report, by name. Blocks that report nothing are
    /// left out.
    fn reports(&self) -> PyResult<Vec<(String, Report)>> {
        let mut out = Vec::new();
        for (name, id) in self.inner.named_blocks() {
            if let Some(r) = self.inner.block(id).report() {
                out.push((name, r.into()));
            }
        }
        match self.take_error() {
            Some(err) => Err(err),
            None => Ok(out),
        }
    }

    /// Block names, in the order they were added (and run).
    #[getter]
    fn blocks(&self) -> Vec<String> {
        self.inner
            .named_blocks()
            .into_iter()
            .map(|(name, _)| name)
            .collect()
    }

    /// The resolved variables of a flowgraph loaded from a spec, by
    /// (dotted) id.
    #[getter]
    fn variables<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let mut all: std::collections::BTreeMap<String, Value> =
            self.variables.iter().cloned().collect();
        all.extend(self.inner.variables());
        let dict = PyDict::new(py);
        for (name, value) in &all {
            dict.set_item(name, value_to_python(py, value)?)?;
        }
        Ok(dict)
    }

    fn set_param(
        &mut self,
        block: &Bound<'_, PyAny>,
        param: &str,
        value: &Bound<'_, PyAny>,
    ) -> PyResult<()> {
        let (_, id) = self.id_of(block)?;
        let result = self.inner.set_param(id, param, value_from_python(value)?);
        result.map_err(control_err)?;
        match self.take_error() {
            Some(err) => Err(err),
            None => Ok(()),
        }
    }

    /// The variable's type is `type` if given (any spec type name, such
    /// as `"usize"` or `"f32_list"`), otherwise inferred from `value`.
    /// The other options match a spec variable's fields.
    #[pyo3(signature = (name, value, *, r#type = None, writers = None, at_least = None, at_most = None, one_of = None))]
    #[allow(clippy::too_many_arguments)]
    fn add_variable(
        &mut self,
        name: &str,
        value: &Bound<'_, PyAny>,
        r#type: Option<&str>,
        writers: Option<Vec<String>>,
        at_least: Option<f64>,
        at_most: Option<f64>,
        one_of: Option<Vec<String>>,
    ) -> PyResult<()> {
        let mut value = value_from_python(value)?;
        let mut data_type = None;
        if let Some(type_name) = r#type {
            let t: aether::variable::DataType = type_name.parse().map_err(PyValueError::new_err)?;
            value = value.coerce(t).map_err(PyValueError::new_err)?;
            data_type = Some(t);
        }
        let mut variable = LiveVariable::new(name, value);
        if let Some(data_type) = data_type {
            variable = variable.data_type(data_type);
        }
        if let Some(names) = writers {
            let writers = Writers::parse_list(&names).map_err(PyValueError::new_err)?;
            if writers.contains(Writer::Owner) {
                return Err(PyValueError::new_err(
                    "'owner' is for block params; a variable has no owner",
                ));
            }
            variable = variable.writers(writers);
        }
        variable = variable.limits(aether::variable::Limits {
            min: at_least,
            max: at_most,
            choices: one_of.unwrap_or_default(),
        });
        self.inner.declare_variable(variable).map_err(control_err)
    }

    fn bind_variable(
        &mut self,
        variable: &str,
        block: &Bound<'_, PyAny>,
        param: &str,
    ) -> PyResult<()> {
        let (_, id) = self.id_of(block)?;
        self.inner
            .bind_variable(variable, id, param)
            .map_err(control_err)
    }

    fn set_variable(&mut self, name: &str, value: &Bound<'_, PyAny>) -> PyResult<()> {
        self.inner
            .set_variable(name, value_from_python(value)?)
            .map_err(control_err)
    }

    fn set(&mut self, target: &str, value: &Bound<'_, PyAny>) -> PyResult<()> {
        let result = self.inner.set(target, value_from_python(value)?);
        result.map_err(control_err)?;
        match self.take_error() {
            Some(err) => Err(err),
            None => Ok(()),
        }
    }

    fn value(&self, py: Python<'_>, target: &str) -> PyResult<Option<Py<PyAny>>> {
        match Target::parse(target).map_err(control_err)? {
            // Any variable, including one a spec resolved at load time.
            Target::Variable(name) => match self.variable(py, &name)? {
                Some(value) => Ok(Some(value)),
                None => Err(control_err(ControlError::UnknownVariable(name))),
            },
            target => optional_value(py, self.inner.value(target).map_err(control_err)?),
        }
    }

    fn param(
        &self,
        py: Python<'_>,
        block: &Bound<'_, PyAny>,
        param: &str,
    ) -> PyResult<Option<Py<PyAny>>> {
        let (_, id) = self.id_of(block)?;
        optional_value(py, self.inner.param(id, param).map_err(control_err)?)
    }

    fn variable(&self, py: Python<'_>, name: &str) -> PyResult<Option<Py<PyAny>>> {
        let value = self.inner.variable(name).or_else(|| {
            self.variables
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, v)| v.clone())
        });
        value.map(|v| value_to_python(py, &v)).transpose()
    }

    fn handle(&self) -> PyHandle {
        PyHandle {
            inner: self.inner.handle(),
        }
    }

    fn take_control_errors(&mut self) -> Vec<String> {
        self.inner
            .take_control_errors()
            .into_iter()
            .map(|e| e.to_string())
            .collect()
    }

    /// The ports of block `name`: a dict with "inputs", "outputs",
    /// "message_inputs", and "message_outputs", each a list of Rust type
    /// names.
    fn ports<'py>(
        &self,
        py: Python<'py>,
        name: &Bound<'py, PyAny>,
    ) -> PyResult<Bound<'py, PyDict>> {
        let (_, id) = self.id_of(name)?;
        let b = self.inner.block(id);
        let dict = PyDict::new(py);
        let short = aether::catalog::short_type_name;
        dict.set_item(
            "inputs",
            (0..b.num_inputs())
                .map(|i| short(b.input(i).type_name()))
                .collect::<Vec<_>>(),
        )?;
        dict.set_item(
            "outputs",
            (0..b.num_outputs())
                .map(|i| short(b.output(i).type_name()))
                .collect::<Vec<_>>(),
        )?;
        dict.set_item(
            "message_inputs",
            (0..b.num_listeners())
                .map(|i| short(b.listener(i).type_name()))
                .collect::<Vec<_>>(),
        )?;
        dict.set_item(
            "message_outputs",
            (0..b.num_emitters())
                .map(|i| short(b.emitter(i).type_name()))
                .collect::<Vec<_>>(),
        )?;
        Ok(dict)
    }

    fn __contains__(&self, name: &str) -> bool {
        self.find(name).is_some()
    }

    fn __len__(&self) -> usize {
        self.inner.block_ids().count()
    }

    fn __repr__(&self) -> String {
        format!("<aether.Flowgraph with {} blocks>", self.__len__())
    }
}
