//! FemtoLogging Python bindings and public re-exports.
//!
//! This module wires up PyO3 classes and functions exposed to Python and
//! re-exports Rust types used by the Python layer.

// The panic-style policy is written for production paths. Test code asserts
// fixtures instead of reporting them, indexes data its own setup just sized,
// and returns `Result` from tests that still assert: `clippy.toml`'s
// `allow-expect-in-tests` covers `#[test]` bodies, but not the helper
// functions and test-only modules that make up most of this crate's unit
// tests. One crate-level expectation, active only for the non-Loom test
// compilation, states that policy once. The ordinary library and Loom builds
// still enforce every lint, so a production path that gains an `expect()` or
// an unchecked index still fails its lane.
#![cfg_attr(
    all(test, not(loom)),
    expect(
        clippy::expect_used,
        clippy::unwrap_used,
        clippy::indexing_slicing,
        clippy::string_slice,
        clippy::missing_assert_message,
        clippy::panic_in_result_fn,
        clippy::needless_pass_by_value,
        clippy::integer_division,
        clippy::integer_division_remainder_used,
        clippy::big_endian_bytes,
        clippy::unreachable,
        reason = "unit-test helpers assert fixtures and index data their own setup sized"
    )
)]
// The Loom test compilation keeps the same policy, minus
// `missing_assert_message`: the unit tests that assert without a message are
// excluded under `--cfg loom`, so expecting that lint there would be an
// unfulfilled expectation.
#![cfg_attr(
    all(test, loom),
    expect(
        clippy::expect_used,
        clippy::unwrap_used,
        clippy::indexing_slicing,
        clippy::string_slice,
        clippy::panic_in_result_fn,
        clippy::needless_pass_by_value,
        clippy::integer_division,
        clippy::integer_division_remainder_used,
        clippy::big_endian_bytes,
        clippy::unreachable,
        reason = "Loom test helpers assert fixtures and index data their own setup sized"
    )
)]

use pyo3::prelude::*;

// Core modules (always compiled)
mod config;
pub mod exception_schema;
mod filters;
mod formatter;
pub mod frame_filter;
mod handler;
mod handlers;
mod http_handler;
mod level;
mod log_context;
mod log_record;
mod logger;
mod monotonic_clock;
mod shutdown_ack;
mod shutdown_signal;
mod socket_handler;
mod stream_handler;
mod sync;

// Feature-gated shutdown visibility: the heavy Loom lane schedules the
// completion signal directly, which the ordinary API never returns.
#[cfg(feature = "test-util")]
#[doc(hidden)]
pub mod shutdown;
#[cfg(not(feature = "test-util"))]
mod shutdown;

// Feature-gated manager visibility
#[cfg(feature = "test-util")]
pub mod manager;
#[cfg(not(feature = "test-util"))]
mod manager;
#[cfg(feature = "test-util")]
pub mod rate_limited_warner;
#[cfg(not(feature = "test-util"))]
mod rate_limited_warner;

// Logging macros (always compiled for Rust callers)
mod logging_macros;

// Python-only modules
#[cfg(feature = "python")]
mod convenience_functions;
#[cfg(feature = "python")]
mod file_config;
#[cfg(feature = "python")]
mod frame_filter_py;
// Test-only record of Python threads running while a Python-facing wait has
// the interpreter detached, so the GIL regression tests can measure the wait.
#[cfg(all(feature = "python", feature = "test-util"))]
mod gil_release_test;
#[cfg(feature = "python")]
mod macros;
#[cfg(feature = "python")]
mod py_detach;
#[cfg(feature = "python")]
mod python;
#[cfg(feature = "python")]
mod python_context;
#[cfg(feature = "python")]
mod python_module;
#[cfg(feature = "python")]
pub(crate) mod traceback_capture;

// Feature-gated log-compat module
#[cfg(all(feature = "python", feature = "log-compat"))]
mod log_compat;
#[cfg(all(feature = "python", feature = "tracing-compat"))]
pub mod tracing_compat;

// Test modules
#[cfg(test)]
mod test_utils;
#[cfg(all(test, feature = "python"))]
mod traceback_capture_argument_repr_tests;
#[cfg(all(test, feature = "python"))]
mod traceback_capture_budget_tests;
#[cfg(all(test, feature = "python"))]
mod traceback_capture_container_tests;
#[cfg(all(test, feature = "python"))]
mod traceback_capture_containment_tests;
#[cfg(all(test, feature = "python"))]
mod traceback_capture_frame_tests;
#[cfg(all(test, feature = "python"))]
mod traceback_capture_graceful_degradation_tests;
#[cfg(all(test, feature = "python"))]
mod traceback_capture_group_scan_tests;
#[cfg(all(test, feature = "python"))]
mod traceback_capture_group_tests;
#[cfg(all(test, feature = "python"))]
mod traceback_capture_limits_tests;
#[cfg(all(test, feature = "python"))]
mod traceback_capture_note_tests;
#[cfg(test)]
mod traceback_capture_property_tests;
#[cfg(all(test, feature = "python"))]
mod traceback_capture_stack_limits_tests;
#[cfg(all(test, feature = "python"))]
mod traceback_capture_tests;

// Re-exports: configuration builders
pub use config::{ConfigBuilder, FormatterBuilder, HandlerBuilder, LoggerConfigBuilder};
#[cfg(feature = "python")]
pub use config::{LoggerMutationBuilder, RuntimeConfigBuilder};

// Re-exports: filter types (FilterBuildErrorPy is Python-only)
#[cfg(feature = "python")]
pub use filters::FilterBuildErrorPy;
#[cfg(feature = "python")]
pub use filters::PythonCallbackFilterBuilder;
pub use filters::{
    FemtoFilter, FilterBuildError, FilterBuilderTrait, LevelFilterBuilder, NameFilterBuilder,
};

/// Re-export exception schema types.
pub use exception_schema::{
    EXCEPTION_SCHEMA_VERSION, ExceptionPayload, MAX_EXCEPTION_PAYLOAD_DEPTH,
    MAX_EXCEPTION_PAYLOAD_NODES, MIN_EXCEPTION_SCHEMA_VERSION, PayloadTruncation,
    SchemaVersionError, SchemaVersioned, StackFrame, StackTracePayload, validate_schema_version,
};
/// Re-export formatter types and payload output limits.
pub use formatter::{
    DefaultFormatter, ExceptionFormat, FemtoFormatter, MAX_EXCEPTION_FORMAT_BYTES,
    MAX_EXCEPTION_FORMAT_DEPTH,
};
/// Re-export the base handler trait, wrapper, and flush deadline context.
pub use handler::{FemtoHandler, FemtoHandlerTrait, FlushContext, HandlerError};
/// Test-only file-handler construction seam.
///
/// Re-exported at the crate root only for unit tests and builds that opt in to
/// `test-util`, so the default Rust API never names it.
#[cfg(any(test, feature = "test-util"))]
pub use handlers::file::TestConfig;
/// Re-export handler builders and errors.
pub use handlers::{
    FemtoRotatingFileHandler, FemtoTimedRotatingFileHandler, FileHandlerBuilder,
    HTTPHandlerBuilder, HandlerBuilderTrait, HandlerConfigError, HandlerIOError,
    RotatingFileHandlerBuilder, SocketHandlerBuilder, StreamHandlerBuilder,
    TimedRotatingFileHandlerBuilder,
    file::{FemtoFileHandler, HandlerConfig, OverflowPolicy},
};
#[cfg(feature = "python")]
pub use handlers::{HandlerOptions, TIMED_ROTATION_VALIDATION_MSG, TimedHandlerOptions};
/// Re-export HTTP handler types.
pub use http_handler::{
    AuthConfig, FemtoHTTPHandler, HTTPHandlerConfig, HTTPMethod, SerializationFormat,
};
/// Re-export logging levels.
pub use level::FemtoLevel;
#[cfg(all(feature = "log-compat", feature = "test-util"))]
#[doc(hidden)]
pub use log_compat::{FemtoLogAdapter, install_global_logger};
pub use log_context::{
    LogContextError, LogContextGuard, pop_log_context, push_log_context, push_log_context_map,
    with_log_context,
};
/// Re-export log record types.
pub use log_record::{FemtoLogRecord, RecordMetadata};
/// Re-export the logger, its queued-record handle, and the pool-start error.
pub use logger::{DispatcherError, FemtoLogger, QueuedRecord};
#[cfg(all(feature = "log-compat", feature = "test-util"))]
#[doc(hidden)]
pub use manager::get_logger as get_logger_for_log_compat;
use manager::{get_logger as manager_get_logger, reset_manager};
/// Re-export the clock seam `FlushContext::with_clock` accepts.
pub use monotonic_clock::{MonotonicClock, SharedClock};
pub use socket_handler::{
    BackoffPolicy, FemtoSocketHandler, SocketHandlerConfig, SocketTransport, TcpTransport,
    TlsOptions, UnixTransport,
};
/// Expose the count of stream-handler calls currently waiting, for tests that
/// must synchronise on the wait itself rather than on elapsed time.
#[cfg(feature = "test-util")]
pub use stream_handler::waiting_count as stream_waiter_count;
/// Re-export stream handler and config.
pub use stream_handler::{FemtoStreamHandler, HandlerConfig as StreamHandlerConfig};
#[cfg(all(feature = "python", feature = "tracing-compat"))]
pub use tracing_compat::{FemtoTracingLayer, layer as tracing_layer};

/// Return a static greeting. Exposed to Python for sanity checks.
///
/// # Returns
///
/// A static string slice containing the greeting.
///
/// # Examples
///
/// ```rust,ignore
/// assert_eq!(crate::hello(), "hello from Rust");
/// ```
#[pyfunction]
fn hello() -> &'static str {
    "hello from Rust"
}

mod py_api {
    //! Python-facing helper functions that bridge to the Rust manager.

    use super::*;

    /// Get or create a [`FemtoLogger`] identified by `name`.
    ///
    /// # Parameters
    ///
    /// - `py`: Python GIL token for creating Python objects.
    /// - `name`: Logger name. It must not be empty, start or end with '.',
    ///   contain consecutive dots, exceed 255 UTF-8 bytes or 32 dot-separated
    ///   segments, or contain a control character (including the Unicode line
    ///   and paragraph separators). The bounds apply because every distinct
    ///   name is retained for the life of the process.
    ///
    /// # Returns
    ///
    /// A reference-counted Python object wrapping the logger. Returns the
    /// existing logger when one with the same name has already been created.
    /// A dotted name registers its missing ancestors too, so a logger's parent
    /// is always present and parent propagation has something to resolve.
    ///
    /// # Errors
    ///
    /// Returns [`PyValueError`](pyo3::exceptions::PyValueError) when the logger
    /// name violates the validation rules described above.
    ///
    /// Returns [`PyRuntimeError`](pyo3::exceptions::PyRuntimeError) when the
    /// logger cannot be created although the name is valid: the process-wide
    /// dispatch pool could not start its threads, or the registry is at its
    /// cap of [`MAX_LOGGERS`](crate::manager::MAX_LOGGERS) distinct names and
    /// this one — together with any missing ancestor — does not fit. Neither is
    /// permanent: a later call can succeed once threads are available, and the
    /// cap is a refusal to grow rather than a failure of the request.
    ///
    /// # Examples
    ///
    /// ```rust,ignore
    /// # use pyo3::Python;
    /// Python::attach(|py| {
    ///     let first = crate::get_logger(py, "example").unwrap();
    ///     let second = crate::get_logger(py, "example").unwrap();
    ///     assert!(first.as_ref(py).is(second.as_ref(py)));
    /// });
    /// ```
    #[pyfunction]
    pub(crate) fn get_logger(py: Python<'_>, name: &str) -> PyResult<Py<FemtoLogger>> {
        manager_get_logger(py, name)
    }

    /// Reset the global logging manager state, clearing all registered loggers and
    /// handlers.
    ///
    /// Intended for tests; not thread-safe.
    ///
    /// # Examples
    ///
    /// ```rust,ignore
    /// # use pyo3::Python;
    /// Python::attach(|py| {
    ///     let before = crate::get_logger(py, "example").unwrap();
    ///     crate::reset_manager_py();
    ///     let after = crate::get_logger(py, "example").unwrap();
    ///     assert!(!before.as_ref(py).is(after.as_ref(py)));
    /// });
    /// ```
    #[pyfunction]
    pub(crate) fn reset_manager_py() {
        reset_manager();
    }

    /// Return runtime attachment identifiers for the named logger.
    ///
    /// Intended for tests validating manager snapshots. The hook exists only
    /// when both the Python bindings and `test-util` are enabled.
    #[cfg(all(feature = "python", feature = "test-util"))]
    #[pyfunction]
    pub(crate) fn runtime_attachment_state_for_test(
        name: &str,
    ) -> Option<(Vec<String>, Vec<String>)> {
        manager::snapshot_runtime_state()
            .logger_states
            .get(name)
            .map(|state| (state.handler_ids().to_vec(), state.filter_ids().to_vec()))
    }
}

#[cfg(all(feature = "python", feature = "test-util"))]
use py_api::runtime_attachment_state_for_test;
use py_api::{get_logger, reset_manager_py};

/// Initialize the `_femtologging_rs` Python extension module.
///
/// # Parameters
///
/// - `m`: The Python module to populate with classes, functions, and
///   constants.
///
/// # Errors
///
/// Returns an error if any class or function registration fails.
///
/// # Examples
///
/// ```rust,ignore
/// # use pyo3::{types::PyModule, Python};
/// Python::attach(|py| {
///     let module = PyModule::new(py, "_femtologging_rs").unwrap();
///     crate::_femtologging_rs(&module).unwrap();
///     assert!(module.hasattr("FemtoLogger").unwrap());
/// });
/// ```
#[pymodule]
fn _femtologging_rs(m: &Bound<'_, PyModule>) -> PyResult<()> {
    register_core_bindings(m)?;
    #[cfg(feature = "python")]
    register_optional_bindings(m)?;
    Ok(())
}

/// Register the classes and functions every build exposes.
fn register_core_bindings(m: &Bound<'_, PyModule>) -> PyResult<()> {
    register_core_classes(m)?;
    register_core_functions(m)
}

/// Register the logger, handler, and error types every build exposes.
fn register_core_classes(m: &Bound<'_, PyModule>) -> PyResult<()> {
    register_core_types(m)?;
    register_core_errors(m)
}

/// Register the logger and handler classes.
fn register_core_types(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<FemtoLogger>()?;
    m.add_class::<FemtoHandler>()?;
    m.add_class::<FemtoStreamHandler>()?;
    m.add_class::<FemtoFileHandler>()?;
    Ok(())
}

/// Register the module exceptions and the schema version constant.
fn register_core_errors(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add(
        "HandlerConfigError",
        m.py().get_type::<HandlerConfigError>(),
    )?;
    m.add("HandlerIOError", m.py().get_type::<HandlerIOError>())?;
    m.add("EXCEPTION_SCHEMA_VERSION", EXCEPTION_SCHEMA_VERSION)?;
    Ok(())
}

/// Register the module-level functions every build exposes.
fn register_core_functions(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(hello, m)?)?;
    m.add_function(wrap_pyfunction!(get_logger, m)?)?;
    m.add_function(wrap_pyfunction!(reset_manager_py, m)?)?;
    #[cfg(all(feature = "python", feature = "test-util"))]
    m.add_function(wrap_pyfunction!(runtime_attachment_state_for_test, m)?)?;
    Ok(())
}

/// Register the bindings that feature-gated Python modules contribute.
#[cfg(feature = "python")]
fn register_optional_bindings(m: &Bound<'_, PyModule>) -> PyResult<()> {
    // Python-only classes, builders, and functions
    python_module::register_python_bindings(m)?;

    // Log-compat functions (requires both python and log-compat features)
    #[cfg(feature = "log-compat")]
    python_module::register_log_compat_functions(m)?;
    #[cfg(feature = "tracing-compat")]
    python_module::register_tracing_compat_functions(m)?;
    Ok(())
}

// Tests are now in python_module.rs when the python feature is enabled.
