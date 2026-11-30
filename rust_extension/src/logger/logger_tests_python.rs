//! Unit tests for Python integration paths in `FemtoLogger`.
//!
//! These tests require the `python` feature and exercise the PyO3 bindings.
//! `should_capture_exc_info_cases` covers the `exc_info` truth test over
//! `ExcInfoInput`; `py_log_stack_info_variations` and
//! `py_log_exc_info_variation_cases` check `FemtoLogger::py_log` output, and
//! `py_log_filtered_by_level` its level threshold.
//! `capture_python_context_uses_queued_handler_snapshot` proves a queued
//! `SnapshotPythonHandler` decides whether producer `contextvars` is captured.

use super::*;
use pyo3::Python;
use pyo3::types::{PyAnyMethods, PyBool, PyString, PyTuple};
use rstest::rstest;
use std::any::Any;
use std::sync::Arc;

use crate::handler::HandlerError;

// --------------------------------
// Test helpers
// --------------------------------

/// Create a Python exception instance by type name and message.
fn create_py_exception<'py>(
    py: Python<'py>,
    exc_type: &str,
    message: &str,
) -> PyResult<pyo3::Bound<'py, pyo3::PyAny>> {
    py.import("builtins")?.getattr(exc_type)?.call1((message,))
}

/// Assert that output contains the base log message and all expected substrings.
///
/// A macro rather than a function so the panic points at the calling test
/// and the expect lint sees the unwrap inside a recognised test body.
macro_rules! assert_output_contains {
    ($output:expr, $expected_substrings:expr) => {{
        let text = $output.expect("Should produce output");
        for substring in $expected_substrings {
            assert!(
                text.contains(substring),
                "Output should contain '{substring}', got: {text}"
            );
        }
    }};
}

/// Test inputs for `should_capture_exc_info` parameterised testing.
#[derive(Debug)]
enum ExcInfoInput {
    /// Boolean true requests exception capture.
    True,
    /// Boolean false disables exception capture.
    False,
    /// Python `None` disables exception capture.
    None,
    /// A Python exception instance requests capture.
    ExceptionInstance,
    /// A three-item exception tuple requests capture.
    Tuple3,
    /// An integer is an invalid `exc_info` value.
    Integer,
}

/// Expected result from `should_capture_exc_info`.
#[derive(Debug, PartialEq)]
enum ExpectedCapture {
    /// The input requests traceback capture.
    Capture,
    /// The input does not request traceback capture.
    NoCapture,
}

/// Test inputs for `py_log` `exc_info` parameter tests.
#[derive(Debug)]
enum PyLogExcInfoInput {
    /// The Python boolean false value.
    BoolFalse,
    /// Python `None`.
    PythonNone,
    /// An exception type and message used to construct an instance.
    ExceptionInstance {
        /// Built-in exception class name.
        exc_type: &'static str,
        /// Message passed to the exception constructor.
        exc_msg: &'static str,
    },
}

/// Test handler that advertises Python-backed context dispatch capabilities.
struct SnapshotPythonHandler;

impl FemtoHandlerTrait for SnapshotPythonHandler {
    fn handle(&self, _record: FemtoLogRecord) -> Result<(), HandlerError> {
        Ok(())
    }

    /// Confirm the barrier so the snapshot tests isolate handler-list
    /// behaviour; this handler has no buffers of its own to write.
    fn flush_until(&self, _context: &crate::handler::FlushContext) -> bool {
        true
    }

    fn is_python_backed(&self) -> bool {
        true
    }

    fn provides_context_dispatch(&self) -> bool {
        true
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// The queued handler snapshot determines whether producer context is captured.
#[test]
fn capture_python_context_uses_queued_handler_snapshot() {
    Python::attach(|py| {
        let context_var = py
            .import("contextvars")
            .and_then(|module| module.call_method1("ContextVar", ("correlation_id",)))
            .expect("ContextVar construction should succeed");
        let token = context_var
            .call_method1("set", ("request-42",))
            .expect("ContextVar set should succeed");
        let logger =
            FemtoLogger::new("test".to_owned()).expect("test logger should be constructible");
        let handler: Arc<dyn FemtoHandlerTrait> = Arc::new(SnapshotPythonHandler);
        logger
            .add_handler(Arc::clone(&handler))
            .expect("context-aware test handler should register");
        let queued_handlers = logger.handlers_for_test();

        assert!(logger.remove_handler(&handler));
        let captured = logger
            .capture_python_context(&queued_handlers)
            .expect("context capture should succeed")
            .expect("queued Python handler should capture its producer context");
        let value = captured
            .bind(py)
            .call_method1("get", (&context_var,))
            .and_then(|value| value.extract::<String>())
            .expect("captured context should hold the correlation ID");
        context_var
            .call_method1("reset", (&token,))
            .expect("ContextVar reset should succeed");

        assert_eq!(value, "request-42");
    });
}

#[rstest]
#[case(
    ExcInfoInput::True,
    ExpectedCapture::Capture,
    "True should trigger capture"
)]
#[case(
    ExcInfoInput::False,
    ExpectedCapture::NoCapture,
    "False should not trigger capture"
)]
#[case(
    ExcInfoInput::None,
    ExpectedCapture::NoCapture,
    "None should not trigger capture"
)]
#[case(
    ExcInfoInput::ExceptionInstance,
    ExpectedCapture::Capture,
    "Exception instance should trigger capture"
)]
#[case(
    ExcInfoInput::Tuple3,
    ExpectedCapture::Capture,
    "3-tuple should trigger capture"
)]
#[case(
    ExcInfoInput::Integer,
    ExpectedCapture::Capture,
    "Non-None non-False values should trigger capture"
)]
fn should_capture_exc_info_cases(
    #[case] input: ExcInfoInput,
    #[case] expected: ExpectedCapture,
    #[case] description: &str,
) {
    Python::attach(|py| {
        let result = match input {
            ExcInfoInput::True => {
                let true_val = PyBool::new(py, true);
                should_capture_exc_info(true_val.as_any())
            }
            ExcInfoInput::False => {
                let false_val = PyBool::new(py, false);
                should_capture_exc_info(false_val.as_any())
            }
            ExcInfoInput::None => {
                let none = py.None();
                should_capture_exc_info(none.bind(py))
            }
            ExcInfoInput::ExceptionInstance => {
                let exc = create_py_exception(py, "ValueError", "test error")
                    .expect("exception construction should succeed");
                should_capture_exc_info(&exc)
            }
            ExcInfoInput::Tuple3 => {
                let exc_value = create_py_exception(py, "KeyError", "key")
                    .expect("exception construction should succeed");
                let exc_type = exc_value.get_type();
                let exc_tb = py.None();
                let tuple =
                    PyTuple::new(py, [exc_type.as_any(), exc_value.as_any(), exc_tb.bind(py)])
                        .expect("tuple creation should succeed");
                should_capture_exc_info(tuple.as_any())
            }
            ExcInfoInput::Integer => {
                let code = c"42";
                let int_val = py
                    .eval(code, None, None)
                    .expect("eval of integer should succeed");
                should_capture_exc_info(&int_val)
            }
        };

        let expected_bool = expected == ExpectedCapture::Capture;
        // `should_capture_exc_info` reports a `PyResult` so a malformed value
        // can raise rather than be silently treated as falsy.
        let captured = result.expect("a well-formed exc_info value must not raise");
        assert_eq!(captured, expected_bool, "{description}");
    });
}

// --------------------------------
// Tests for py_log
// --------------------------------

#[rstest]
#[case::default(None, "hello", "test [INFO] hello", false)]
#[case::disabled(Some(false), "no stack", "test [INFO] no stack", false)]
#[case::enabled(Some(true), "with stack", "test [INFO] with stack", true)]
fn py_log_stack_info_variations(
    #[case] stack_info: Option<bool>,
    #[case] message: &str,
    #[case] expected: &str,
    #[case] includes_stack: bool,
) {
    Python::attach(|py| {
        let logger =
            FemtoLogger::new("test".to_owned()).expect("test logger should be constructible");
        let result = logger
            .py_log(
                py,
                FemtoLevel::Info,
                PyString::new(py, message).as_any(),
                &PyTuple::empty(py),
                "%".to_owned(),
                None,
                stack_info,
                None,
            )
            .expect("py_log should handle stack-info variations");

        if includes_stack {
            assert_output_contains!(result, &[expected, "Stack"]);
        } else {
            assert_eq!(result, Some(expected.to_owned()));
        }
    });
}

#[test]
fn py_log_filtered_by_level() {
    Python::attach(|py| {
        let logger =
            FemtoLogger::new("test".to_owned()).expect("test logger should be constructible");
        logger.set_level(FemtoLevel::Error);
        let result = logger
            .py_log(
                py,
                FemtoLevel::Info,
                PyString::new(py, "ignored").as_any(),
                &PyTuple::empty(py),
                "%".to_owned(),
                None,
                None,
                None,
            )
            .expect("py_log should not fail");
        assert!(
            result.is_none(),
            "Message below level threshold should be filtered"
        );
    });
}

#[rstest]
#[case::exc_info_false(
    PyLogExcInfoInput::BoolFalse,
    "no traceback",
    None,
    "test [ERROR] no traceback"
)]
#[case::exc_info_none(
    PyLogExcInfoInput::PythonNone,
    "no traceback",
    None,
    "test [ERROR] no traceback"
)]
#[case::exception_instance(
    PyLogExcInfoInput::ExceptionInstance { exc_type: "ValueError", exc_msg: "test error" },
    "caught",
    None,
    "test [ERROR] caught\nValueError\ntest error"
)]
#[case::exc_info_and_stack_info(
    PyLogExcInfoInput::ExceptionInstance { exc_type: "ValueError", exc_msg: "combined test" },
    "both",
    Some(true),
    "test [ERROR] both\nValueError\ncombined test\nStack"
)]
fn py_log_exc_info_variation_cases(
    #[case] input: PyLogExcInfoInput,
    #[case] message: &str,
    #[case] stack_info: Option<bool>,
    #[case] expected: &str,
) {
    Python::attach(|py| {
        let logger =
            FemtoLogger::new("test".to_owned()).expect("test logger should be constructible");
        let exc_info: Option<pyo3::Bound<'_, pyo3::PyAny>> = match &input {
            PyLogExcInfoInput::BoolFalse => Some(PyBool::new(py, false).to_owned().into_any()),
            PyLogExcInfoInput::PythonNone => Some(py.None().into_bound(py)),
            PyLogExcInfoInput::ExceptionInstance { exc_type, exc_msg } => Some(
                create_py_exception(py, exc_type, exc_msg)
                    .expect("exception construction should succeed"),
            ),
        };

        let result = logger
            .py_log(
                py,
                FemtoLevel::Error,
                PyString::new(py, message).as_any(),
                &PyTuple::empty(py),
                "%".to_owned(),
                exc_info.as_ref(),
                stack_info,
                None,
            )
            .expect("py_log should succeed");

        // expected contains newline-separated substrings to check
        let expected_parts: Vec<&str> = expected.split('\n').collect();
        if expected_parts.len() == 1 {
            assert_eq!(result, Some(expected.to_owned()));
        } else {
            assert_output_contains!(result, &expected_parts);
        }
    });
}
