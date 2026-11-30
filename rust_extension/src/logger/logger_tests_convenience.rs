//! Tests for convenience logging methods and `isEnabledFor`.

use super::*;
use crate::handler::FemtoHandlerTrait;
use crate::log_context;
use crate::test_utils::collecting_handler::CollectingHandler;
use pyo3::Python;
use pyo3::types::{PyBool, PyString, PyTuple};
use rstest::rstest;
use std::sync::Arc;

/// Dispatch to the named convenience method on `FemtoLogger`.
///
/// Centralizes the method-name-to-function mapping so parameterised
/// tests avoid duplicating the five-way match.
fn call_py_log_method(
    logger: &FemtoLogger,
    py: Python<'_>,
    method_name: &str,
    message: &str,
) -> PyResult<Option<String>> {
    match method_name {
        "py_debug" => logger.py_debug(
            py,
            PyString::new(py, message).as_any(),
            &PyTuple::empty(py),
            "%".to_owned(),
            None,
            None,
            None,
        ),
        "py_info" => logger.py_info(
            py,
            PyString::new(py, message).as_any(),
            &PyTuple::empty(py),
            "%".to_owned(),
            None,
            None,
            None,
        ),
        "py_warning" => logger.py_warning(
            py,
            PyString::new(py, message).as_any(),
            &PyTuple::empty(py),
            "%".to_owned(),
            None,
            None,
            None,
        ),
        "py_error" => logger.py_error(
            py,
            PyString::new(py, message).as_any(),
            &PyTuple::empty(py),
            "%".to_owned(),
            None,
            None,
            None,
        ),
        "py_critical" => logger.py_critical(
            py,
            PyString::new(py, message).as_any(),
            &PyTuple::empty(py),
            "%".to_owned(),
            None,
            None,
            None,
        ),
        // Only the names the parameterised cases supply reach this dispatch;
        // an unknown one is reported as an error so a typo fails the case
        // rather than terminating the test process.
        _ => Err(pyo3::exceptions::PyValueError::new_err(format!(
            "unknown convenience method: {method_name}"
        ))),
    }
}

#[test]
fn is_enabled_for_respects_logger_level() {
    let logger = FemtoLogger::new("test".to_owned()).expect("test logger should be constructible");
    logger.set_level(FemtoLevel::Warn);
    assert!(!logger.is_enabled_for(FemtoLevel::Debug));
    assert!(!logger.is_enabled_for(FemtoLevel::Info));
    assert!(logger.is_enabled_for(FemtoLevel::Warn));
    assert!(logger.is_enabled_for(FemtoLevel::Error));
    assert!(logger.is_enabled_for(FemtoLevel::Critical));
}

#[test]
fn py_is_enabled_for_mirrors_internal_method() {
    Python::attach(|_py| {
        let logger =
            FemtoLogger::new("test".to_owned()).expect("test logger should be constructible");
        logger.set_level(FemtoLevel::Error);
        assert!(!logger.py_is_enabled_for(FemtoLevel::Info));
        assert!(logger.py_is_enabled_for(FemtoLevel::Error));
        assert!(logger.py_is_enabled_for(FemtoLevel::Critical));
    });
}

#[rstest]
#[case::debug("py_debug", "test [DEBUG] hello")]
#[case::info("py_info", "test [INFO] hello")]
#[case::warning("py_warning", "test [WARN] hello")]
#[case::error("py_error", "test [ERROR] hello")]
#[case::critical("py_critical", "test [CRITICAL] hello")]
fn convenience_method_logs_at_correct_level(#[case] method_name: &str, #[case] expected: &str) {
    Python::attach(|py| {
        let logger =
            FemtoLogger::new("test".to_owned()).expect("test logger should be constructible");
        logger.set_level(FemtoLevel::Trace);
        let result = call_py_log_method(&logger, py, method_name, "hello")
            .expect("convenience method should not fail");
        assert_eq!(result, Some(expected.to_owned()));
    });
}

#[rstest]
#[case::debug("py_debug", false)]
#[case::info("py_info", false)]
#[case::warning("py_warning", false)]
#[case::error("py_error", true)]
#[case::critical("py_critical", true)]
fn convenience_methods_respect_level_filtering(
    #[case] method_name: &str,
    #[case] should_emit: bool,
) {
    Python::attach(|py| {
        let logger =
            FemtoLogger::new("test".to_owned()).expect("test logger should be constructible");
        logger.set_level(FemtoLevel::Error);
        let result =
            call_py_log_method(&logger, py, method_name, "filtered").expect("should not fail");
        assert_eq!(
            result.is_some(),
            should_emit,
            "{method_name} with level=Error should{}emit",
            if should_emit { " " } else { " not " }
        );
    });
}

#[test]
fn exception_omitted_exc_info_defaults_to_true() {
    // Omitted exc_info (Rust None) should default to auto-capture (True).
    // With no active Python exception the output is a plain ERROR message
    // (capture finds nothing to attach).
    Python::attach(|py| {
        let logger =
            FemtoLogger::new("test".to_owned()).expect("test logger should be constructible");
        let result = logger
            .py_exception_impl(
                py,
                PyString::new(py, "no active exc").as_any(),
                &PyTuple::empty(py),
                "%".to_owned(),
                None,
                None,
            )
            .expect("exception() with omitted exc_info should not fail");
        assert_eq!(result, Some("test [ERROR] no active exc".to_owned()));
    });
}

#[test]
fn exception_with_explicit_exc_info_false() {
    Python::attach(|py| {
        let logger =
            FemtoLogger::new("test".to_owned()).expect("test logger should be constructible");
        let false_val = PyBool::new(py, false).to_owned().into_any();
        let result = logger
            .py_exception_impl(
                py,
                PyString::new(py, "no capture").as_any(),
                &PyTuple::empty(py),
                "%".to_owned(),
                Some(&false_val.as_borrowed()),
                None,
            )
            .expect("exception(exc_info=False) should not fail");
        assert_eq!(result, Some("test [ERROR] no capture".to_owned()));
    });
}

#[test]
fn exception_with_explicit_python_none_suppresses_capture() {
    // Passing an actual Python None bound object for exc_info (as opposed
    // to Rust None meaning "omitted") should suppress exception capture.
    // This path is only reachable from Rust tests — in Python, PyO3 maps
    // both omitted and explicit None to Rust None.
    Python::attach(|py| {
        let logger =
            FemtoLogger::new("test".to_owned()).expect("test logger should be constructible");
        let none_val = py.None().into_bound(py).into_any();
        let result = logger
            .py_exception_impl(
                py,
                PyString::new(py, "none passed").as_any(),
                &PyTuple::empty(py),
                "%".to_owned(),
                Some(&none_val.as_borrowed()),
                None,
            )
            .expect("exception(exc_info=<Python None>) should not fail");
        assert_eq!(result, Some("test [ERROR] none passed".to_owned()));
    });
}

#[rstest]
fn convenience_methods_do_not_merge_rust_scoped_context() {
    Python::attach(|py| {
        log_context::clear_log_context_for_test();
        let logger =
            FemtoLogger::new("test".to_owned()).expect("test logger should be constructible");
        logger.set_level(FemtoLevel::Info);
        let handler = Arc::new(CollectingHandler::default());
        logger
            .add_handler(handler.clone() as Arc<dyn FemtoHandlerTrait>)
            .expect("native collecting handler should register");

        let _guard = log_context::push_log_context([("request_id", "123")])
            .expect("context push should succeed");
        let result = logger
            .py_info(
                py,
                PyString::new(py, "message").as_any(),
                &PyTuple::empty(py),
                "%".to_owned(),
                None,
                None,
                None,
            )
            .expect("py_info should not fail");
        assert!(result.is_some());
        assert!(logger.flush_handlers());

        let records = handler.collected();
        assert_eq!(records.len(), 1);
        let record = records.first().expect("one record should be collected");
        let key_values = &record.metadata().key_values;
        assert!(!key_values.contains_key("request_id"));
    });
}
