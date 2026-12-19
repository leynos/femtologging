//! Vectored byte submission shared by the file and stream workers.
//!
//! A drained batch of records is a sequence of formatted lines. Submitting them
//! with one [`Write::write_vectored`] call lets a writer that supports scatter-
//! gather I/O accept several lines per system call, while a writer that
//! implements only the scalar fallback still writes them correctly, one slice
//! at a time.
//!
//! Two contracts matter here and both are subtle:
//!
//! - Progress. A vectored write may accept only a prefix of the offered bytes.
//!   [`write_vectored_all`] advances a cursor by the accepted count and keeps
//!   offering the remainder, so no accepted byte is ever written twice.
//! - Boundedness. A caller-supplied batch can be arbitrarily large, so the
//!   helper never hands the operating system an unbounded slice array; it
//!   splits work into chunks of at most [`MAX_SLICES_PER_CALL`].
//!
//! On a terminal error the helper reports how far it got: the number of whole
//! records written and the first record left unfinished. That lets the worker
//! drop exactly the failing record, warn once, and resume at the next one
//! rather than retrying bytes the writer already accepted.

use std::io::{self, IoSlice, Write};

/// Maximum number of slices offered to one `write_vectored` call.
///
/// A batch is bounded by the drain capacity anyway; keeping this small bounds a
/// single syscall's vector array without needing to consult the platform limit.
pub(crate) const MAX_SLICES_PER_CALL: usize = 64;

/// Position of the first byte not yet accepted, in record units.
///
/// Each entry of the record list is one formatted line; `record` is the index of
/// the first line with bytes still to write, and `offset` is how many of that
/// line's leading bytes the writer already accepted.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Cursor {
    /// Index of the first record with bytes still to write.
    pub(crate) record: usize,
    /// Bytes of that record already accepted.
    pub(crate) offset: usize,
}

impl Cursor {
    /// A cursor at the start of the first record.
    pub(crate) const START: Self = Self {
        record: 0,
        offset: 0,
    };
}

/// How a submission ended.
#[derive(Debug)]
pub(crate) enum Submission {
    /// Every byte of every record was accepted.
    Complete,
    /// A terminal error occurred after `records_written` whole records.
    Failed {
        /// Number of whole records fully written before the error.
        records_written: usize,
        /// The first record left unfinished, and its accepted prefix.
        cursor: Cursor,
        /// The original error reported by the writer.
        error: io::Error,
    },
}

/// Advance `cursor` by `accepted` bytes over `records`, skipping empty lines.
///
/// The accepted bytes are always a prefix of the bytes still remaining from
/// `cursor`, because the offered chunk starts exactly there, so consuming the
/// count record by record yields the new position.
fn advance(records: &[Vec<u8>], mut cursor: Cursor, accepted: usize) -> Cursor {
    let mut remaining = accepted;
    while let Some(line) = records.get(cursor.record) {
        let left = line.len().saturating_sub(cursor.offset);
        if remaining >= left {
            remaining -= left;
            cursor.record += 1;
            cursor.offset = 0;
        } else {
            cursor.offset += remaining;
            return cursor;
        }
    }
    cursor
}

/// Build the next chunk of at most [`MAX_SLICES_PER_CALL`] nonempty slices.
///
/// Returns the chunk's length, or `None` for an invalid byte offset. Empty
/// records do not consume a slot in the bounded vector array.
fn next_chunk<'a>(
    records: &'a [Vec<u8>],
    cursor: Cursor,
    buf: &mut [IoSlice<'a>; MAX_SLICES_PER_CALL],
) -> Option<usize> {
    let mut count = 0;
    let mut slots = buf.iter_mut();
    for (position, line) in records.iter().enumerate().skip(cursor.record) {
        let offset = if position == cursor.record {
            cursor.offset
        } else {
            0
        };
        let slice = line.get(offset..)?;
        if slice.is_empty() {
            continue;
        }
        let Some(slot) = slots.next() else {
            break;
        };
        *slot = IoSlice::new(slice);
        count += 1;
    }
    Some(count)
}

/// Write every record, advancing past short writes without replaying bytes.
///
/// Records are offered in order as vectored writes. A short write advances the
/// cursor by exactly the accepted count; an [`io::ErrorKind::Interrupted`] is
/// retried without advancing; zero progress with bytes remaining becomes
/// [`io::ErrorKind::WriteZero`]. Any other error, including
/// [`io::ErrorKind::WouldBlock`], is returned rather than spun on.
///
/// No slice array larger than [`MAX_SLICES_PER_CALL`] is ever offered, so a
/// batch larger than the platform's vector limit is split rather than failing.
///
/// # Examples
///
/// ```ignore
/// let lines = vec![b"a\n".to_vec(), b"b\n".to_vec()];
/// assert_eq!(write_vectored_all(&mut writer, &lines), Submission::Complete);
/// ```
pub(crate) fn write_vectored_all<W: Write + ?Sized>(
    writer: &mut W,
    records: &[Vec<u8>],
) -> Submission {
    // Empty records are already complete, including before the first error.
    let mut cursor = advance(records, Cursor::START, 0);
    let mut buf: [IoSlice<'_>; MAX_SLICES_PER_CALL] = [IoSlice::new(&[]); MAX_SLICES_PER_CALL];
    while cursor.record < records.len() {
        let chunk = next_chunk(records, cursor, &mut buf).and_then(|count| buf.get(..count));
        let Some(chunk) = chunk else {
            return Submission::Failed {
                records_written: cursor.record,
                cursor,
                error: io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "record offset exceeded the formatted line",
                ),
            };
        };
        if chunk.is_empty() {
            // Only empty lines remain; there is nothing to write.
            return Submission::Complete;
        }
        match writer.write_vectored(chunk) {
            Ok(0) => {
                return Submission::Failed {
                    records_written: cursor.record,
                    cursor,
                    error: io::Error::new(io::ErrorKind::WriteZero, "writer accepted no bytes"),
                };
            }
            Ok(accepted) => {
                let next = advance(records, cursor, accepted);
                if next == cursor {
                    // A writer that accepts bytes but does not advance the
                    // cursor cannot be trusted to make progress; stop rather
                    // than spinning. This is unreachable for a correct writer.
                    return Submission::Failed {
                        records_written: cursor.record,
                        cursor,
                        error: io::Error::new(
                            io::ErrorKind::WriteZero,
                            "writer reported progress without advancing",
                        ),
                    };
                }
                cursor = next;
            }
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) => {
                return Submission::Failed {
                    records_written: cursor.record,
                    cursor,
                    error: err,
                };
            }
        }
    }
    Submission::Complete
}

/// Maximum records one formatted segment retains before it is submitted.
///
/// The drain bound already caps a batch at [`DEFAULT_BATCH_CAPACITY`] commands,
/// but flushes split those batches and a caller may configure a larger drain,
/// so the segment carries its own record ceiling.
///
/// [`DEFAULT_BATCH_CAPACITY`]: super::batching::DEFAULT_BATCH_CAPACITY
pub(crate) const MAX_SEGMENT_RECORDS: usize = 64;

/// Maximum completed formatted bytes one segment retains.
///
/// Peak formatted storage is therefore one bounded segment plus the single
/// record currently being formatted. An oversized record is still valid: it is
/// submitted alone rather than split or rejected.
pub(crate) const MAX_SEGMENT_BYTES: usize = 256 * 1024;

/// Bounded group of formatted lines awaiting one submission.
///
/// Each line already carries the trailing newline the handler has always
/// written, so the bytes a segment submits are exactly the bytes the per-record
/// path produced.
#[derive(Default)]
pub(crate) struct Segment {
    /// Formatted lines in record order.
    lines: Vec<Vec<u8>>,
    /// Total bytes across `lines`.
    bytes: usize,
}

impl Segment {
    /// Create an empty segment.
    pub(crate) const fn new() -> Self {
        Self {
            lines: Vec::new(),
            bytes: 0,
        }
    }

    /// Report whether the segment holds no records.
    pub(crate) fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// Return the number of records held.
    pub(crate) fn len(&self) -> usize {
        self.lines.len()
    }

    /// Try to retain `line`, honouring `record_cap` and the byte ceiling.
    ///
    /// An empty segment always accepts the line, so one record larger than the
    /// byte ceiling is still submitted — alone, as its own segment. Otherwise a
    /// line that would exceed either bound is handed back for the caller to
    /// retry after submitting the current segment.
    ///
    /// # Errors
    ///
    /// Returns the line unchanged when the segment is full.
    pub(crate) fn push(&mut self, line: Vec<u8>, record_cap: usize) -> Result<(), Vec<u8>> {
        let is_full = self.lines.len() >= record_cap;
        let would_overflow = !self.lines.is_empty() && self.bytes + line.len() > MAX_SEGMENT_BYTES;
        if is_full || would_overflow {
            return Err(line);
        }
        self.bytes += line.len();
        self.lines.push(line);
        Ok(())
    }

    /// Remove and return the buffered lines, leaving the segment empty.
    pub(crate) fn take(&mut self) -> Vec<Vec<u8>> {
        self.bytes = 0;
        std::mem::take(&mut self.lines)
    }
}

/// Outcome of submitting one segment.
#[derive(Debug)]
pub(crate) struct SegmentOutcome {
    /// Records whose bytes, including the newline, were all accepted.
    pub(crate) completed_records: usize,
    /// Records offered in the segment, whether or not they completed.
    pub(crate) offered_records: usize,
    /// First terminal error, if any record was discarded.
    pub(crate) first_error: Option<io::Error>,
}

impl SegmentOutcome {
    /// Records that did not complete and were discarded.
    pub(crate) const fn dropped_records(&self) -> usize {
        self.offered_records.saturating_sub(self.completed_records)
    }
}

/// Submit every record, discarding each record that fails and resuming at its
/// successor.
///
/// Bytes a writer accepted before an error are never replayed, and the failing
/// record's remainder is dropped rather than retried, so a persistently failing
/// writer terminates after at most one attempt per record. The caller decides
/// how to warn and whether a flush follows; completed records are reported so
/// periodic flushing counts only whole records.
pub(crate) fn submit_segment<W: Write + ?Sized>(
    writer: &mut W,
    lines: &[Vec<u8>],
) -> SegmentOutcome {
    let mut progress = SubmissionProgress {
        offered_records: lines.len(),
        ..SubmissionProgress::default()
    };
    while let Some(remaining) = lines.get(progress.next_record..) {
        let Some(outcome) = attempt(writer, remaining) else {
            break;
        };
        progress.absorb(outcome, remaining.len());
    }
    progress.finish()
}

/// Running totals while one segment is submitted record by record.
#[derive(Default)]
struct SubmissionProgress {
    /// Records whose bytes, including the newline, were all accepted.
    completed_records: usize,
    /// Records offered in the segment.
    offered_records: usize,
    /// Index of the first record not yet attempted.
    next_record: usize,
    /// First terminal error, retained for the caller's warning.
    first_error: Option<io::Error>,
}

impl SubmissionProgress {
    /// Apply one submission's outcome to the running totals.
    ///
    /// A completed submission ends the loop by accounting for every offered
    /// record. A failed one counts the records it wrote and resumes at the
    /// failed record's successor, discarding exactly that unfinished record.
    fn absorb(&mut self, outcome: Submission, offered: usize) {
        match outcome {
            Submission::Complete => {
                self.completed_records += offered;
                self.next_record += offered;
            }
            Submission::Failed {
                records_written,
                cursor,
                error,
            } => {
                self.completed_records += records_written;
                // Later failures in one segment are consequences of the same
                // fault, so only the first is reported.
                self.first_error.get_or_insert(error);
                self.next_record += cursor.record + 1;
            }
        }
    }

    /// Report the totals as the caller-facing outcome.
    fn finish(self) -> SegmentOutcome {
        SegmentOutcome {
            completed_records: self.completed_records,
            offered_records: self.offered_records,
            first_error: self.first_error,
        }
    }
}

/// Offer `remaining` to the writer, or report that nothing is left.
///
/// An empty tail means every record was handled, which ends the submission
/// loop without inventing an outcome.
fn attempt<W: Write + ?Sized>(writer: &mut W, remaining: &[Vec<u8>]) -> Option<Submission> {
    if remaining.is_empty() {
        return None;
    }
    Some(write_vectored_all(writer, remaining))
}

#[cfg(test)]
#[path = "batch_io_test_support.rs"]
mod support;

#[cfg(test)]
#[path = "batch_io_tests.rs"]
mod batch_io_tests;

#[cfg(test)]
#[path = "batch_io_property_tests.rs"]
mod batch_io_property_tests;
