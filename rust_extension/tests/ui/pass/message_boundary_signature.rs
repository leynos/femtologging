//! Compile-pass UI test for the message-boundary PyO3 signatures.
//!
//! Validates the explicit signature form shared by the module-level logging
//! functions and the `FemtoLogger.log` method: a positional-only message, a
//! variadic positional tuple, keyword-only style defaults, and the capture
//! keywords.

use pyo3::prelude::*;
use pyo3::types::{PyAny, PyTuple};

#[pyfunction]
#[pyo3(signature = (message, /, *args, message_style = "%", name = None))]
fn module_log(
    message: &Bound<'_, PyAny>,
    args: &Bound<'_, PyTuple>,
    message_style: &str,
    name: Option<&str>,
) -> PyResult<Option<String>> {
    let _ = (message, args, message_style, name);
    Ok(None)
}

#[pyclass]
struct LoggerLike;

#[pymethods]
impl LoggerLike {
    // @codescene(disable:"Excess Number of Function Arguments") the fixture
    // pins the public Python signature; grouping these parameters would stop
    // it matching the API under test.
    #[pyo3(signature = (message, /, *args, message_style="%", exc_info=None, stack_info=false, extra=None))]
    fn log(
        &self,
        message: &Bound<'_, PyAny>,
        args: &Bound<'_, PyTuple>,
        message_style: &str,
        exc_info: Option<&Bound<'_, PyAny>>,
        stack_info: Option<bool>,
        extra: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Option<String>> {
        let _ = (message, args, message_style, exc_info, stack_info, extra);
        Ok(None)
    }
}

fn main() {}