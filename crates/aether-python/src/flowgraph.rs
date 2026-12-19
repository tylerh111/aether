//! The Python `Flowgraph`, `Report`, and `WorkStatus` classes.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use aether::control::{
    Change, ControlError, LiveVariable, SubscriptionId, Target, Writer, Writers,
};
use aether::flowgraph::BlockId;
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

    fn __repr__(&self) -> String {
        "<aether.Handle>".to_string()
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
    ids: HashMap<String, BlockId>,
    order: Vec<String>,
    variables: Vec<(String, Value)>,
    errors: Vec<ErrorSlot>,
}

impl Flowgraph {
    fn empty() -> Self {
        Self {
            inner: aether::Flowgraph::new(),
            ids: HashMap::new(),
            order: Vec::new(),
            variables: Vec::new(),
            errors: Vec::new(),
        }
    }

    fn from_loaded(loaded: spec::LoadedFlowgraph) -> Self {
        let mut blocks: Vec<_> = loaded.blocks().map(|(n, id)| (n.to_string(), id)).collect();
        blocks.sort_by_key(|(_, id)| id.index());
        let variables = loaded.variables();
        Self {
            order: blocks.iter().map(|(n, _)| n.clone()).collect(),
            ids: blocks.into_iter().collect(),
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
        match self.ids.get(&name) {
            Some(&id) => Ok((name, id)),
            None => Err(PyKeyError::new_err(format!("no block named '{name}'"))),
        }
    }

    fn insert(&mut self, name: String, block: Box<dyn aether::Block>) {
        let id = self.inner.add_boxed(block);
        self.record(name, id);
    }

    fn record(&mut self, name: String, id: BlockId) {
        self.ids.insert(name.clone(), id);
        self.order.push(name);
    }

    fn unique_name(&self, base: &str) -> String {
        if !self.ids.contains_key(base) {
            return base.to_string();
        }
        (2..)
            .map(|n| format!("{base}_{n}"))
            .find(|n| !self.ids.contains_key(n))
            .expect("some suffix is free")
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
            (s.num_message_outputs(), d.num_message_inputs(), "message ")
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
        self.errors.iter().find_map(|slot| slot.borrow_mut().take())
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
            if self.ids.contains_key(&name) {
                return Err(PyValueError::new_err(format!(
                    "a block named '{name}' already exists"
                )));
            }
            let id = self
                .inner
                .add_kind(kind, &name, &params_from(params)?, message_buffer)
                .map_err(aether_err)?;
            self.record(name.clone(), id);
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
        if self.ids.contains_key(&name) {
            return Err(PyValueError::new_err(format!(
                "a block named '{name}' already exists"
            )));
        }
        let capacity = match message_buffer {
            Some(c) => Some(c),
            None => block
                .getattr_opt("message_buffer")?
                .filter(|v| !v.is_none())
                .map(|v| v.extract())
                .transpose()?,
        };
        let slot: ErrorSlot = Rc::new(RefCell::new(None));
        let adapter = PyBlock::new(name.clone(), block, capacity, slot.clone())?;
        self.errors.push(slot);
        self.insert(name.clone(), Box::new(adapter));
        Ok(name)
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
        for name in &self.order {
            if let Some(r) = self.inner.block(self.ids[name]).report() {
                out.push((name.clone(), r.into()));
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
        self.order.clone()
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
            (0..b.num_message_inputs())
                .map(|i| short(b.message_input(i).type_name()))
                .collect::<Vec<_>>(),
        )?;
        dict.set_item(
            "message_outputs",
            (0..b.num_message_outputs())
                .map(|i| short(b.message_output(i).type_name()))
                .collect::<Vec<_>>(),
        )?;
        Ok(dict)
    }

    fn __contains__(&self, name: &str) -> bool {
        self.ids.contains_key(name)
    }

    fn __len__(&self) -> usize {
        self.order.len()
    }

    fn __repr__(&self) -> String {
        format!("<aether.Flowgraph with {} blocks>", self.order.len())
    }
}
