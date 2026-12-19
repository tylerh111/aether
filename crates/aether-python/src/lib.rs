//! Python bindings for Aether, imported as `aether`.
//!
//! The native module is `aether._aether`; the `aether` package
//! (`python/aether/`) re-exports it and adds pure-Python helpers. See
//! `docs/python/guide.md`.
//!
//! Built-in blocks are created by catalog kind name with keyword params,
//! so this crate has no code for any particular block: a block added to
//! the catalog is usable from Python as soon as the extension is rebuilt.

mod block;
mod flowgraph;
mod ports;
mod types;

use pyo3::prelude::*;

pyo3::create_exception!(
    aether,
    AetherError,
    pyo3::exceptions::PyException,
    "Raised when a spec or block fails to load, or a connection is refused."
);

/// The version of the Aether library this module was built with. Spec
/// files must declare the same version.
#[pyfunction]
fn version() -> &'static str {
    aether::spec::LIBRARY_VERSION
}

/// The block catalog as JSON text: every built-in block kind, its params,
/// and its ports. `aether.catalog()` parses it.
#[pyfunction]
fn catalog_json() -> String {
    aether::catalog::to_json()
}

#[pymodule]
fn _aether(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<flowgraph::Flowgraph>()?;
    m.add_class::<flowgraph::PyHandle>()?;
    m.add_class::<flowgraph::PyEdit>()?;
    m.add_class::<flowgraph::Report>()?;
    m.add_class::<flowgraph::Status>()?;
    m.add_class::<ports::Ports>()?;
    m.add("AetherError", m.py().get_type::<AetherError>())?;
    m.add("ITEM_TYPES", types::type_names())?;
    m.add_function(wrap_pyfunction!(version, m)?)?;
    m.add_function(wrap_pyfunction!(catalog_json, m)?)?;
    Ok(())
}
