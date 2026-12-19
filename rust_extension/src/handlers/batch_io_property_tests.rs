//! Generated-evidence tests for the vectored-write helper.
//!
//! These cases generate slice counts, lengths, byte budgets, and failure
//! schedules so a cursor bug at an awkward boundary is found without
//! hand-enumerating combinations. The scripted tables live beside them in
//! `batch_io_tests.rs`.

use std::io::{self, IoSlice, Write};

use proptest::prelude::*;

use super::support::{Reply, ScriptedWriter, Step, flattened, oracle, records, schedule};
use super::*;

/// Record lengths that straddle the byte ceiling, alone or in a pair.
///
/// A plain `0..2048` length generator cannot reach `MAX_SEGMENT_BYTES` within
/// the record-count bound, so the byte rule would pass even if enforcement
/// disappeared. These lengths put a record exactly at the ceiling, one byte
/// over it, and two records whose sum crosses it, including an oversized first
/// record that must still be admitted alone.
fn ceiling_lengths() -> impl Strategy<Value = usize> {
    prop_oneof![
        Just(MAX_SEGMENT_BYTES),
        Just(MAX_SEGMENT_BYTES + 1),
        Just(MAX_SEGMENT_BYTES / 2),
        Just(MAX_SEGMENT_BYTES / 2 + 1),
        Just(1usize),
    ]
}

/// One record's bytes: usually short, sometimes sized against the ceiling.
fn record_bytes() -> impl Strategy<Value = Vec<u8>> {
    prop_oneof![
        6 => prop::collection::vec(any::<u8>(), 0..2048),
        1 => ceiling_lengths().prop_flat_map(|len| prop::collection::vec(any::<u8>(), len)),
    ]
}

/// Writer that accepts bytes up to a budget, then fails at zero progress.
struct BudgetWriter {
    /// Bytes still accepted before the writer starts failing.
    remaining: usize,
    /// Bytes accepted so far.
    written: Vec<u8>,
    /// Calls that accepted no bytes.
    stalled_calls: usize,
}

impl Write for BudgetWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.write_vectored(&[IoSlice::new(buf)])
    }

    fn write_vectored(&mut self, bufs: &[IoSlice<'_>]) -> io::Result<usize> {
        if self.remaining == 0 {
            self.stalled_calls += 1;
            return Err(io::Error::from(io::ErrorKind::Other));
        }
        let mut accepted = 0;
        for buf in bufs {
            let take = self.remaining.saturating_sub(accepted).min(buf.len());
            self.written.extend_from_slice(&buf[..take]);
            accepted += take;
            if accepted == self.remaining {
                break;
            }
        }
        self.remaining -= accepted;
        Ok(accepted)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Records the submission counts as completed under `budget`.
///
/// Each non-empty record needs its whole length to fit in the remaining
/// budget; the record that does not fit is discarded and every later
/// non-empty record then fails at zero progress and is discarded too. Empty
/// records complete without writing, so they count wherever they appear.
fn records_within(lines: &[Vec<u8>], budget: usize) -> usize {
    let mut state = BudgetState {
        remaining: budget,
        is_exhausted: false,
    };
    lines.iter().filter(|line| state.counts(line)).count()
}

/// The oracle's running budget while it walks the record list.
struct BudgetState {
    /// Bytes the writer will still accept.
    remaining: usize,
    /// Whether a record has already failed and later writes report zero.
    is_exhausted: bool,
}

impl BudgetState {
    /// Report whether `line` counts as completed, updating the budget.
    fn counts(&mut self, line: &[u8]) -> bool {
        if line.is_empty() {
            return true;
        }
        if self.is_exhausted {
            return false;
        }
        if line.len() > self.remaining {
            self.is_exhausted = true;
            return false;
        }
        self.remaining -= line.len();
        self.is_exhausted = self.remaining == 0;
        true
    }
}

proptest! {
    /// A byte budget that runs out mid-segment never replays accepted bytes,
    /// discards exactly the unfinished record, and reports the completed count.
    #[test]
    fn submit_segment_never_replays_and_counts_completed_records(
        lines in prop::collection::vec(prop::collection::vec(any::<u8>(), 0..256), 0..128),
        budget in 0usize..4096,
    ) {
        let total: usize = lines.iter().map(Vec::len).sum();
        let accepted = budget.min(total);
        let mut writer = BudgetWriter {
            remaining: accepted,
            written: Vec::new(),
            stalled_calls: 0,
        };
        let outcome = submit_segment(&mut writer, &lines);
        let flat = flattened(&lines);
        prop_assert_eq!(&writer.written, &flat[..accepted], "accepted bytes must be an exact prefix");
        prop_assert_eq!(outcome.completed_records, records_within(&lines, accepted));
        if accepted < total {
            // Each record after the budget is attempted once and discarded;
            // the writer must not be asked again after that attempt.
            prop_assert!(outcome.first_error.is_some(), "a terminal error must be reported");
            prop_assert!(writer.stalled_calls <= lines.len(), "attempts must be bounded by the record count");
        }
    }
}

proptest! {
    /// For any short-write schedule, accepted bytes match the flattened oracle
    /// with no duplication or reordering.
    #[test]
    fn accepted_bytes_match_the_flattened_oracle(
        lines in prop::collection::vec(prop::collection::vec(any::<u8>(), 0..256), 0..128),
        schedule in schedule(),
    ) {
        let script: Vec<Reply> = schedule
            .iter()
            .map(Reply::from)
            .collect();
        let mut writer = ScriptedWriter::new(script);
        let outcome = write_vectored_all(&mut writer, &lines);
        let expected = oracle(&lines, &schedule);
        prop_assert_eq!(&writer.written, &expected, "accepted bytes diverged from the oracle");
        if expected.len() == flattened(&lines).len() {
            prop_assert!(matches!(outcome, Submission::Complete));
        } else {
            prop_assert!(matches!(outcome, Submission::Failed {
                error, ..
            } if error.kind() == io::ErrorKind::WriteZero), "zero progress must fail with WriteZero");
        }
    }
}

/// Empty records are complete even when the first nonempty write fails.
#[rstest::rstest]
#[case::zero(Reply::Accept(0), io::ErrorKind::WriteZero)]
#[case::terminal(Reply::Fail(io::ErrorKind::BrokenPipe), io::ErrorKind::BrokenPipe)]
fn leading_empty_records_are_complete_on_failure(
    #[case] reply: Reply,
    #[case] error: io::ErrorKind,
) {
    let lines = records(&[b"", b"", b"payload"]);
    let mut writer = ScriptedWriter::new(vec![reply]);
    assert!(matches!(
        write_vectored_all(&mut writer, &lines),
        Submission::Failed {
            records_written: 2,
            cursor: Cursor {
                record: 2,
                offset: 0
            },
            error: actual,
        } if actual.kind() == error
    ));
    assert!(writer.written.is_empty());
}

/// The byte oracle matches termination and script-exhaustion semantics.
#[rstest::rstest]
#[case::zero_stops(vec![Step::Accept(2), Step::Accept(0), Step::Accept(3)], b"ab")]
#[case::exhaustion_finishes(vec![Step::Accept(2)], b"abcdef")]
#[case::completion_ignores_later_zero(vec![Step::Accept(6), Step::Accept(0)], b"abcdef")]
fn schedule_boundaries_preserve_the_expected_bytes(
    #[case] schedule: Vec<Step>,
    #[case] expected: &[u8],
) {
    let lines = records(&[b"abc", b"def"]);
    let script = schedule.iter().map(Reply::from).collect();
    let mut writer = ScriptedWriter::new(script);
    let outcome = write_vectored_all(&mut writer, &lines);
    assert_eq!(writer.written, expected);
    assert_eq!(oracle(&lines, &schedule), expected);
    assert_eq!(matches!(outcome, Submission::Complete), expected.len() == 6);
}

proptest! {
    /// A record can fail part-way through and a later record still complete.
    ///
    /// The writer accepts everything before the failing record, then a prefix
    /// of that record, then fails. The oracle keeps the accepted prefix,
    /// removes only the failed record's remainder, and rejoins the later
    /// records: no accepted byte is replayed and the successor is attempted.
    #[test]
    fn submit_segment_resumes_after_a_partial_failure(
        lines in proptest::collection::vec(proptest::collection::vec(any::<u8>(), 1..32), 1..9),
        fail_index in 0usize..8,
        prefix in 0usize..32,
    ) {
        let fail_index = fail_index % lines.len();
        let prefix = prefix % lines[fail_index].len();
        let before: usize = lines[..fail_index].iter().map(Vec::len).sum();
        let mut script = Vec::new();
        if before > 0 {
            script.push(Reply::Accept(before));
        }
        if prefix > 0 {
            script.push(Reply::Accept(prefix));
        }
        script.push(Reply::Fail(io::ErrorKind::Other));
        script.push(Reply::Accept(usize::MAX));

        let mut writer = ScriptedWriter::new(script);
        let outcome = submit_segment(&mut writer, &lines);
        let flat = flattened(&lines);
        let mut expected = flat[..before].to_vec();
        expected.extend_from_slice(&lines[fail_index][..prefix]);
        expected.extend_from_slice(&flat[before + lines[fail_index].len()..]);

        prop_assert_eq!(writer.written, expected);
        prop_assert_eq!(outcome.completed_records, lines.len() - 1);
        prop_assert!(outcome.first_error.is_some());
    }
}

proptest! {
    /// A segment never exceeds its record cap, and never crosses its byte
    /// ceiling once it holds a record.
    ///
    /// The ceiling is only meaningful when the segment is non-empty: an empty
    /// segment always accepts the line, which is how one record larger than
    /// `MAX_SEGMENT_BYTES` still gets submitted as its own segment.
    #[test]
    fn segment_never_exceeds_its_bounds(
        lines in prop::collection::vec(record_bytes(), 0..96),
        record_cap in 1usize..96,
    ) {
        let mut segment = Segment::new();
        let mut accepted = 0usize;
        let mut bytes = 0usize;
        for line in lines {
            let len = line.len();
            match segment.push(line, record_cap) {
                Ok(()) => {
                    accepted += 1;
                    bytes += len;
                    prop_assert!(segment.len() <= record_cap, "record cap exceeded");
                    prop_assert!(
                        accepted == 1 || bytes <= MAX_SEGMENT_BYTES,
                        "byte ceiling crossed with more than one record",
                    );
                }
                Err(returned) => {
                    // A refusal is valid only when the segment is full by
                    // record count, or the line would cross the byte ceiling
                    // with at least one record already held.
                    let over_bytes = accepted > 0 && bytes + returned.len() > MAX_SEGMENT_BYTES;
                    prop_assert!(
                        segment.len() >= record_cap || over_bytes,
                        "a line was refused by a segment with room",
                    );
                }
            }
        }
        prop_assert!(segment.len() <= record_cap);
        let taken = segment.take();
        prop_assert_eq!(taken.len(), accepted);
        prop_assert!(segment.is_empty());
    }
}
