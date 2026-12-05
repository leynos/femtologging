//! Tests for the shared vectored-write helper.
//!
//! Two kinds of evidence live here. The rstest tables pin the specific shapes a
//! real writer produces — full writes, short writes, interruptions, zero
//! progress, terminal errors at record and byte boundaries — against a simple
//! flattened-byte oracle. The proptest case then generates slice counts, lengths
//! and short-write schedules so a cursor bug that only appears at an awkward
//! boundary is found without hand-enumerating every combination.

use std::io;

use proptest::prelude::*;

use super::*;

#[path = "batch_io_test_support.rs"]
mod support;

use support::{Reply, ScalarWriter, ScriptedWriter, Step, flattened, oracle, records, schedule};

/// A full write accepts every byte and reports completion.
#[test]
fn complete_write_accepts_every_byte() {
    let lines = records(&[b"a\n", b"bb\n", b"ccc\n"]);
    let mut writer = ScriptedWriter::new(vec![]);
    let outcome = write_vectored_all(&mut writer, &lines);
    assert_eq!(outcome, Submission::Complete);
    assert_eq!(writer.written, flattened(&lines));
}

/// An all-empty input writes nothing and reports completion.
#[test]
fn all_empty_input_completes_without_writing() {
    let lines = records(&[b"", b"", b""]);
    let mut writer = ScriptedWriter::new(vec![]);
    assert_eq!(
        write_vectored_all(&mut writer, &lines),
        Submission::Complete
    );
    assert!(writer.written.is_empty());
    assert!(writer.offered.is_empty(), "nothing should be offered");
}

/// Short writes advance exactly by the accepted count, never replaying bytes.
#[test]
fn short_writes_do_not_replay_bytes() {
    let lines = records(&[b"hello\n", b"world\n"]);
    let mut writer = ScriptedWriter::new(vec![
        Reply::Accept(3),
        Reply::Accept(4),
        Reply::Accept(2),
        Reply::Accept(8),
    ]);
    assert_eq!(
        write_vectored_all(&mut writer, &lines),
        Submission::Complete
    );
    assert_eq!(writer.written, b"hello\nworld\n");
}

/// An interruption is retried without consuming input.
#[test]
fn interruption_is_retried() {
    let lines = records(&[b"first\n", b"second\n"]);
    let mut writer = ScriptedWriter::new(vec![Reply::Interrupt, Reply::Accept(6)]);
    assert_eq!(
        write_vectored_all(&mut writer, &lines),
        Submission::Complete
    );
    assert_eq!(writer.written, flattened(&lines));
    assert_eq!(
        writer.offered.len(),
        3,
        "interrupt, partial write, remainder"
    );
}

/// Zero progress with bytes remaining reports `WriteZero`.
#[test]
fn zero_progress_reports_write_zero() {
    let lines = records(&[b"data\n"]);
    let mut writer = ScriptedWriter::new(vec![Reply::Accept(0)]);
    let outcome = write_vectored_all(&mut writer, &lines);
    assert_eq!(
        outcome,
        Submission::Failed {
            records_written: 0,
            cursor: Cursor::START,
            error: io::ErrorKind::WriteZero,
        }
    );
}

/// A terminal error after a whole record reports that record boundary.
#[rstest::rstest]
#[case::after_first_record(6, 1, Cursor { record: 1, offset: 0 })]
#[case::mid_second_record(8, 1, Cursor { record: 1, offset: 2 })]
#[case::before_any_byte(0, 0, Cursor::START)]
fn terminal_error_reports_progress(
    #[case] accepted_before_error: usize,
    #[case] records_written: usize,
    #[case] cursor: Cursor,
) {
    let lines = records(&[b"first\n", b"second\n", b"third\n"]);
    let script = (accepted_before_error > 0)
        .then_some(Reply::Accept(accepted_before_error))
        .into_iter()
        .chain([Reply::Fail(io::ErrorKind::Other)])
        .collect();
    let mut writer = ScriptedWriter::new(script);
    let outcome = write_vectored_all(&mut writer, &lines);
    assert_eq!(
        outcome,
        Submission::Failed {
            records_written,
            cursor,
            error: io::ErrorKind::Other,
        }
    );
}

/// `WouldBlock` is returned rather than spun on.
#[test]
fn would_block_is_reported() {
    let lines = records(&[b"blocked\n"]);
    let mut writer = ScriptedWriter::new(vec![Reply::Fail(io::ErrorKind::WouldBlock)]);
    let outcome = write_vectored_all(&mut writer, &lines);
    assert!(
        matches!(
            outcome,
            Submission::Failed {
                error: io::ErrorKind::WouldBlock,
                ..
            }
        ),
        "a blocked writer must be reported, not retried: {outcome:?}",
    );
}

/// A batch larger than the per-call bound is split into bounded offers.
#[test]
fn large_batches_are_split_into_bounded_offers() {
    let parts: Vec<Vec<u8>> = (0..(MAX_SLICES_PER_CALL * 2 + 5))
        .map(|index| format!("line-{index}\n").into_bytes())
        .collect();
    let mut writer = ScriptedWriter::new(vec![]);
    assert_eq!(
        write_vectored_all(&mut writer, &parts),
        Submission::Complete
    );
    assert_eq!(writer.written, flattened(&parts));
    assert!(
        writer
            .offered
            .iter()
            .all(|&count| count <= MAX_SLICES_PER_CALL),
        "no offer may exceed the per-call slice bound: {:?}",
        writer.offered,
    );
    assert!(writer.offered.len() >= 3, "the batch must be split");
}

/// A writer that only implements the scalar path is still correct.
///
/// This writer deliberately leaves `write_vectored` at the trait default, which
/// writes only the first nonempty slice, so the helper must loop rather than
/// assume all slices were handled.
#[test]
fn scalar_only_writer_is_correct() {
    let lines = records(&[b"one\n", b"two\n", b"three\n"]);
    let mut writer = ScalarWriter::default();
    assert_eq!(
        write_vectored_all(&mut writer, &lines),
        Submission::Complete
    );
    assert_eq!(writer.written, flattened(&lines));
}

/// A writer capped at a tiny prefix still yields byte-identical output.
#[rstest::rstest]
#[case::one_byte(1)]
#[case::three_bytes(3)]
#[case::uneven_seven(7)]
fn prefix_capped_writer_preserves_output(#[case] max_prefix: usize) {
    let lines: Vec<Vec<u8>> = (0..40u8)
        .map(|index| format!("record-{index}\n").into_bytes())
        .collect();
    let byte_count = flattened(&lines).len();
    let mut writer = ScriptedWriter::new(vec![Reply::Accept(max_prefix); byte_count]);
    assert_eq!(
        write_vectored_all(&mut writer, &lines),
        Submission::Complete
    );
    assert_eq!(writer.written, flattened(&lines));
}

/// The cursor's `advance` consumes whole records before a partial one.
#[test]
fn advance_moves_across_record_boundaries() {
    let lines = records(&[b"ab", b"cd", b"ef"]);
    // Two bytes land immediately after "ab".
    assert_eq!(
        advance(&lines, Cursor::START, 2),
        Cursor {
            record: 1,
            offset: 0
        }
    );
    // Three bytes: "ab" plus one of "cd".
    assert_eq!(
        advance(&lines, Cursor::START, 3),
        Cursor {
            record: 1,
            offset: 1
        }
    );
    // Starting mid-record, advance is relative to the current offset.
    let mid = Cursor {
        record: 1,
        offset: 1,
    };
    assert_eq!(
        advance(&lines, mid, 1),
        Cursor {
            record: 2,
            offset: 0
        }
    );
}

proptest! {
    /// For any short-write schedule, accepted bytes match the flattened oracle
    /// with no duplication or reordering.
    #[test]
    fn accepted_bytes_match_the_flattened_oracle(
        lines in prop::collection::vec(prop::collection::vec(any::<u8>(), 0..8), 0..12),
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
            prop_assert_eq!(outcome, Submission::Complete);
        } else {
            prop_assert!(matches!(outcome, Submission::Failed {
                error: io::ErrorKind::WriteZero, ..
            }), "zero progress must fail with WriteZero");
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
    assert_eq!(
        write_vectored_all(&mut writer, &lines),
        Submission::Failed {
            records_written: 2,
            cursor: Cursor {
                record: 2,
                offset: 0
            },
            error,
        }
    );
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
    assert_eq!(outcome == Submission::Complete, expected.len() == 6);
}
