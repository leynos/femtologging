//! Formatter implementations and adapters bridging Rust and Python callers.
//!
//! Provides the core [`FemtoFormatter`] trait alongside helpers for
//! dynamically dispatched trait objects. When the Python feature is enabled we
//! expose adapters for Python callables so they can participate in Rust
//! logging pipelines safely across threads.

use std::{fmt, sync::Arc};

use crate::log_record::FemtoLogRecord;

mod escape;
mod exception;
#[cfg(test)]
mod exception_marker_tests;
mod exception_markers;
#[cfg(feature = "python")]
mod percent;

#[cfg(feature = "python")]
pub mod python;

use escape::escape_message_line_separators;
pub use exception::{
    ExceptionFormat, MAX_EXCEPTION_FORMAT_BYTES, MAX_EXCEPTION_FORMAT_DEPTH,
    format_exception_payload, format_stack_payload,
};
#[cfg(feature = "python")]
pub use percent::PercentFormatter;

/// Trait for formatting log records into strings.
///
/// Implementors must be thread-safe (`Send + Sync`) so formatters can be
/// shared across threads in a logging system.
pub trait FemtoFormatter: Send + Sync {
    /// Format a log record into a string representation.
    fn format(&self, record: &FemtoLogRecord) -> String;
}

/// Shared formatter trait object used across handlers.
#[derive(Clone)]
pub struct SharedFormatter {
    /// Shared ownership keeps one formatter available to concurrent handlers;
    /// Python-backed implementations reacquire the GIL when formatting.
    inner: Arc<dyn FemtoFormatter + Send + Sync>,
}

impl SharedFormatter {
    /// Create a shared formatter from an owned formatter implementation.
    pub fn new<F>(formatter: F) -> Self
    where
        F: FemtoFormatter + Send + Sync + 'static,
    {
        let inner: Arc<dyn FemtoFormatter + Send + Sync> = Arc::from(formatter);
        Self { inner }
    }

    /// Wrap an existing shared formatter trait object.
    pub fn from_arc(inner: Arc<dyn FemtoFormatter + Send + Sync>) -> Self {
        Self { inner }
    }

    /// Clone the underlying trait object, incrementing the reference count.
    pub fn clone_arc(&self) -> Arc<dyn FemtoFormatter + Send + Sync> {
        Arc::clone(&self.inner)
    }

    /// Format a log record using the wrapped formatter instance.
    pub fn format(&self, record: &FemtoLogRecord) -> String {
        self.inner.format(record)
    }
}

impl fmt::Debug for SharedFormatter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SharedFormatter(<dyn FemtoFormatter>)")
    }
}

/// Formatter that renders a record as `LOGGER [LEVEL] message`.
///
/// Line separators in the message are escaped before the record is composed,
/// so a message cannot start a new line that looks like another record. The
/// escaped set is the one Python's `str.splitlines()` recognizes: LF, CR, VT,
/// FF, U+001C, U+001D, U+001E, NEL, U+2028, and U+2029. Each becomes its
/// `char::escape_debug` form, such as `\n` or `\u{2028}`; every other
/// character, including a backslash, is kept verbatim. The escaped text is not
/// reversible because a literal `\n` looks the same as an escaped LF.
///
/// A stack trace and an exception traceback, when the record carries them,
/// follow on new lines and keep their own structure. Their text is not escaped,
/// so it can span lines. An exception message may include application data and
/// is not a trusted single-line field: a separator inside it can still forge a
/// line.
///
/// Each appended payload is bounded independently, as described by
/// [`ExceptionFormat`]; the record's own message is outside those budgets.
///
/// # Examples
///
/// ```rust
/// use _femtologging_rs::{DefaultFormatter, FemtoFormatter, FemtoLevel, FemtoLogRecord};
///
/// let record = FemtoLogRecord::new("core", FemtoLevel::Info, "one\ntwo");
///
/// assert_eq!(DefaultFormatter.format(&record), "core [INFO] one\\ntwo");
/// ```
#[derive(Copy, Clone, Debug)]
pub struct DefaultFormatter;

impl FemtoFormatter for DefaultFormatter {
    fn format(&self, record: &FemtoLogRecord) -> String {
        let message = escape_message_line_separators(record.message());
        let mut output = format!("{} [{}] {}", record.logger(), record.level_str(), message);

        // Append stack trace if present (before exception for readability)
        if let Some(stack) = record.stack_payload() {
            output.push('\n');
            output.push_str(&format_stack_payload(stack));
        }

        // Append exception info if present
        if let Some(exc) = record.exception_payload() {
            output.push('\n');
            output.push_str(&format_exception_payload(exc));
        }

        output
    }
}

impl FemtoFormatter for Arc<dyn FemtoFormatter + Send + Sync> {
    fn format(&self, record: &FemtoLogRecord) -> String {
        (**self).format(record)
    }
}

impl FemtoFormatter for Box<dyn FemtoFormatter + Send + Sync> {
    fn format(&self, record: &FemtoLogRecord) -> String {
        (**self).format(record)
    }
}

#[cfg(test)]
mod tests {
    //! Tests for formatter implementations.

    use super::*;
    use crate::exception_schema::{ExceptionPayload, StackFrame, StackTracePayload};
    use crate::level::FemtoLevel;
    use static_assertions::assert_impl_all;

    #[test]
    fn shared_formatter_is_send_sync() {
        assert_impl_all!(SharedFormatter: Send, Sync);
        assert_impl_all!(Arc<dyn FemtoFormatter + Send + Sync>: Send, Sync);
    }

    #[test]
    fn default_formatter_formats_basic_record() {
        let formatter = DefaultFormatter;
        let record = FemtoLogRecord::new("test", FemtoLevel::Info, "hello");
        let output = formatter.format(&record);
        assert_eq!(output, "test [INFO] hello");
    }

    #[test]
    fn default_formatter_includes_exception_payload() {
        let formatter = DefaultFormatter;
        let exception = ExceptionPayload::new("ValueError", "test error");
        let record =
            FemtoLogRecord::new("test", FemtoLevel::Error, "failed").with_exception(exception);

        let output = formatter.format(&record);

        assert!(output.starts_with("test [ERROR] failed\n"));
        assert!(output.contains("Traceback (most recent call last):"));
        assert!(output.contains("ValueError: test error"));
    }

    #[test]
    fn default_formatter_includes_stack_payload() {
        let formatter = DefaultFormatter;
        let frame = StackFrame::new("test.py", 42, "test_func");
        let stack = StackTracePayload::new(vec![frame]);
        let record = FemtoLogRecord::new("test", FemtoLevel::Debug, "debug info").with_stack(stack);

        let output = formatter.format(&record);

        assert!(output.starts_with("test [DEBUG] debug info\n"));
        assert!(output.contains("Stack (most recent call last):"));
        assert!(output.contains("test.py"));
        assert!(output.contains("line 42"));
        assert!(output.contains("test_func"));
    }

    #[test]
    fn default_formatter_escapes_multiline_message_before_payloads() {
        let formatter = DefaultFormatter;
        let exception = ExceptionPayload::new("ValueError", "test error");
        let frame = StackFrame::new("test.py", 42, "test_func");
        let stack = StackTracePayload::new(vec![frame]);
        let record = FemtoLogRecord::new(
            "core",
            FemtoLevel::Error,
            "failed\ncore [CRITICAL] forged\r\nnext",
        )
        .with_stack(stack)
        .with_exception(exception);

        let output = formatter.format(&record);
        let mut lines = output.split('\n');

        assert_eq!(
            lines.next(),
            Some("core [ERROR] failed\\ncore [CRITICAL] forged\\r\\nnext"),
            "the message must stay on the first physical line",
        );
        assert_eq!(
            lines.next(),
            Some("Stack (most recent call last):"),
            "the stack must keep its own structure after the escaped message",
        );
        assert_eq!(
            lines.next(),
            Some("  File \"test.py\", line 42, in test_func"),
            "the stack frame must occupy its own physical line",
        );
        assert_eq!(
            lines.next(),
            Some(""),
            "the stack and traceback must be separated by a blank line",
        );
        assert_eq!(
            lines.next(),
            Some("Traceback (most recent call last):"),
            "the traceback header must occupy its own physical line",
        );
        assert_eq!(
            lines.next(),
            Some("ValueError: test error"),
            "the exception line must occupy its own physical line",
        );
        assert_eq!(
            lines.next(),
            Some(""),
            "the exception payload must end with its own newline",
        );
    }

    #[test]
    fn default_formatter_includes_both_payloads() {
        let formatter = DefaultFormatter;
        let exception = ExceptionPayload::new("RuntimeError", "runtime issue");
        let frame = StackFrame::new("main.py", 10, "main");
        let stack = StackTracePayload::new(vec![frame]);

        let record = FemtoLogRecord::new("app", FemtoLevel::Critical, "crash")
            .with_exception(exception)
            .with_stack(stack);

        let output = formatter.format(&record);

        // Verify structure: message, then stack, then exception
        assert!(output.starts_with("app [CRITICAL] crash\n"));
        let stack_pos = output
            .find("Stack (most recent call last):")
            .expect("stack should be present");
        let traceback_pos = output
            .find("Traceback (most recent call last):")
            .expect("traceback should be present");
        assert!(
            stack_pos < traceback_pos,
            "stack should appear before exception"
        );
        assert!(output.contains("RuntimeError: runtime issue"));
    }
}
