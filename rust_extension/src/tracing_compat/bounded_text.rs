//! Byte-bounded text capture for the tracing bridge.
//!
//! The bridge turns caller-controlled tracing values into owned `String`s
//! before the bounded logger queue ever sees them, so the size of a value has
//! to be decided while it is being visited. This module supplies the two
//! primitives that make that possible:
//!
//! - [`BoundedWriter`] is a [`std::fmt::Write`] sink that stops a `Debug` or
//!   `Display` implementation at a byte cap instead of formatting the whole
//!   value into memory first. Truncation is marked with an ellipsis that stays
//!   inside the cap, and the retained prefix always ends on a UTF-8 boundary.
//! - [`truncate_text`] applies the same cap, boundary and marker rules to values
//!   that are already available as strings, such as tracing's `record_str`
//!   calls and span names.
//!
//! A formatter that fails for its own reasons is replaced with
//! [`FORMAT_FAILURE_PLACEHOLDER`] rather than allowing the partial output to
//! escape or the failure to reach the logging path as a panic.

use std::borrow::Cow;
use std::fmt;

/// Marker appended to text that had to be truncated.
pub(crate) const TRUNCATION_MARKER: &str = "…";

/// Fixed replacement for a value whose `Debug` or `Display` formatter failed.
pub(crate) const FORMAT_FAILURE_PLACEHOLDER: &str = "<formatting failed>";

/// Text captured under a byte cap, and whether the cap shortened it.
#[derive(Debug)]
pub(crate) struct BoundedText {
    /// Retained text, including the marker when truncated.
    text: String,
    /// Whether the source value had to be shortened.
    truncated: bool,
}

impl BoundedText {
    /// Wrap text that was captured in full.
    pub(crate) fn complete(text: String) -> Self {
        Self {
            text,
            truncated: false,
        }
    }

    /// Wrap text that was shortened to its limit.
    pub(crate) fn truncated(text: String) -> Self {
        Self {
            text,
            truncated: true,
        }
    }

    /// Return whether the value was shortened.
    pub(crate) fn is_truncated(&self) -> bool {
        self.truncated
    }

    /// Consume the capture and return its retained text.
    pub(crate) fn into_string(self) -> String {
        self.text
    }
}

/// A [`std::fmt::Write`] sink that stops after a fixed number of bytes.
///
/// The sink never splits a UTF-8 code point. When a write would overflow the
/// cap it retains as much of the value as fits alongside
/// [`TRUNCATION_MARKER`], appends the marker, and returns [`fmt::Error`] so a
/// well-behaved formatter stops working immediately. The buffer starts empty
/// rather than reserving the whole cap, so a small value costs only its own
/// bytes.
#[derive(Debug)]
pub(crate) struct BoundedWriter {
    /// Bytes accepted so far, including the marker once truncated.
    text: String,
    /// Maximum number of bytes the sink may retain.
    limit: usize,
    /// Whether an earlier write was cut short.
    truncated: bool,
}

impl BoundedWriter {
    /// Start a sink that retains at most `limit` bytes.
    pub(crate) fn new(limit: usize) -> Self {
        Self {
            text: String::new(),
            limit,
            truncated: false,
        }
    }

    /// Return whether a write was cut short.
    pub(crate) fn is_truncated(&self) -> bool {
        self.truncated
    }

    /// Finish writing and return the retained text.
    pub(crate) fn finish(self) -> BoundedText {
        BoundedText {
            text: self.text,
            truncated: self.truncated,
        }
    }

    /// Keep room for the marker by trimming already-retained bytes.
    ///
    /// This only matters when the buffer was already full when the overflowing
    /// write arrived: the value prefix contributed nothing, so the marker has
    /// to displace the tail of what was accepted earlier. Popping whole chars
    /// preserves the UTF-8 boundary.
    fn make_room_for_marker(&mut self) {
        if self.limit < TRUNCATION_MARKER.len() {
            return;
        }
        while self.text.len() + TRUNCATION_MARKER.len() > self.limit {
            if self.text.pop().is_none() {
                break;
            }
        }
        self.text.push_str(TRUNCATION_MARKER);
    }
}

impl fmt::Write for BoundedWriter {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        if text.is_empty() {
            return Ok(());
        }
        if self.truncated {
            return Err(fmt::Error);
        }

        let remaining = self.limit.saturating_sub(self.text.len());
        if text.len() <= remaining {
            self.text.push_str(text);
            return Ok(());
        }

        self.truncated = true;
        let prefix_cap = self.limit.saturating_sub(TRUNCATION_MARKER.len());
        let available = prefix_cap.saturating_sub(self.text.len());
        let end = floor_char_boundary(text, available);
        // `end` is a char boundary, so the slice always exists; `get` states
        // that without an indexing operation the panic lints reject.
        self.text.push_str(text.get(..end).unwrap_or_default());
        self.make_room_for_marker();
        Err(fmt::Error)
    }
}

/// Return the largest char boundary at or below `index`.
fn floor_char_boundary(text: &str, index: usize) -> usize {
    if index >= text.len() {
        return text.len();
    }
    let mut boundary = index;
    while boundary > 0 && !text.is_char_boundary(boundary) {
        boundary -= 1;
    }
    boundary
}

/// Truncate a borrowed or owned string to `limit` bytes without splitting
/// UTF-8.
///
/// A value that already fits is returned unchanged and without a marker. A
/// borrowed value that must be shortened copies only the retained prefix, so a
/// large input does not get copied in full first; an owned value is truncated
/// in place.
pub(crate) fn truncate_text<'a>(value: impl Into<Cow<'a, str>>, limit: usize) -> BoundedText {
    let value = value.into();
    if value.len() <= limit {
        return BoundedText::complete(value.into_owned());
    }

    let prefix_cap = limit.saturating_sub(TRUNCATION_MARKER.len());
    let end = floor_char_boundary(value.as_ref(), prefix_cap);
    let mut text = match value {
        Cow::Borrowed(value) => {
            let mut text = String::with_capacity(end + TRUNCATION_MARKER.len());
            text.push_str(value.get(..end).unwrap_or_default());
            text
        }
        Cow::Owned(mut text) => {
            text.truncate(end);
            text
        }
    };
    if limit >= TRUNCATION_MARKER.len() {
        text.push_str(TRUNCATION_MARKER);
    }
    BoundedText::truncated(text)
}

/// Format a `Debug` value through a sink that stops at `limit` bytes.
pub(crate) fn format_debug(value: &(impl fmt::Debug + ?Sized), limit: usize) -> BoundedText {
    write_bounded(limit, format_args!("{value:?}"))
}

/// Format a `Display` value through a sink that stops at `limit` bytes.
pub(crate) fn format_display(value: &(impl fmt::Display + ?Sized), limit: usize) -> BoundedText {
    write_bounded(limit, format_args!("{value}"))
}

/// Run one formatting job and classify its outcome.
///
/// Three outcomes are distinct: a completed value, a sink truncation (the
/// formatter's error was caused by [`BoundedWriter`] refusing further bytes),
/// and a genuine formatter failure. Only the last is replaced wholesale with
/// [`FORMAT_FAILURE_PLACEHOLDER`], because its partial output is not a
/// meaningful prefix of the value.
fn write_bounded(limit: usize, args: fmt::Arguments<'_>) -> BoundedText {
    let mut writer = BoundedWriter::new(limit);
    match fmt::write(&mut writer, args) {
        Ok(()) => writer.finish(),
        Err(_) if writer.is_truncated() => writer.finish(),
        Err(_) => truncate_text(FORMAT_FAILURE_PLACEHOLDER, limit),
    }
}

#[cfg(test)]
#[path = "bounded_text_tests.rs"]
mod tests;
