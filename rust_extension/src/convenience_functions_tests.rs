//! Unit tests for the Python convenience logging functions.

use super::*;
use crate::handler::FemtoHandlerTrait;
use crate::log_context;
use crate::log_record::RecordMetadata;
use crate::logger::{FemtoLogger, context_drop_diagnostic};
use crate::test_utils::collecting_handler::CollectingHandler;
use crate::test_utils::logging_test_helpers::unique_logger_name as next_logger_name;
use pyo3::types::PyDict;
use rstest::rstest;
use serial_test::serial;
use std::collections::BTreeMap;
use std::sync::Arc;

/// A fixture logger name that keeps test signatures out of the string-heavy band.
///
/// `CodeScene` measures the share of string arguments per module. The logger
/// name is a value the tests pass around rather than free text, so wrapping it
/// keeps the signatures expressive without tripping that threshold.
struct LoggerName(String);

impl LoggerName {
    /// Borrow the name for the logging APIs, which take `&str`.
    fn as_str(&self) -> &str {
        &self.0
    }
}

#[rstest::fixture]
fn unique_logger_name() -> LoggerName {
    LoggerName(next_logger_name())
}

/// Fetch `name`'s logger and attach a fresh [`CollectingHandler`] to it.
///
/// This cannot be an rstest fixture because the logger is GIL-bound, so it is a
/// plain fallible helper invoked from inside `Python::attach`.
fn logger_with_collecting_handler(
    py: Python<'_>,
    name: &str,
) -> PyResult<(Py<FemtoLogger>, Arc<CollectingHandler>)> {
    let logger = manager::get_logger(py, name)?;
    let handler = Arc::new(CollectingHandler::default());
    logger
        .borrow(py)
        .add_handler(handler.clone() as Arc<dyn FemtoHandlerTrait>)?;
    Ok((logger, handler))
}

#[rstest]
#[case::debug(FemtoLevel::Debug, "DEBUG", "debug msg", true)]
#[case::info(FemtoLevel::Info, "INFO", "info msg", false)]
#[case::warn(FemtoLevel::Warn, "WARN", "warn msg", false)]
#[case::error(FemtoLevel::Error, "ERROR", "error msg", false)]
fn log_dispatches_at_specified_level(
    unique_logger_name: LoggerName,
    #[case] level: FemtoLevel,
    #[case] expected_level_str: &str,
    #[case] message: &str,
    #[case] set_debug_level: bool,
) {
    Python::attach(|py| {
        let (logger, handler) = logger_with_collecting_handler(py, unique_logger_name.as_str())
            .expect("logger should be created");
        if set_debug_level {
            logger.borrow(py).set_level(FemtoLevel::Debug);
        }

        let message_obj = pyo3::types::PyString::new(py, message);
        let result = log_at_level(
            py,
            level,
            &MessageRequest {
                message: message_obj.as_any(),
                args: &pyo3::types::PyTuple::empty(py),
                style: crate::message_interpolation::python::MessageStyle::Percent,
            },
            Some(unique_logger_name.as_str()),
        )
        .expect("should not error");
        assert!(result.is_some());
        assert!(logger.borrow(py).flush_handlers());

        let records = handler.collected();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].level_str(), expected_level_str);
        assert_eq!(records[0].message(), message);
    });
}

/// Stays serial because it names the process-wide `root` logger in the global
/// manager's registry, and serial tests call `manager::reset_manager`, which
/// replaces that registry and would drop the handler between attach and log.
#[rstest]
#[serial]
fn default_logger_is_root() {
    Python::attach(|py| {
        let (root, handler) =
            logger_with_collecting_handler(py, "root").expect("root logger should exist");

        let result = log_at_level(
            py,
            FemtoLevel::Info,
            &MessageRequest {
                message: pyo3::types::PyString::new(py, "root msg").as_any(),
                args: &pyo3::types::PyTuple::empty(py),
                style: crate::message_interpolation::python::MessageStyle::Percent,
            },
            None,
        )
        .expect("should not error");
        assert!(result.is_some());
        assert!(root.borrow(py).flush_handlers());

        // Every other test's logger propagates to `root`, so the handler also
        // collects their records while they run in parallel. Count only this
        // test's message, which no other test logs.
        let records: Vec<_> = handler
            .collected()
            .into_iter()
            .filter(|record| record.message() == "root msg")
            .collect();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].logger(), "root");

        root.borrow(py)
            .remove_handler(&(handler.clone() as Arc<dyn FemtoHandlerTrait>));
    });
}

#[rstest]
fn below_threshold_returns_none(unique_logger_name: LoggerName) {
    Python::attach(|py| {
        let _logger =
            manager::get_logger(py, unique_logger_name.as_str()).expect("logger should be created");
        // Default level is INFO, so DEBUG should be filtered out
        let result = log_at_level(
            py,
            FemtoLevel::Debug,
            &MessageRequest {
                message: pyo3::types::PyString::new(py, "filtered").as_any(),
                args: &pyo3::types::PyTuple::empty(py),
                style: crate::message_interpolation::python::MessageStyle::Percent,
            },
            Some(unique_logger_name.as_str()),
        )
        .expect("should not error");
        assert!(result.is_none());
    });
}

#[rstest]
fn source_location_falls_back_gracefully(unique_logger_name: LoggerName) {
    // When called from a pure-Rust context via `Python::attach`, there are
    // no Python frames on the call stack, so `sys._getframe` cannot
    // retrieve source location.  The fallback should produce empty/zero
    // metadata rather than raising an error.
    Python::attach(|py| {
        let (logger, handler) = logger_with_collecting_handler(py, unique_logger_name.as_str())
            .expect("logger should be created");

        let _result = log_at_level(
            py,
            FemtoLevel::Info,
            &MessageRequest {
                message: pyo3::types::PyString::new(py, "located").as_any(),
                args: &pyo3::types::PyTuple::empty(py),
                style: crate::message_interpolation::python::MessageStyle::Percent,
            },
            Some(unique_logger_name.as_str()),
        )
        .expect("should not error");
        assert!(logger.borrow(py).flush_handlers());

        let records = handler.collected();
        assert_eq!(records.len(), 1);
        let meta = records[0].metadata();
        assert_eq!(meta.filename, "", "fallback filename should be empty");
        assert_eq!(meta.line_number, 0, "fallback line number should be zero");
        assert_eq!(meta.module_path, "", "fallback module_path should be empty");
    });
}

#[rstest]
fn module_function_does_not_merge_rust_scoped_context(unique_logger_name: LoggerName) {
    Python::attach(|py| {
        let (logger, handler) = logger_with_collecting_handler(py, unique_logger_name.as_str())
            .expect("logger should be created");
        let _guard = log_context::push_log_context([("request_id", "rust-request")])
            .expect("context push should succeed");

        let result = log_at_level(
            py,
            FemtoLevel::Info,
            &MessageRequest {
                message: pyo3::types::PyString::new(py, "module function").as_any(),
                args: &pyo3::types::PyTuple::empty(py),
                style: crate::message_interpolation::python::MessageStyle::Percent,
            },
            Some(unique_logger_name.as_str()),
        )
        .expect("module logging should not fail");
        assert!(result.is_some());
        assert!(logger.borrow(py).flush_handlers());

        let records = handler.collected();
        assert_eq!(records.len(), 1);
        assert!(!records[0].metadata().key_values.contains_key("request_id"));
    });
}

#[rstest]
fn context_rejects_invalid_value_type() {
    Python::attach(|py| {
        let ctx = PyDict::new(py);
        ctx.set_item("bad", PyDict::new(py))
            .expect("set nested dict value");
        let err = py_validate_log_context(&ctx).expect_err("nested dict should be rejected");
        assert!(
            err.to_string()
                .contains("context values must be str, int, float, bool, or None"),
            "unexpected error: {err}"
        );
    });
}

#[rstest]
fn invalid_merged_context_drops_record(unique_logger_name: LoggerName) {
    Python::attach(|py| {
        let (logger, handler) = logger_with_collecting_handler(py, unique_logger_name.as_str())
            .expect("logger should be created");

        let mut invalid_key_values = BTreeMap::new();
        invalid_key_values.insert(String::from("oversize"), "x".repeat(1_025));
        let metadata = RecordMetadata {
            key_values: invalid_key_values,
            ..Default::default()
        };
        let result = logger
            .borrow(py)
            .log_with_metadata(FemtoLevel::Info, "should drop", metadata);

        assert!(
            result.is_none(),
            "invalid merged context should drop record"
        );
        assert!(logger.borrow(py).flush_handlers());
        assert!(
            handler.collected().is_empty(),
            "no records should be emitted when context merge fails"
        );
        assert_eq!(logger.borrow(py).get_context_dropped(), 1);
        assert_eq!(logger.borrow(py).get_dropped(), 0);

        log_context::clear_log_context_for_test();
    });
}

#[rstest]
fn invalid_merged_context_is_dropped_and_counted(unique_logger_name: LoggerName) {
    Python::attach(|py| {
        let (logger, handler) = logger_with_collecting_handler(py, unique_logger_name.as_str())
            .expect("logger should be created");

        let mut invalid_key_values = BTreeMap::new();
        invalid_key_values.insert(String::from("oversize"), "x".repeat(1_025));
        let metadata = RecordMetadata {
            key_values: invalid_key_values.clone(),
            ..Default::default()
        };
        let result = logger
            .borrow(py)
            .log_with_metadata(FemtoLevel::Info, "should drop", metadata);

        assert!(
            result.is_none(),
            "invalid merged context should drop record"
        );
        // The diagnostic goes to the process's stderr descriptor, which
        // redirecting Python's `sys.stderr` cannot observe. The count proves
        // the reporting arm ran; `report_context_drop_tests` pins the exact
        // bytes it writes through an injected writer.
        assert_eq!(
            logger.borrow(py).get_context_dropped(),
            1,
            "the invalid context must be counted as a drop",
        );
        let error = log_context::merge_context_values(&invalid_key_values)
            .expect_err("the oversize value must be refused");
        let diagnostic = context_drop_diagnostic(&error);
        assert!(
            diagnostic.contains("dropping record due to invalid context payload"),
            "the drop diagnostic must name the fault, got {diagnostic:?}",
        );
        assert_eq!(logger.borrow(py).get_dropped(), 0);
        assert!(logger.borrow(py).flush_handlers());
        assert!(
            handler.collected().is_empty(),
            "no records should be emitted when context merge fails"
        );

        log_context::clear_log_context_for_test();
    });
}

mod signature_pin {
    //! Pins the production `FemtoLogger::py_log` Rust signature.
    //!
    //! The external trybuild fixture mirrors the Python-visible signature; this
    //! in-crate pin names the production binding itself, so a parameter-order
    //! or type drift fails here even when trybuild is not run.

    use super::*;
    use crate::level::FemtoLevel;

    /// The exact Rust signature of the production logger binding.
    type PyLogFn = fn(
        &FemtoLogger,
        Python<'_>,
        FemtoLevel,
        &Bound<'_, pyo3::types::PyAny>,
        &Bound<'_, pyo3::types::PyTuple>,
        &str,
        Option<&Bound<'_, pyo3::types::PyAny>>,
        Option<bool>,
        Option<&Bound<'_, pyo3::types::PyAny>>,
    ) -> PyResult<Option<String>>;

    #[test]
    fn py_log_signature_pin() {
        let _pin: PyLogFn = FemtoLogger::py_log;
    }
}

mod message_call_validation {
    //! Tests for the message-call validation shared by every feature lane.

    use super::*;
    use crate::logger::convenience_methods::validate_message_call;
    use crate::message_style::MessageStyle;
    use pyo3::exceptions::{PyNotImplementedError, PyTypeError, PyValueError};
    use pyo3::types::{PyDict, PyString, PyTuple};

    /// A build without the boundary rejects what it cannot honour.
    #[test]
    fn unsupported_message_calls_are_rejected() {
        Python::attach(|py| {
            let empty = PyTuple::empty(py);
            let args = PyTuple::new(py, [1_i64]).expect("tuple should be created");
            let exc_info = PyString::new(py, "traceback");
            let extra = PyDict::new(py);

            let args_error = validate_message_call("%", &args, None, None, None, false)
                .expect_err("message arguments must be rejected");
            assert!(args_error.is_instance_of::<PyTypeError>(py));

            let style_error = validate_message_call("!", &empty, None, None, None, false)
                .expect_err("an invalid selector must be rejected");
            assert!(style_error.is_instance_of::<PyValueError>(py));

            let cases = [
                (Some(exc_info.as_any()), None, None),
                (None, Some(true), None),
                (None, None, Some(extra.as_any())),
            ];
            for (exc, stack, extra_map) in cases {
                let error = validate_message_call("%", &empty, exc, stack, extra_map, false)
                    .expect_err("unsupported capture options must be rejected");
                assert!(error.is_instance_of::<PyNotImplementedError>(py));
            }
        });
    }

    /// With the boundary compiled in, the selector is the only early check.
    #[test]
    fn supported_message_calls_keep_their_selector() {
        Python::attach(|py| {
            let empty = PyTuple::empty(py);
            let args = PyTuple::new(py, [1_i64]).expect("tuple should be created");
            assert_eq!(
                validate_message_call("%", &empty, None, None, None, true)
                    .expect("percent is supported"),
                MessageStyle::Percent
            );
            assert_eq!(
                validate_message_call("{", &empty, None, None, None, true)
                    .expect("brace is supported"),
                MessageStyle::Brace
            );
            assert_eq!(
                validate_message_call("%", &args, None, None, None, true)
                    .expect("arguments are supported"),
                MessageStyle::Percent
            );
        });
    }
}
