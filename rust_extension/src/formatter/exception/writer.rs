//! One bounded output writer and the adapters that indent group members.
//!
//! The formatter used to render every nested exception into its own `String`
//! and then copy each line of that rendering behind another indentation
//! prefix. The work therefore grew with nesting depth times subtree size, and
//! nested groups amplified both the copied bytes and the intermediate
//! allocations.
//!
//! This module replaces that construction with a single push pipeline. A
//! [`BoundedWriter`] is the only sink: it enforces the aggregate byte budget
//! and appends a marker when the budget is spent. Each exception-group member
//! wraps the current destination in a [`MemberWriter`], which applies the
//! member's line prefix as bytes flow past. No descendant rendering is ever
//! materialized as a separate string.

use core::fmt;

mod bounded;
mod member;

pub(super) use bounded::BoundedWriter;
pub(super) use member::MemberWriter;
#[cfg(test)]
pub(super) use member::{CONTENT_CHUNK_BYTES, MEMBER_PREFIX};

/// Marker appended when the aggregate output budget stops rendering.
///
/// The marker is ASCII so its byte length and its character length are the
/// same, and so it cannot be confused with user-supplied text that contains a
/// differently encoded ellipsis.
pub(super) const OUTPUT_TRUNCATED_MARKER: &str = "... exception output truncated ...";

/// Marker written in place of a subtree deeper than the nesting budget.
pub(super) const DEPTH_TRUNCATED_MARKER: &str = "... exception nesting truncated ...";

/// Bytes needed at the end of a truncated output for a line feed and marker.
///
/// The line feed is only needed when retained content does not already end one,
/// but setting aside both keeps the truncated output within the caller's
/// ceiling.
pub(super) const TRUNCATION_RESERVE: usize = OUTPUT_TRUNCATED_MARKER.len() + 1;

/// Number of bytes written by one repetition chunk.
const REPEAT_CHUNK_BYTES: usize = 64;

/// Zero-sized signal that writing stopped because the output budget is spent.
///
/// Renderers propagate this value with `?`; a zero-sized type makes the
/// propagation free and keeps the successful path unboxed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Stopped;

/// A text destination that reports a spent budget as a stop signal.
///
/// Implementors transform or store the text they receive. The [`Stopped`]
/// signal is not an error in the usual sense: it records that no further bytes
/// will be retained, and every later write is a no-op that repeats the stop.
pub(super) trait ExceptionWrite {
    /// Write `text`, applying this destination's transformation.
    ///
    /// # Errors
    ///
    /// Returns [`Stopped`] once the underlying byte budget is spent.
    fn write_text(&mut self, text: &str) -> Result<(), Stopped>;

    /// Write `count` copies of the ASCII byte `byte`.
    ///
    /// The write is chunked through a fixed stack buffer, so an enormous count
    /// costs only the bytes the destination accepts. That matters for a column
    /// underline whose span is derived from a `u32` column number.
    ///
    /// # Errors
    ///
    /// Returns [`Stopped`] once the underlying byte budget is spent.
    fn write_repeated(&mut self, byte: u8, count: usize) -> Result<(), Stopped> {
        debug_assert!(
            byte.is_ascii(),
            "repeated output must remain valid UTF-8 for every chunk"
        );
        let chunk = [byte; REPEAT_CHUNK_BYTES];
        // Only ASCII bytes reach this function, so the slice is valid UTF-8.
        let chunk = core::str::from_utf8(&chunk).map_err(|_| Stopped)?;
        let mut remaining = count;
        while remaining > 0 {
            let take = remaining.min(REPEAT_CHUNK_BYTES);
            self.write_text(chunk.get(..take).unwrap_or_default())?;
            remaining -= take;
        }
        Ok(())
    }

    /// Write formatted arguments through this destination.
    ///
    /// This method has the same name and argument type as
    /// [`core::fmt::Write::write_fmt`], so `write!` and `writeln!` work on a
    /// destination without importing the formatting trait. A formatting
    /// failure is reported as [`Stopped`] only when the destination reports
    /// truncation; any other failure is a programming error.
    ///
    /// # Errors
    ///
    /// Returns [`Stopped`] once the underlying byte budget is spent.
    fn write_fmt(&mut self, args: fmt::Arguments<'_>) -> Result<(), Stopped> {
        let mut adapter = FormatAdapter { writer: self };
        match fmt::write(&mut adapter, args) {
            Ok(()) => Ok(()),
            Err(_) => {
                debug_assert!(
                    adapter.writer.is_truncated(),
                    "formatting failed without a budget stop"
                );
                Err(Stopped)
            }
        }
    }

    /// Report whether the underlying sink has spent its byte budget.
    fn is_truncated(&self) -> bool;
}

/// Adapts an [`ExceptionWrite`] destination to the [`fmt::Write`] interface.
///
/// [`fmt::write`] needs a `fmt::Write` receiver, and the adapter maps a budget
/// stop onto `fmt::Error` only for the duration of one formatting call. The
/// caller then consults [`ExceptionWrite::is_truncated`] to tell a budget stop
/// from an impossible formatting failure.
struct FormatAdapter<'a, W: ExceptionWrite + ?Sized> {
    /// The destination receiving each formatted fragment.
    writer: &'a mut W,
}

impl<W: ExceptionWrite + ?Sized> fmt::Write for FormatAdapter<'_, W> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.writer.write_text(text).map_err(|Stopped| fmt::Error)
    }
}
