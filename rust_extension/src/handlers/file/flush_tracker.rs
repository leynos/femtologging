//! Periodic flush accounting for the file worker.
//!
//! The tracker counts records written since the last flush and decides when a
//! periodic flush is due. Batch submission reports how many records a segment
//! completed, so the count follows whole records rather than submission calls:
//! a partly written record is not counted, because a flush must not claim it
//! became visible.

use std::io::{self, Write};

use log::warn;

/// Counts completed record writes and triggers periodic flushes.
pub(crate) struct FlushTracker {
    /// Counts writes since the last successful explicit or periodic flush.
    writes: usize,
    /// Flushes after this many writes; zero disables periodic flushing.
    flush_interval: usize,
}

impl FlushTracker {
    /// Starts a write counter with the configured periodic-flush interval.
    pub(crate) const fn new(flush_interval: usize) -> Self {
        Self {
            writes: 0,
            flush_interval,
        }
    }

    /// Records one write and propagates any flush error produced at the new
    /// interval boundary.
    pub(crate) fn record_write<W: Write>(&mut self, writer: &mut W) -> io::Result<()> {
        self.record_writes(writer, 1)
    }

    /// Records `completed` whole records and flushes when their count reaches
    /// the interval boundary.
    ///
    /// A batched submission reports only records whose bytes, including the
    /// newline, were fully accepted. Segment splitting keeps the count from
    /// passing a boundary without flushing, so the sequence of flush points is
    /// identical to the per-record path.
    pub(crate) fn record_writes<W: Write>(
        &mut self,
        writer: &mut W,
        completed: usize,
    ) -> io::Result<()> {
        if completed == 0 {
            return Ok(());
        }
        self.writes += completed;
        self.flush_if_due(writer).map_err(|e| {
            warn!(
                "FemtoFileHandler flush error after write {}/{}: {e}",
                self.writes, self.flush_interval
            );
            e
        })?;
        Ok(())
    }

    /// Number of further records that may be written before a flush is due.
    ///
    /// Returns `usize::MAX` when periodic flushing is disabled, so a caller can
    /// cap a segment with `min(records_until_flush(), its own ceiling)` without
    /// special-casing zero.
    pub(crate) const fn records_until_flush(&self) -> usize {
        if self.flush_interval == 0 {
            return usize::MAX;
        }
        // `checked_rem` keeps the remainder available without the disallowed
        // `%` operator; the divisor is non-zero here, so `None` is unreachable
        // and a full interval is the safe answer if it ever occurred.
        match self.writes.checked_rem(self.flush_interval) {
            None | Some(0) => self.flush_interval,
            Some(remainder) => self.flush_interval - remainder,
        }
    }

    /// Restarts periodic-flush counting after a successful flush.
    pub(crate) const fn reset(&mut self) {
        self.writes = 0;
    }

    /// Determines whether a flush should occur.
    ///
    /// A flush is due when the interval is positive, at least one write has
    /// occurred, and the write count is a multiple of the interval.
    const fn should_flush(&self) -> bool {
        self.flush_interval != 0
            && self.writes > 0
            && self.writes.is_multiple_of(self.flush_interval)
    }

    /// Flushes the writer only when the configured write count is due.
    fn flush_if_due<W: Write>(&self, writer: &mut W) -> io::Result<()> {
        if self.should_flush() {
            writer.flush()?;
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "flush_tracker_tests.rs"]
mod flush_tracker_tests;
