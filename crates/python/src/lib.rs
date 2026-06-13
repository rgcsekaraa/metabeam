//! Python bindings for metabeam.
//!
//! Exposes two functions, `parse` and `parse_bytes`, that return the metadata
//! report as a native Python dict. The conversion goes through serde_json so
//! the Python view stays in lockstep with the core value model.

use pyo3::exceptions::{PyIOError, PyValueError};
use pyo3::prelude::*;
use pythonize::pythonize;
use std::io::Cursor;
use std::path::PathBuf;

/// Convert a core `Report` into a Python object (a dict tree).
fn report_to_py(py: Python<'_>, report: &metabeam_core::Report) -> PyResult<PyObject> {
    let json = serde_json::to_value(report)
        .map_err(|e| PyValueError::new_err(format!("serialization failed: {e}")))?;
    pythonize(py, &json)
        .map(|bound| bound.into())
        .map_err(|e| PyValueError::new_err(format!("conversion failed: {e}")))
}

/// Parse a file by path and return its metadata as a dict.
///
/// Raises OSError if the file cannot be read.
#[pyfunction]
fn parse(py: Python<'_>, path: PathBuf) -> PyResult<PyObject> {
    let report = metabeam_core::parse_path(&path)
        .map_err(|e| PyIOError::new_err(format!("{}: {e}", path.display())))?;
    report_to_py(py, &report)
}

/// Parse an in-memory buffer and return its metadata as a dict.
///
/// Useful for data that never touches disk, such as an upload or a download.
#[pyfunction]
fn parse_bytes(py: Python<'_>, data: &[u8]) -> PyResult<PyObject> {
    let len = data.len() as u64;
    let mut cursor = Cursor::new(data);
    let report = metabeam_core::parse(&mut cursor, len);
    report_to_py(py, &report)
}

#[pymodule]
fn _metabeam(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add("__doc__", "Metadata extraction for any file type.")?;
    m.add_function(wrap_pyfunction!(parse, m)?)?;
    m.add_function(wrap_pyfunction!(parse_bytes, m)?)?;
    m.add("__version__", env!("CARGO_PKG_VERSION"))?;
    Ok(())
}
