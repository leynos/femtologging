//! Locating the Python frame that called into the extension.
//!
//! `sys._getframe()` is the only public API that reaches a live frame, and its
//! failure modes are not interchangeable: a shallow stack is normal for a Rust
//! unit test or a C caller, while a raising audit hook is a lost frame. The
//! distinction belongs beside the read that makes it, away from the traceback
//! chain walk it feeds.

use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::PyTuple;

/// Return the Python frame that called into the extension, if there is one.
///
/// `sys._getframe()` is called without a depth argument because the `inspect`
/// equivalent is not usable from here: `inspect.currentframe()` is
/// `sys._getframe(1)`, which counts the *Python* frames above its own, and a
/// caller that is Rust or C contributes no frame to count. Asking for depth `1`
/// therefore skips past the extension entirely and raises `ValueError` unless
/// the application happens to be several frames deep.
///
/// A process with no Python frame beneath the extension — a Rust unit test, or a
/// C caller — has no stack to capture. That case and a raising audit hook both
/// surface as errors from `_getframe`. They are distinguished by type and
/// origin: the interpreter's own shallow-stack `ValueError` is raised by the C
/// API and carries no traceback, while an audit hook's error crossed Python
/// frames and does, so only the former reads as a missing stack.
pub(super) fn caller_frame(py: Python<'_>) -> PyResult<Option<Bound<'_, PyAny>>> {
    let sys = py.import("sys")?;
    match sys.call_method1("_getframe", (0,)) {
        Ok(frame) => Ok((!frame.is_none()).then_some(frame)),
        // The interpreter reports a shallow stack with an exact `ValueError`
        // whose sole argument is a fixed string. Reading the argument does not
        // run user code; comparing the type and text this way avoids calling a
        // subclass's `__str__` just to classify the failure.
        Err(error) if is_shallow_stack_error(&error, py) => Ok(None),
        Err(error) => Err(error),
    }
}

/// Return `true` when `error` is the interpreter's shallow-stack `ValueError`.
///
/// An audit hook can raise the same message by asking `sys._getframe` for an
/// impossible depth. That failure crossed a Python frame and so carries a
/// traceback; the interpreter's own error is raised by the C API and carries
/// none. Treating the hook's error as a missing stack would hide a lost frame.
fn is_shallow_stack_error(error: &PyErr, py: Python<'_>) -> bool {
    if !error.get_type(py).is(py.get_type::<PyValueError>()) {
        return false;
    }
    if error.traceback(py).is_some() {
        return false;
    }
    let value = error.value(py);
    let Ok(base) = py
        .import("builtins")
        .and_then(|builtins| builtins.getattr("BaseException"))
    else {
        return false;
    };
    let Ok(descriptor) = base.getattr("args") else {
        return false;
    };
    let Ok(args) = descriptor.call_method1("__get__", (value, value.get_type())) else {
        return false;
    };
    let Ok(args) = args.cast::<PyTuple>() else {
        return false;
    };
    args.len() == 1
        && args
            .get_item(0)
            .ok()
            .and_then(|arg| arg.extract::<String>().ok())
            .is_some_and(|text| text == "call stack is not deep enough")
}

#[cfg(test)]
#[path = "caller_tests.rs"]
mod tests;
