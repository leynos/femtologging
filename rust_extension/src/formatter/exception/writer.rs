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

use super::ExceptionFormatLimits;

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

/// Prefix applied to every line of an exception-group member after the first.
///
/// The first line follows the `+---- [N] ` slot marker on the same line, so it
/// must not receive this prefix.
const MEMBER_PREFIX: &str = "  |     ";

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
            self.write_text(&chunk[..take])?;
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

/// The sink that enforces the aggregate output byte budget.
///
/// `max_bytes` is the ceiling for the finished output. Content is accepted up
/// to that ceiling, so a rendering that fits exactly is never marked. When a
/// write would overflow, the retained text is shortened to `body_limit` to
/// make room for a line feed and the marker.
pub(super) struct BoundedWriter {
    /// Total bytes the finished output may occupy.
    max_bytes: usize,
    /// Bytes of content retained once truncation becomes necessary.
    body_limit: usize,
    /// Rendered bytes accumulated so far.
    output: String,
    /// Whether the budget has stopped rendering.
    truncated: bool,
}

impl BoundedWriter {
    /// Create a writer for `limits`, clamping the ceiling so a marker fits.
    ///
    /// A request smaller than [`TRUNCATION_RESERVE`] is raised to that reserve,
    /// so the marker alone always fits. The clamp affects only the
    /// crate-private test entry point; the public constants are far above it.
    pub(super) fn new(limits: ExceptionFormatLimits) -> Self {
        let max_bytes = limits.max_bytes.max(TRUNCATION_RESERVE);
        Self {
            max_bytes,
            body_limit: max_bytes - TRUNCATION_RESERVE,
            output: String::new(),
            truncated: false,
        }
    }

    /// Consume the writer and return the rendered text.
    ///
    /// When the budget stopped rendering, the returned text ends with
    /// [`OUTPUT_TRUNCATED_MARKER`].
    pub(super) fn into_string(self) -> String {
        self.output
    }

    /// Shorten `text` to the truncation body limit and report the stop.
    ///
    /// The already-retained output may be over the body limit because content
    /// is accepted up to the full ceiling. In that case it is cut back to the
    /// last UTF-8 boundary within the body limit; otherwise the longest prefix
    /// of `text` that fits the remaining body allowance is appended. A line
    /// feed is inserted before the marker unless the retained text is empty or
    /// already ends a line.
    fn truncate(&mut self, text: &str) -> Result<(), Stopped> {
        if self.output.len() > self.body_limit {
            let mut keep = self.body_limit;
            while keep > 0 && !self.output.is_char_boundary(keep) {
                keep -= 1;
            }
            self.output.truncate(keep);
        } else {
            let mut keep = text
                .len()
                .min(self.body_limit.saturating_sub(self.output.len()));
            // `is_char_boundary` steps back at most three bytes because UTF-8
            // sequences are at most four bytes long and the start of the
            // fragment is a boundary.
            while keep > 0 && !text.is_char_boundary(keep) {
                keep -= 1;
            }
            self.output.push_str(&text[..keep]);
        }
        if !self.output.is_empty() && !self.output.ends_with('\n') {
            self.output.push('\n');
        }
        self.output.push_str(OUTPUT_TRUNCATED_MARKER);
        self.truncated = true;
        Err(Stopped)
    }
}

impl ExceptionWrite for BoundedWriter {
    fn write_text(&mut self, text: &str) -> Result<(), Stopped> {
        if self.truncated {
            return Err(Stopped);
        }
        if self.output.len().saturating_add(text.len()) <= self.max_bytes {
            self.output.push_str(text);
            return Ok(());
        }
        self.truncate(text)
    }

    fn is_truncated(&self) -> bool {
        self.truncated
    }
}

impl fmt::Write for BoundedWriter {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.write_text(text).map_err(|Stopped| fmt::Error)
    }
}

/// A group-member adapter that prefixes every line of a member's rendering.
///
/// The adapter copies `str::lines` semantics one fragment at a time: a carriage
/// return is held until the next fragment decides whether it begins a CRLF
/// terminator (and is dropped) or is ordinary content, and other Unicode line
/// separators are left untouched. Holding state across fragments matters
/// because formatted arguments and frame fields arrive in arbitrary chunks.
///
/// Every line receives the prefix, including the first. The first line follows
/// the `+---- [N] ` slot marker on the same physical line, so the result reads
/// `+---- [N]   |     <first line>`.
pub(super) struct MemberWriter<'a> {
    /// The destination receiving this member's transformed output.
    parent: &'a mut dyn ExceptionWrite,
    /// Whether the next byte begins a line of this member's rendering.
    at_line_start: bool,
    /// A carriage return held until the next fragment resolves CRLF.
    pending_cr: bool,
}

impl<'a> MemberWriter<'a> {
    /// Wrap `parent` as the destination for one exception-group member.
    pub(super) fn new(parent: &'a mut dyn ExceptionWrite) -> Self {
        Self {
            parent,
            at_line_start: true,
            pending_cr: false,
        }
    }

    /// Finish the member, terminating an unterminated final line.
    ///
    /// A held carriage return is content when the member ends, so it is flushed
    /// before the final line feed. A member that never wrote anything produces
    /// no output, and a member that already ended a line gains no extra line.
    ///
    /// # Errors
    ///
    /// Returns [`Stopped`] once the underlying byte budget is spent.
    pub(super) fn finish(&mut self) -> Result<(), Stopped> {
        self.flush_held_cr()?;
        if !self.at_line_start {
            self.at_line_start = true;
            self.parent.write_text("\n")?;
        }
        Ok(())
    }

    /// Write ordinary content, resolving a carriage return held before it.
    ///
    /// An empty segment is left alone: it precedes a CR or LF terminator, and
    /// whether the held carriage return is content depends on that terminator.
    fn write_content(&mut self, text: &str) -> Result<(), Stopped> {
        if text.is_empty() {
            return Ok(());
        }
        self.flush_held_cr()?;
        self.write_content_fragment(text)
    }

    /// Flush a held carriage return as ordinary content.
    fn flush_held_cr(&mut self) -> Result<(), Stopped> {
        if self.pending_cr {
            self.pending_cr = false;
            self.write_content_fragment("\r")?;
        }
        Ok(())
    }

    /// Resolve a carriage return held from the previous fragment.
    ///
    /// A fragment that starts with LF completes a CRLF terminator, so the held
    /// carriage return is dropped and the rest of the fragment is returned.
    /// Any other fragment makes the carriage return ordinary content.
    fn resolve_pending_cr<'text>(&mut self, text: &'text str) -> Result<&'text str, Stopped> {
        if !self.pending_cr {
            return Ok(text);
        }
        if let Some(rest) = text.strip_prefix('\n') {
            self.pending_cr = false;
            self.write_newline()?;
            Ok(rest)
        } else {
            self.flush_held_cr()?;
            Ok(text)
        }
    }

    /// Write the content before a carriage return and hold the terminator.
    fn write_cr_boundary(&mut self, text: &str, start: usize, end: usize) -> Result<(), Stopped> {
        self.write_content(&text[start..end])?;
        self.flush_held_cr()?;
        self.pending_cr = true;
        Ok(())
    }

    /// Write the content before a line feed and end the line.
    fn write_lf_boundary(&mut self, text: &str, start: usize, end: usize) -> Result<(), Stopped> {
        self.write_content(&text[start..end])?;
        self.pending_cr = false;
        self.write_newline()
    }

    /// Write a non-empty content fragment with this level's line prefix.
    fn write_content_fragment(&mut self, text: &str) -> Result<(), Stopped> {
        debug_assert!(!text.is_empty(), "a content fragment carries bytes");
        if self.at_line_start {
            self.parent.write_text(MEMBER_PREFIX)?;
            self.at_line_start = false;
        }
        self.parent.write_text(text)
    }

    /// Write a line feed, prefixing an empty line that ends here.
    fn write_newline(&mut self) -> Result<(), Stopped> {
        if self.at_line_start {
            self.parent.write_text(MEMBER_PREFIX)?;
        }
        self.at_line_start = true;
        self.parent.write_text("\n")
    }
}

impl ExceptionWrite for MemberWriter<'_> {
    fn write_text(&mut self, text: &str) -> Result<(), Stopped> {
        if text.is_empty() {
            return Ok(());
        }

        // A carriage return held from the previous fragment is a CRLF
        // terminator when this fragment starts with LF, and ordinary content
        // otherwise. Consuming the LF here, rather than recursing, keeps a
        // long run of line feeds from growing the call stack.
        let text = self.resolve_pending_cr(text)?;
        if text.is_empty() {
            return Ok(());
        }

        let mut start = 0;
        for (index, byte) in text.bytes().enumerate() {
            match byte {
                b'\r' => {
                    self.write_cr_boundary(text, start, index)?;
                    start = index + 1;
                }
                b'\n' => {
                    self.write_lf_boundary(text, start, index)?;
                    start = index + 1;
                }
                _ => {}
            }
        }
        self.write_content(&text[start..])
    }

    fn is_truncated(&self) -> bool {
        self.parent.is_truncated()
    }
}
