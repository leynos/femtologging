//! Shared assertions for the Python-facing file-handler failures.
//!
//! Every file-family binding reports an enqueue failure as
//! `RuntimeError("Handler error: …")`. The binding tests, the wrapper failure
//! cases and the interleaving matrix all pin that contract, so the check lives
//! here rather than being copied into each test module or growing the binding
//! tests past the module line budget.

use pyo3::Python;

/// Assert a refused call surfaces the file-family public error.
///
/// The helper pins both the class and the shared message prefix, so a wrapper
/// that drifted to another class fails here rather than only in a Python test.
pub(super) fn assert_handler_error(error: &pyo3::PyErr, context: &str) {
    Python::attach(|py| {
        assert!(
            error.is_instance_of::<pyo3::exceptions::PyRuntimeError>(py),
            "{context}: expected RuntimeError, got {error}",
        );
        let message = error.value(py).to_string();
        assert!(
            message.starts_with("Handler error: "),
            "{context}: {message}",
        );
    });
}
