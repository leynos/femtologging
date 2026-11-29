//! Exception and stack trace formatting utilities.
//!
//! Provides human-readable formatting for exception payloads and stack traces
//! following Python's traceback formatting style. The [`ExceptionFormat`] trait
//! provides a unified interface for formatting, while free functions maintain
//! backward compatibility.
//!
//! Every rendering is written through one bounded sink. That keeps the output
//! within a fixed byte budget and lets an exception-group member apply its
//! indentation prefix as bytes flow past, instead of rendering a descendant to
//! an intermediate string and copying every line of it.

use crate::exception_schema::{ExceptionPayload, StackFrame, StackTracePayload};

mod render;
mod writer;

#[cfg(test)]
mod tests;

use writer::BoundedWriter;

// ============================================================================
// Public limits
// ============================================================================

/// Maximum number of UTF-8 bytes in one formatted stack or exception payload.
///
/// The ceiling includes any truncation marker. Content is accepted through the
/// full ceiling, so a rendering that fits exactly is never marked. When a
/// rendering would exceed it, the retained text is shortened to leave room for
/// a line feed and the ASCII marker `... exception output truncated ...`; the
/// cut lands on a UTF-8 character boundary and a partial final line is ended
/// before the marker.
///
/// The ceiling bounds the length of the returned text. It does not constrain
/// the capacity a standard `String` growth strategy may reserve while
/// assembling that text; capacity can exceed the final length by the growth
/// strategy's slack.
///
/// The budget belongs to one payload. A [`StackTracePayload`] and an
/// [`ExceptionPayload`] in the same record each have their own allowance, and
/// the record's message and any percent-format processing are outside both.
/// See [`ExceptionFormat`] for the complete contract.
pub const MAX_EXCEPTION_FORMAT_BYTES: usize = 1_048_576;

/// Maximum number of exception nesting edges followed while formatting.
///
/// The root payload is at depth 0, and each followed `cause`, `context`, or
/// exception-group edge adds one. A payload at depth
/// [`MAX_EXCEPTION_FORMAT_DEPTH`] is rendered; a subtree reached by one more
/// edge is replaced with the ASCII line
/// `... exception nesting truncated ...`. The chain separator or numbered
/// member slot leading to that subtree is kept, so a reader can see where the
/// omitted subtree belonged.
///
/// This is not the capture or schema-validation depth limit. Capture and
/// validation bound what enters a payload; this budget bounds what the text
/// formatter traverses. A payload built directly in Rust can exceed every
/// capture limit yet still stops here.
pub const MAX_EXCEPTION_FORMAT_DEPTH: usize = 128;

/// Budgets applied to one payload rendering.
///
/// The public trait method uses [`Default`], which is
/// [`MAX_EXCEPTION_FORMAT_BYTES`] bytes and [`MAX_EXCEPTION_FORMAT_DEPTH`]
/// edges. The crate-private formatting entry points accept explicit budgets so
/// tests can exercise small boundaries without building megabyte payloads.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ExceptionFormatLimits {
    /// Total byte ceiling, including any truncation marker.
    pub(crate) max_bytes: usize,
    /// Maximum number of nesting edges followed.
    pub(crate) max_depth: usize,
}

impl Default for ExceptionFormatLimits {
    fn default() -> Self {
        Self {
            max_bytes: MAX_EXCEPTION_FORMAT_BYTES,
            max_depth: MAX_EXCEPTION_FORMAT_DEPTH,
        }
    }
}

// ============================================================================
// Trait Definition
// ============================================================================

/// Trait for types that can be formatted as human-readable exception output.
///
/// Implementors produce Python-style traceback formatting. This trait
/// centralizes formatting logic so schema evolution requires changes in one
/// place.
///
/// # Output bounds
///
/// The crate's implementations render through one bounded writer:
///
/// - At most [`MAX_EXCEPTION_FORMAT_BYTES`] UTF-8 bytes per payload, including
///   the marker `... exception output truncated ...` when the ceiling is
///   reached. Content is accepted through the full ceiling, so an exact fit is
///   unmarked. On overflow, the writer never splits a UTF-8 character, ends a
///   partial line before the marker, and appends the marker.
/// - At most [`MAX_EXCEPTION_FORMAT_DEPTH`] `cause`, `context`, and
///   exception-group edges. An over-depth subtree is replaced by the line
///   `... exception nesting truncated ...`; the chain separator or numbered
///   member slot that leads to it is retained.
///
/// The bounds are per payload. A record formatted by
/// [`DefaultFormatter`](crate::DefaultFormatter) or `PercentFormatter` gets one
/// budget for its stack and one for its exception, while the record message and
/// percent-format expansion are outside both. A group member's indentation is
/// applied in the same pass, so nesting does not create an extra copy of the
/// member's text beyond the indentation the output itself contains.
///
/// # Scope exclusions
///
/// These budgets bound the text rendered by this crate. They do not bound the
/// structured fields of a payload, text produced by a callable Python
/// formatter, or an HTTP handler's serialization of a record. A downstream
/// implementation of this public trait is also outside the crate's control.
///
/// # Payloads built in Rust
///
/// [`ExceptionPayload`] and [`StackTracePayload`] are public data types. A Rust
/// caller can build either directly, bypassing the Python capture limits,
/// schema-version validation, and `filter_frames`. The formatter's byte and
/// nesting bounds still apply, but the payload's message, notes, and frame text
/// are not otherwise validated or escaped by this API.
///
/// # Examples
///
/// ```rust
/// use _femtologging_rs::exception_schema::ExceptionPayload;
/// use _femtologging_rs::ExceptionFormat;
///
/// let exc = ExceptionPayload::new("ValueError", "bad input");
/// let output = exc.format_exception();
/// assert!(output.contains("ValueError: bad input"));
/// ```
pub trait ExceptionFormat {
    /// Format this value into a human-readable string following Python's
    /// traceback formatting style.
    ///
    /// For the crate's built-in implementations, each call starts a fresh
    /// [`MAX_EXCEPTION_FORMAT_BYTES`] byte budget and a fresh
    /// [`MAX_EXCEPTION_FORMAT_DEPTH`] nesting budget. The marker texts and
    /// boundary behaviour are described on the trait. A downstream
    /// implementation of this required method is outside the crate's control
    /// and can return more than these limits.
    fn format_exception(&self) -> String;
}

// ============================================================================
// Trait Implementations
// ============================================================================

impl ExceptionFormat for StackFrame {
    fn format_exception(&self) -> String {
        format_frame_with_limits(self, ExceptionFormatLimits::default())
    }
}

impl ExceptionFormat for StackTracePayload {
    fn format_exception(&self) -> String {
        format_stack_with_limits(self, ExceptionFormatLimits::default())
    }
}

impl ExceptionFormat for ExceptionPayload {
    fn format_exception(&self) -> String {
        format_exception_with_limits(self, ExceptionFormatLimits::default())
    }
}

// ============================================================================
// Public API Functions (Backward Compatibility)
// ============================================================================

/// Format a stack trace payload into a human-readable string.
///
/// Follows Python's traceback formatting style. Prefer using the
/// [`ExceptionFormat`] trait for new code.
///
/// The result is bounded by [`MAX_EXCEPTION_FORMAT_BYTES`]; a stack too large
/// for the budget ends with `... exception output truncated ...`. See
/// [`ExceptionFormat`] for the full contract.
pub fn format_stack_payload(payload: &StackTracePayload) -> String {
    payload.format_exception()
}

/// Format an exception payload into a human-readable string.
///
/// Handles exception chaining and follows Python's traceback formatting style.
/// Prefer using the [`ExceptionFormat`] trait for new code.
///
/// The result is bounded by [`MAX_EXCEPTION_FORMAT_BYTES`] and
/// [`MAX_EXCEPTION_FORMAT_DEPTH`]. A payload too large for the byte budget ends
/// with `... exception output truncated ...`; a subtree beyond the nesting
/// budget is replaced by `... exception nesting truncated ...`. See
/// [`ExceptionFormat`] for the full contract.
pub fn format_exception_payload(payload: &ExceptionPayload) -> String {
    payload.format_exception()
}

// ============================================================================
// Crate-private formatting entry points
// ============================================================================

/// Render `payload` with explicit budgets.
///
/// The writer owns the truncation marker once it stops, so the stop signal
/// itself carries no further meaning at this boundary.
pub(crate) fn format_exception_with_limits(
    payload: &ExceptionPayload,
    limits: ExceptionFormatLimits,
) -> String {
    let mut writer = BoundedWriter::new(limits);
    // A stopped render has already appended the output-truncation marker.
    let _ = render::render_exception(payload, 0, limits, &mut writer);
    writer.into_string()
}

/// Render `payload` as a standalone stack with explicit budgets.
pub(crate) fn format_stack_with_limits(
    payload: &StackTracePayload,
    limits: ExceptionFormatLimits,
) -> String {
    let mut writer = BoundedWriter::new(limits);
    // A stopped render has already appended the output-truncation marker.
    let _ = render::render_stack(payload, &mut writer);
    writer.into_string()
}

/// Render `frame` with explicit budgets.
pub(crate) fn format_frame_with_limits(
    frame: &StackFrame,
    limits: ExceptionFormatLimits,
) -> String {
    let mut writer = BoundedWriter::new(limits);
    // A stopped render has already appended the output-truncation marker.
    let _ = render::render_frame(frame, &mut writer);
    writer.into_string()
}
