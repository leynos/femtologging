//! Compile-pass UI test for the message-boundary PyO3 signatures.
//!
//! Validates the explicit signature form used by the module-level logging
//! functions and mirrors the `FemtoLogger.log` method. The function-pointer
//! pin at the end names the production binding directly, so the fixture cannot
//! drift from the real Rust signature.

use _femtologging_rs::{FemtoLevel, FemtoLogger};
use pyo3::prelude::*;
use pyo3::types::{PyAny, PyTuple};

/// The module-level logging functions keep the standard-library message shape.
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

/// A stand-in class whose method mirrors the logger's Python-visible signature.
#[pyclass]
struct LoggerLike;

#[pymethods]
impl LoggerLike {
    // @codescene(disable:"Excess Number of Function Arguments") the fixture
    // pins the public Python signature; grouping these parameters would stop
    // it matching the API under test.
    #[pyo3(signature = (level, message, /, *args, message_style="%", exc_info=None, stack_info=false, extra=None))]
    fn log(
        &self,
        level: FemtoLevel,
        message: &Bound<'_, PyAny>,
        args: &Bound<'_, PyTuple>,
        message_style: &str,
        exc_info: Option<&Bound<'_, PyAny>>,
        stack_info: Option<bool>,
        extra: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Option<String>> {
        let _ = (
            level,
            message,
            args,
            message_style,
            exc_info,
            stack_info,
            extra,
        );
        Ok(None)
    }
}

/// The exact Rust signature of the production logger binding.
type PyLogFn = fn(
    &FemtoLogger,
    Python<'_>,
    FemtoLevel,
    &Bound<'_, PyAny>,
    &Bound<'_, PyTuple>,
    &str,
    Option<&Bound<'_, PyAny>>,
    Option<bool>,
    Option<&Bound<'_, PyAny>>,
) -> PyResult<Option<String>>;

fn main() {
    let _pin: PyLogFn = FemtoLogger::py_log;
}