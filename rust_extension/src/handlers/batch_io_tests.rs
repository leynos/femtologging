//! Tests for the shared vectored-write helper.
//!
//! The rstest tables pin the specific shapes a real writer produces — full
//! writes, short writes, interruptions, zero progress, terminal errors at
//! record and byte boundaries — against a simple flattened-byte oracle. The
//! generated schedules that search the wider input space live beside this file
//! in `batch_io_property_tests.rs`.

use std::io;

use super::*;

use super::support::{Reply, ScalarWriter, ScriptedWriter, flattened, records};

/// A full write accepts every byte and reports completion.
#[test]
fn complete_write_accepts_every_byte() {
    let lines = records(&[b"a\n", b"bb\n", b"ccc\n"]);
    let mut writer = ScriptedWriter::new(vec![]);
    let outcome = write_vectored_all(&mut writer, &lines);
    assert!(matches!(outcome, Submission::Complete));
    assert_eq!(writer.written, flattened(&lines));
}

/// An all-empty input writes nothing and reports completion.
#[test]
fn all_empty_input_completes_without_writing() {
    let lines = records(&[b"", b"", b""]);
    let mut writer = ScriptedWriter::new(vec![]);
    assert!(matches!(
        write_vectored_all(&mut writer, &lines),
        Submission::Complete
    ));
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
    assert!(matches!(
        write_vectored_all(&mut writer, &lines),
        Submission::Complete
    ));
    assert_eq!(writer.written, b"hello\nworld\n");
}

/// An interruption is retried without consuming input.
#[test]
fn interruption_is_retried() {
    let lines = records(&[b"first\n", b"second\n"]);
    let mut writer = ScriptedWriter::new(vec![Reply::Interrupt, Reply::Accept(6)]);
    assert!(matches!(
        write_vectored_all(&mut writer, &lines),
        Submission::Complete
    ));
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
    assert!(matches!(
        outcome,
        Submission::Failed {
            records_written: 0,
            cursor: Cursor::START,
            error,
        } if error.kind() == io::ErrorKind::WriteZero
    ));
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
    let Submission::Failed {
        records_written: actual,
        cursor: actual_cursor,
        error,
    } = outcome
    else {
        panic!("a terminal error must produce a failed submission");
    };
    assert_eq!(actual, records_written);
    assert_eq!(actual_cursor, cursor);
    assert_eq!(error.kind(), io::ErrorKind::Other);
}

/// `WouldBlock` is returned rather than spun on.
#[test]
fn would_block_is_reported() {
    let lines = records(&[b"blocked\n"]);
    let mut writer = ScriptedWriter::new(vec![Reply::Fail(io::ErrorKind::WouldBlock)]);
    let outcome = write_vectored_all(&mut writer, &lines);
    assert!(
        matches!(
            &outcome,
            Submission::Failed { error, .. }
                if error.kind() == io::ErrorKind::WouldBlock
        ),
        "a blocked writer must be reported, not retried: {outcome:?}",
    );
}

/// A terminal error discards exactly the record it interrupted.
///
/// The writer accepts the first record, fails on the second, then accepts the
/// rest. The oracle removes only record two: accepted bytes are never replayed
/// and the record after the failure is still attempted.
#[test]
fn submit_segment_discards_only_the_failed_record() {
    let lines = records(&[b"one\n", b"two\n", b"three\n"]);
    let mut writer = ScriptedWriter::new(vec![
        Reply::Accept(4),
        Reply::Fail(io::ErrorKind::Other),
        Reply::Accept(usize::MAX),
    ]);
    let outcome = submit_segment(&mut writer, &lines);
    assert_eq!(writer.written, b"one\nthree\n");
    assert_eq!(outcome.completed_records, 2);
    assert!(
        outcome.first_error.is_some(),
        "the discarded record must be reported",
    );
}

/// A batch larger than the per-call bound is split into bounded offers.
#[test]
fn large_batches_are_split_into_bounded_offers() {
    let parts: Vec<Vec<u8>> = (0..(MAX_SLICES_PER_CALL * 2 + 5))
        .map(|index| format!("line-{index}\n").into_bytes())
        .collect();
    let mut writer = ScriptedWriter::new(vec![]);
    assert!(matches!(
        write_vectored_all(&mut writer, &parts),
        Submission::Complete
    ));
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
    assert!(matches!(
        write_vectored_all(&mut writer, &lines),
        Submission::Complete
    ));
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
    assert!(matches!(
        write_vectored_all(&mut writer, &lines),
        Submission::Complete
    ));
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

/// A terminal error keeps the writer's original message through the segment outcome.
#[test]
fn segment_outcome_preserves_the_original_error_message() {
    let lines = records(&[b"one\n", b"two\n"]);
    let mut writer = ScriptedWriter::new(vec![Reply::FailMessage("disk full".to_owned())]);
    let outcome = submit_segment(&mut writer, &lines);
    let error = outcome
        .first_error
        .expect("a failed segment reports its first error");
    assert_eq!(error.kind(), io::ErrorKind::Other);
    assert_eq!(error.to_string(), "disk full");
}
