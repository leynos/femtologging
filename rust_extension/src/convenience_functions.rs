//! Module-level logging convenience functions for Python callers.
//!
//! Provides `debug`, `info`, `warn`, and `error` functions that mirror
//! Python's `logging.debug()`, `logging.info()`, etc. Each function uses the
//! root logger by default and captures the Python caller's source location
//! (filename, line number, module name) into the log record's metadata.

use pyo3::PyAny;
use pyo3::prelude::*;
use pyo3::types::PyTuple;

use crate::level::FemtoLevel;
use crate::log_context;
use crate::log_record::RecordMetadata;
use crate::logger::producer::boundary::{
    MessageCall, PreparedContext, prepare_context, prepare_exc_info,
};
use crate::manager;
use crate::message_interpolation::python::MessageStyle;

/// Default logger name used when the caller does not specify one.
const DEFAULT_LOGGER_NAME: &str = "root";

/// Extract the Python caller's source location from the call stack.
///
/// Calls `sys._getframe(depth)` to retrieve the caller's frame, then
/// reads `f_code.co_filename`, `f_lineno`, and `f_globals['__name__']`.
/// Falls back to empty strings and zero line number if frame
/// inspection fails (e.g., on non-CPython interpreters).
fn capture_python_caller(py: Python<'_>, depth: i32) -> RecordMetadata {
    let (filename, lineno, module_name) =
        extract_frame_info(py, depth).unwrap_or_else(|_| (String::new(), 0, String::new()));

    RecordMetadata {
        module_path: module_name,
        filename,
        line_number: lineno,
        ..Default::default()
    }
}

/// Attempt to extract frame info from the Python call stack.
///
/// Returns a tuple of `(filename, line_number, module_name)`.
/// The module name is read from `frame.f_globals['__name__']`; if the
/// key is absent (e.g., in embedded contexts) it falls back to an
/// empty string rather than aborting the entire extraction.
fn extract_frame_info(py: Python<'_>, depth: i32) -> PyResult<(String, u32, String)> {
    let sys = py.import("sys")?;
    let frame = sys.call_method1("_getframe", (depth,))?;
    let code = frame.getattr("f_code")?;
    let filename: String = code.getattr("co_filename")?.extract()?;
    let lineno: u32 = frame.getattr("f_lineno")?.extract()?;
    let module_name: String = frame
        .getattr("f_globals")?
        .get_item("__name__")
        .and_then(|v| v.extract())
        .unwrap_or_default();
    Ok((filename, lineno, module_name))
}

/// One module-level call's message, its variadic tuple, and its style.
///
/// Grouping them keeps [`log_at_level`] within the repository's
/// argument-count limits, matching the logger binding's `MessageCall`.
struct MessageRequest<'a, 'py> {
    /// The message object, borrowed from the caller's frame.
    message: &'a Bound<'py, PyAny>,
    /// The variadic positional arguments.
    args: &'a Bound<'py, PyTuple>,
    /// The resolved interpolation style.
    style: MessageStyle,
}

/// Shared implementation for all convenience logging functions.
///
/// Resolves the target logger, applies the level gate, then captures the
/// caller's source location and materializes the message. The gate precedes
/// both because a rejected call must not pay for frame inspection or message
/// conversion. Location capture still reads the caller's frame, so the
/// reported pathname and line number are the user's call site.
fn log_at_level(
    py: Python<'_>,
    level: FemtoLevel,
    request: &MessageRequest<'_, '_>,
    name: Option<&str>,
) -> PyResult<Option<String>> {
    let logger_name = name.unwrap_or(DEFAULT_LOGGER_NAME);
    let logger = manager::get_logger(py, logger_name)?;
    let mut metadata = prepare_context(py, None)?;
    let logger_ref = logger.borrow(py);
    if logger_ref.refuse_if_disabled() || !logger_ref.is_enabled_for(level) {
        return Ok(None);
    }
    // CPython gives C functions no frame object, so `_getframe(0)` from inside
    // this pyfunction is already the Python caller's frame; depth 1 would skip
    // to the caller's caller. Capture runs after the gate so a rejected call
    // pays no frame inspection, and the context fields merged above are carried
    // alongside the location.
    let caller = capture_python_caller(py, 0);
    metadata.module_path = caller.module_path;
    metadata.filename = caller.filename;
    metadata.line_number = caller.line_number;
    let capture_exc = prepare_exc_info(py, None)?;
    let context = PreparedContext {
        metadata,
        exc_info: capture_exc,
        stack_info: Some(false),
    };
    let call = MessageCall {
        level,
        message: request.message,
        args: request.args,
        style: request.style,
    };
    logger_ref.py_log_with_boundary(py, &call, context)
}

/// Validate a Python task-local logging context before it becomes active.
#[pyfunction(name = "_validate_log_context", signature = (context), text_signature = "(context)")]
pub(crate) fn py_validate_log_context(context: &Bound<'_, PyAny>) -> PyResult<()> {
    log_context::validate_python_context(context)
}

/// Generate one module-level logging function that delegates to
/// [`log_at_level`].
///
/// Each function has its own doc comment, but its body is identical: resolve
/// the style, then hand the call to the shared gate-and-materialize path. The
/// macro keeps the four public functions from drifting apart and keeps the
/// module free of copy-pasted bodies.
macro_rules! module_log_function {
    ($fn_name:ident, $py_name:literal, $level:expr, $doc:expr) => {
        #[doc = $doc]
        #[pyfunction]
        #[pyo3(
                            name = $py_name,
                            signature = (message, /, *args, message_style = "%", name = None),
                            text_signature = "(message, /, *args, message_style='%', name=None)"
                        )]
        // @codescene(disable:"Excess Number of Function Arguments") the
        // parameters are the public Python signature; grouping them would
        // change the API.
        pub(crate) fn $fn_name(
            py: Python<'_>,
            message: &Bound<'_, PyAny>,
            args: &Bound<'_, PyTuple>,
            message_style: &str,
            name: Option<&str>,
        ) -> PyResult<Option<String>> {
            let style = MessageStyle::from_name(message_style)?;
            log_at_level(
                py,
                $level,
                &MessageRequest {
                    message,
                    args,
                    style,
                },
                name,
            )
        }
    };
}

module_log_function!(
    py_debug,
    "debug",
    FemtoLevel::Debug,
    concat!(
        "Log a message at DEBUG level.\n",
        "\n",
        "Uses the root logger by default. Pass `name` to target a specific logger.\n",
        "\n",
        "Parameters\n",
        "----------\n",
        "message : str\n",
        "    The log message.\n",
        "name : str, optional\n",
        "    Logger name. Defaults to \"root\".\n",
        "\n",
        "Returns\n",
        "-------\n",
        "str or None\n",
        "    The formatted message if the record passed level and filter checks,\n",
        "    otherwise None.\n",
        "\n",
        "Examples\n",
        "--------\n",
        "```python\n",
        "import femtologging\n",
        "femtologging.debug(\"entering request handler\")\n",
        "femtologging.debug(\"query executed\", name=\"db\")\n",
        "```\n"
    )
);

module_log_function!(
    py_info,
    "info",
    FemtoLevel::Info,
    concat!(
        "Log a message at INFO level.\n",
        "\n",
        "Uses the root logger by default. Pass `name` to target a specific logger.\n",
        "\n",
        "Parameters\n",
        "----------\n",
        "message : str\n",
        "    The log message.\n",
        "name : str, optional\n",
        "    Logger name. Defaults to \"root\".\n",
        "\n",
        "Returns\n",
        "-------\n",
        "str or None\n",
        "    The formatted message if the record passed level and filter checks,\n",
        "    otherwise None.\n",
        "\n",
        "Examples\n",
        "--------\n",
        "```python\n",
        "import femtologging\n",
        "femtologging.info(\"server started on port 8080\")\n",
        "```\n"
    )
);

module_log_function!(
    py_warn,
    "warn",
    FemtoLevel::Warn,
    concat!(
        "Log a message at WARN level.\n",
        "\n",
        "Uses the root logger by default. Pass `name` to target a specific logger.\n",
        "\n",
        "Parameters\n",
        "----------\n",
        "message : str\n",
        "    The log message.\n",
        "name : str, optional\n",
        "    Logger name. Defaults to \"root\".\n",
        "\n",
        "Returns\n",
        "-------\n",
        "str or None\n",
        "    The formatted message if the record passed level and filter checks,\n",
        "    otherwise None.\n",
        "\n",
        "Examples\n",
        "--------\n",
        "```python\n",
        "import femtologging\n",
        "femtologging.warn(\"disk space running low\")\n",
        "```\n"
    )
);

module_log_function!(
    py_error,
    "error",
    FemtoLevel::Error,
    concat!(
        "Log a message at ERROR level.\n",
        "\n",
        "Uses the root logger by default. Pass `name` to target a specific logger.\n",
        "\n",
        "Parameters\n",
        "----------\n",
        "message : str\n",
        "    The log message.\n",
        "name : str, optional\n",
        "    Logger name. Defaults to \"root\".\n",
        "\n",
        "Returns\n",
        "-------\n",
        "str or None\n",
        "    The formatted message if the record passed level and filter checks,\n",
        "    otherwise None.\n",
        "\n",
        "Examples\n",
        "--------\n",
        "```python\n",
        "import femtologging\n",
        "femtologging.error(\"connection to database lost\")\n",
        "```\n"
    )
);

#[cfg(test)]
#[path = "convenience_functions_tests.rs"]
mod tests;
