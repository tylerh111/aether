//! The Python `Flowgraph`, `Report`, and `WorkStatus` classes.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use aether::flowgraph::BlockId;
use aether::spec::{self, ParamValue, Params, SpecFormat};
use aether::variable::Value;
use aether::{BlockReport, WorkStatus};
use pyo3::IntoPyObjectExt;
use pyo3::exceptions::{PyKeyError, PyTypeError, PyValueError};
use pyo3::prelude::*;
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

fn value_to_python(py: Python<'_>, value: &Value) -> PyResult<Py<PyAny>> {
    match value {
        Value::I32(v) => v.into_py_any(py),
        Value::F32(v) => f64::from(*v).into_py_any(py),
        Value::Bool(v) => v.into_py_any(py),
        Value::String(v) => v.into_py_any(py),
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
        let mut variables: Vec<_> = loaded
            .variables()
            .map(|(n, v)| (n.to_string(), v.clone()))
            .collect();
        variables.sort_by(|a, b| a.0.cmp(&b.0));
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
    #[pyo3(signature = (text, format = "json"))]
    fn from_spec(text: &str, format: &str) -> PyResult<Self> {
        let format = match format {
            "json" => SpecFormat::Json,
            "toml" => SpecFormat::Toml,
            "xml" => SpecFormat::Xml,
            other => {
                return Err(PyValueError::new_err(format!(
                    "unknown spec format '{other}' (expected json, toml, or xml)"
                )));
            }
        };
        let parsed = spec::parse(text, format).map_err(aether_err)?;
        Ok(Self::from_loaded(spec::build(parsed).map_err(aether_err)?))
    }

    /// Builds a flowgraph from a spec file, choosing the format from its
    /// extension.
    #[staticmethod]
    fn from_spec_file(path: std::path::PathBuf) -> PyResult<Self> {
        Ok(Self::from_loaded(
            spec::from_file(path).map_err(aether_err)?,
        ))
    }

    /// Adds a block and returns its name.
    ///
    /// `block` is either a catalog kind such as "scale", configured by
    /// keyword params (`gain=0.5`), or a Python block object. `name`
    /// defaults to the kind (made unique) or the object's `.name`.
    #[pyo3(signature = (block, name = None, *, message_buffer = None, **params))]
    fn add(
        &mut self,
        block: &Bound<'_, PyAny>,
        name: Option<String>,
        message_buffer: Option<usize>,
        params: Option<&Bound<'_, PyDict>>,
    ) -> PyResult<String> {
        if let Ok(kind) = block.cast::<PyString>() {
            let kind = kind.to_str()?;
            let name = name.unwrap_or_else(|| self.unique_name(kind));
            if self.ids.contains_key(&name) {
                return Err(PyValueError::new_err(format!(
                    "a block named '{name}' already exists"
                )));
            }
            let built =
                aether::catalog::instantiate(kind, &name, &params_from(params)?, message_buffer)
                    .map_err(aether_err)?;
            self.insert(name.clone(), built);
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
    fn run(&mut self) -> PyResult<()> {
        self.inner.run();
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
        let dict = PyDict::new(py);
        for (name, value) in &self.variables {
            dict.set_item(name, value_to_python(py, value)?)?;
        }
        Ok(dict)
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
