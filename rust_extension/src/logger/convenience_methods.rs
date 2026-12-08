//! Convenience logging methods for stdlib-style usage.
//!
//! This module adds `isEnabledFor`, `debug`, `info`, `warning`, `error`,
//! `critical`, and `exception` to [`FemtoLogger`] via a separate
//! `#[pymethods]` impl block, keeping the main `mod.rs` within the
//! repository's 400-line file limit.
//!
//! These methods accept the stdlib call shape: a positional message followed
//! by optional positional arguments and a keyword-only `message_style`. The
//! message is materialized once, on the calling thread, by the shared
//! ``message_interpolation`` boundary, and only the final owned text reaches
//! the record path.

use pyo3::PyAny;
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyTuple};
#[cfg(not(feature = "python"))]
use std::collections::BTreeMap;

use crate::level::FemtoLevel;
#[cfg(not(feature = "python"))]
use crate::log_record::{FemtoLogRecord, RecordMetadata};

use super::FemtoLogger;
#[cfg(feature = "python")]
use super::producer::boundary::{MessageCall, PreparedContext, prepare_context, prepare_exc_info};
use crate::message_style::MessageStyle;

/// Validate a message call's selector and, without the Python boundary, its
/// unsupported options.
///
/// The selector is always checked before the level gate. When
/// `supports_interpolation` is false the build has no message boundary, so
/// argument interpolation and the capture keywords cannot be honoured; they are
/// rejected rather than silently ignored. Keeping the decision in one
/// always-compiled function lets every feature lane test it, even though the
/// crate's development feature graph enables `python` in every test target.
pub(crate) fn validate_message_call(
    message_style: &str,
    args: &Bound<'_, PyTuple>,
    exc_info: Option<&Bound<'_, PyAny>>,
    stack_info: Option<bool>,
    extra: Option<&Bound<'_, PyAny>>,
    supports_interpolation: bool,
) -> PyResult<MessageStyle> {
    let style = MessageStyle::from_name(message_style)?;
    if supports_interpolation {
        return Ok(style);
    }
    if !args.is_empty() {
        return Err(pyo3::exceptions::PyTypeError::new_err(
            "message arguments are not supported in this build",
        ));
    }
    let capture_requested = matches!(
        (exc_info, stack_info, extra),
        (Some(_), _, _) | (_, Some(true), _) | (_, _, Some(_))
    );
    if capture_requested {
        return Err(pyo3::exceptions::PyNotImplementedError::new_err(
            "exc_info, stack_info and extra are not supported in this build",
        ));
    }
    Ok(style)
}

#[pymethods]
impl FemtoLogger {
    /// Emit a message at the provided level and return its formatted text.
    ///
    /// The record includes active Python task context merged with optional
    /// inline fields. Inline fields override task context with the same key.
    /// Context is validated before the logger's level gate, so invalid fields
    /// raise an error even when the message would not otherwise be emitted.
    ///
    /// # Parameters
    ///
    /// - `level`: The level at which to emit the message.
    /// - `message`: The already-formatted message text.
    /// - `exc_info`: Optional exception information to attach to the record.
    /// - `stack_info`: Whether to attach the current Python stack.
    /// - `extra`: Optional mapping of string keys to `str`, `int`, `float`,
    ///   `bool`, or `None` values. Context is limited to 64 unique keys, 64
    ///   UTF-8 bytes per key, 1,024 UTF-8 bytes per value, and 16 KiB total
    ///   retained key/value bytes. Unsupported mappings or values raise
    ///   `TypeError`; values exceeding these limits raise `ValueError`.
    ///
    /// # Returns
    ///
    /// The formatted message when the level is enabled, or `None` when it is
    /// disabled.
    ///
    /// # Errors
    ///
    /// Returns `ValueError` when the task context or the `extra` mapping holds
    /// a key or value the shared context limits reject, and `TypeError` when
    /// `exc_info` or `stack_info` has an unsupported shape.
    ///
    /// A capture that fails after that point is reported in the payload rather
    /// than raised: a failed stack capture records an empty payload carrying a
    /// truncation marker, and a failed exception capture leaves `exc_info`
    /// absent. The logging call therefore still succeeds, which matters because
    /// capture runs on a path whose whole purpose is to record a record that is
    /// already being emitted.
    #[pyo3(
        name = "log",
        signature = (level, message, /, *args, message_style="%", exc_info=None, stack_info=false, extra=None),
        text_signature = "(self, level, message, /, *args, message_style='%', exc_info=None, stack_info=False, extra=None)"
    )]
    #[cfg_attr(
        not(feature = "python"),
        expect(
            unused_variables,
            reason = "py parameter is only used when python feature is enabled"
        )
    )]
    #[expect(
        clippy::too_many_arguments,
        reason = "the PyO3 binding mirrors the public Python signature: the \
                  interpreter token, level, message, *args, style, exc_info, \
                  stack_info, and extra are each a distinct parameter"
    )]
    // @codescene(disable:"Excess Number of Function Arguments") the parameters
    // are the public Python signature; grouping them would change the API.
    pub fn py_log(
        &self,
        py: Python<'_>,
        level: FemtoLevel,
        message: &Bound<'_, PyAny>,
        args: &Bound<'_, PyTuple>,
        message_style: &str,
        exc_info: Option<&Bound<'_, PyAny>>,
        stack_info: Option<bool>,
        extra: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Option<String>> {
        #[cfg(feature = "python")]
        let result = {
            // Context and the style selector are validated before the level
            // gate, so a disabled call still reports a bad selector or a bad
            // ``extra`` mapping rather than silently succeeding.
            let metadata = prepare_context(py, extra)?;
            let style =
                validate_message_call(message_style, args, exc_info, stack_info, extra, true)?;
            if self.refuse_if_disabled() || !self.is_enabled_for(level) {
                return Ok(None);
            }
            // Exception selection precedes conversion and is preserved through a
            // later conversion failure, as the existing capture contract needs.
            let capture_exc = prepare_exc_info(py, exc_info)?;
            let context = PreparedContext {
                metadata,
                exc_info: capture_exc,
                stack_info,
            };
            let call = MessageCall {
                level,
                message,
                args,
                style,
            };
            self.py_log_with_boundary(py, &call, context)
        };
        #[cfg(not(feature = "python"))]
        let result = {
            // Mirror the Python-feature ordering: the selector and the capture
            // options are validated before the level gate, so a disabled call
            // still reports them rather than silently succeeding.
            let _style =
                validate_message_call(message_style, args, exc_info, stack_info, extra, false)?;
            let is_enabled = !self.refuse_if_disabled() && self.is_enabled_for(level);
            if !is_enabled {
                return Ok(None);
            }
            let text = message.extract::<String>()?;
            let record = FemtoLogRecord::with_metadata(
                &self.name,
                level,
                &text,
                RecordMetadata {
                    key_values: BTreeMap::new(),
                    ..Default::default()
                },
            );
            Ok(self.log_record_with_capture(record, |_| {}))
        };
        result
    }
}

/// Generate a convenience logging method that delegates to `py_log` with a
/// fixed level.
///
/// `PyO3` does not allow macro invocations inside `#[pymethods]` blocks, so
/// each call emits its own block (the `multiple-pymethods` Cargo feature is
/// already enabled for exactly this reason).
macro_rules! log_method {
    ($fn_name:ident, $py_name:literal, $level:expr, $doc:expr) => {
        #[pymethods]
        impl FemtoLogger {
            #[doc = $doc]
            /// # Errors
            ///
            /// Propagates whatever error the shared logging path raises while
            /// validating context or capturing exception and stack data.
            #[pyo3(
                        name = $py_name,
                        signature = (message, /, *args, message_style="%", exc_info=None, stack_info=false, extra=None),
                        text_signature = "(self, message, /, *args, message_style='%', exc_info=None, stack_info=False, extra=None)"
                    )]
            pub fn $fn_name(
                &self,
                py: Python<'_>,
                message: &Bound<'_, PyAny>,
                args: &Bound<'_, PyTuple>,
                message_style: &str,
                exc_info: Option<&Bound<'_, PyAny>>,
                stack_info: Option<bool>,
                extra: Option<&Bound<'_, PyAny>>,
            ) -> PyResult<Option<String>> {
                self.py_log(
                    py,
                    $level,
                    message,
                    args,
                    message_style,
                    exc_info,
                    stack_info,
                    extra,
                )
            }
        }
    };
}

log_method!(
    py_debug,
    "debug",
    FemtoLevel::Debug,
    concat!(
        "Log a message at DEBUG level.\n",
        "\n",
        "Delegates to the internal logging machinery with a fixed level.\n",
        "\n",
        "# Examples\n",
        "\n",
        "```python\n",
        "logger.debug(f\"cache hit for {key}\")\n",
        "```"
    )
);

log_method!(
    py_info,
    "info",
    FemtoLevel::Info,
    concat!(
        "Log a message at INFO level.\n",
        "\n",
        "Delegates to the internal logging machinery with a fixed level.\n",
        "\n",
        "# Examples\n",
        "\n",
        "```python\n",
        "logger.info(f\"server started on port {port}\")\n",
        "```"
    )
);

log_method!(
    py_warning,
    "warning",
    FemtoLevel::Warn,
    concat!(
        "Log a message at WARN level.\n",
        "\n",
        "Delegates to the internal logging machinery with a fixed level.\n",
        "\n",
        "# Examples\n",
        "\n",
        "```python\n",
        "logger.warning(\"disk usage above 90%\")\n",
        "```"
    )
);

log_method!(
    py_error,
    "error",
    FemtoLevel::Error,
    concat!(
        "Log a message at ERROR level.\n",
        "\n",
        "Delegates to the internal logging machinery with a fixed level.\n",
        "\n",
        "# Examples\n",
        "\n",
        "```python\n",
        "logger.error(\"connection refused\")\n",
        "```"
    )
);

log_method!(
    py_critical,
    "critical",
    FemtoLevel::Critical,
    concat!(
        "Log a message at CRITICAL level.\n",
        "\n",
        "Delegates to the internal logging machinery with a fixed level.\n",
        "\n",
        "# Examples\n",
        "\n",
        "```python\n",
        "logger.critical(\"out of memory, shutting down\")\n",
        "```"
    )
);

#[pymethods]
impl FemtoLogger {
    /// Return whether a message at the given level would be processed.
    ///
    /// This method mirrors Python's ``logging.Logger.isEnabledFor()``.
    ///
    /// # Parameters
    ///
    /// - `level`: The log level to test (e.g., "INFO", "DEBUG").
    ///
    /// # Returns
    ///
    /// `True` when the logger's effective level would allow a record at
    /// the given level through.
    ///
    /// # Examples
    ///
    /// ```python
    /// logger = FemtoLogger("app")
    /// logger.set_level("WARNING")
    /// assert not logger.isEnabledFor("DEBUG")
    /// assert logger.isEnabledFor("ERROR")
    /// ```
    #[pyo3(name = "isEnabledFor", text_signature = "(self, level)")]
    pub fn py_is_enabled_for(&self, level: FemtoLevel) -> bool {
        self.is_enabled_for(level)
    }

    /// Low-level implementation of ``exception()`` for the Python wrapper.
    ///
    /// When ``exc_info`` is omitted (Rust ``None``), the method substitutes
    /// Python ``True`` to auto-capture the active exception.  A Python-level
    /// wrapper in ``_compat.py`` uses a sentinel to distinguish an omitted
    /// ``exc_info`` from an explicit ``None``, forwarding ``exc_info=True``
    /// only when the argument was genuinely omitted.
    ///
    /// # Examples
    ///
    /// ```python
    /// # Called via the Python wrapper, not directly:
    /// logger.exception("risky_call failed")
    /// ```
    ///
    /// # Errors
    ///
    /// Propagates whatever error the shared logging path raises while
    /// validating context or capturing exception and stack data.
    #[pyo3(
        name = "_exception_impl",
        signature = (message, /, *args, message_style="%", exc_info=None, stack_info=false),
        text_signature = "(self, message, /, *args, message_style='%', exc_info=True, stack_info=False)"
    )]
    // @codescene(disable:"Excess Number of Function Arguments") the parameters
    // are the public wrapper signature; grouping them would change the API.
    pub fn py_exception_impl(
        &self,
        py: Python<'_>,
        message: &Bound<'_, PyAny>,
        args: &Bound<'_, PyTuple>,
        message_style: &str,
        exc_info: Option<&Bound<'_, PyAny>>,
        stack_info: Option<bool>,
    ) -> PyResult<Option<String>> {
        // Omitted exc_info (Rust None) → default to Python True (auto-capture).
        // Note: PyO3 maps both omitted and explicit exc_info=None from Python to
        // Rust None, so callers should use exc_info=False to suppress capture.
        let default_exc = PyBool::new(py, true).to_owned().into_any();
        let capture = exc_info.unwrap_or(&default_exc);
        self.py_log(
            py,
            FemtoLevel::Error,
            message,
            args,
            message_style,
            Some(capture),
            stack_info,
            None,
        )
    }
}
