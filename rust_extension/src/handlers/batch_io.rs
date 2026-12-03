//! Test-only prototype for vectored byte submission.
//!
//! EP-M2 will integrate this helper with the file and stream workers. Until
//! then, only its contract tests compile it; production workers do not use it.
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
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Submission {
    /// Every byte of every record was accepted.
    Complete,
    /// A terminal error occurred after `records_written` whole records.
    Failed {
        /// Number of whole records fully written before the error.
        records_written: usize,
        /// The first record left unfinished, and its accepted prefix.
        cursor: Cursor,
        /// The kind reported by the writer.
        error: io::ErrorKind,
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
                error: io::ErrorKind::InvalidInput,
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
                    error: io::ErrorKind::WriteZero,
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
                        error: io::ErrorKind::WriteZero,
                    };
                }
                cursor = next;
            }
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) => {
                return Submission::Failed {
                    records_written: cursor.record,
                    cursor,
                    error: err.kind(),
                };
            }
        }
    }
    Submission::Complete
}

#[cfg(test)]
#[path = "batch_io_tests.rs"]
mod batch_io_tests;
