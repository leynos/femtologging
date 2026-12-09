//! Fatal-error classification witnesses for the message boundary.
//!
//! Template admission turns an unencodable template into the fixed failure
//! outcome, but it must not do that for a fatal error: a failed UTF-8 cache
//! allocation raises `MemoryError`, which the boundary must propagate. This
//! module pins the classification the admission scan relies on. Directly
//! injecting an allocation failure into PyO3's UTF-8 cache is not practical, so
//! the witness is the classifier itself rather than the allocation.

use pyo3::exceptions::{PyException, PyMemoryError, PyValueError};
use pyo3::prelude::*;

use crate::message_interpolation::materialize::is_fatal;

/// A `MemoryError` is fatal for the boundary.
#[test]
fn memory_error_is_fatal() {
    Python::attach(|py| {
        let error = PyMemoryError::new_err("simulated allocation failure");
        assert!(is_fatal(py, &error));
    });
}

/// An ordinary exception is containable, not fatal.
#[test]
fn ordinary_exception_is_not_fatal() {
    Python::attach(|py| {
        let error = PyValueError::new_err("mismatched format");
        assert!(!is_fatal(py, &error));
    });
}

/// An exception outside `Exception` is fatal.
#[test]
fn base_exception_outside_exception_is_fatal() {
    Python::attach(|py| {
        let error = pyo3::exceptions::PyKeyboardInterrupt::new_err("interrupted");
        assert!(is_fatal(py, &error));
        let error = pyo3::exceptions::PySystemExit::new_err("exit");
        assert!(is_fatal(py, &error));
    });
}

/// `Exception` itself is the boundary of containment.
#[test]
fn plain_exception_instance_is_not_fatal() {
    Python::attach(|py| {
        let error = PyException::new_err("ordinary");
        assert!(!is_fatal(py, &error));
    });
}
