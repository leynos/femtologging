//! The sink that enforces the aggregate output byte budget.
//!
//! Content is accepted through the full ceiling; on overflow the retained text
//! is shortened to leave room for the truncation marker, and no write after the
//! stop changes the output.

use core::fmt;

use super::super::ExceptionFormatLimits;
use super::{ExceptionWrite, OUTPUT_TRUNCATED_MARKER, Stopped, TRUNCATION_RESERVE};

/// The sink that enforces the aggregate output byte budget.
///
/// `max_bytes` is the ceiling for the finished output. Content is accepted up
/// to that ceiling, so a rendering that fits exactly is never marked. When a
/// write would overflow, the retained text is shortened to `body_limit` to
/// make room for a line feed and the marker.
pub(in crate::formatter::exception) struct BoundedWriter {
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
    pub(in crate::formatter::exception) fn new(limits: ExceptionFormatLimits) -> Self {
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
    pub(in crate::formatter::exception) fn into_string(self) -> String {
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
            self.output.push_str(text.get(..keep).unwrap_or_default());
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
