//! Tests for the file worker's grouped vectored write path.
//!
//! Grouping must not change what a caller observes: the persisted bytes keep
//! logging order, the periodic flush points stay at the same record counts, a
//! rotation strategy that inspects each record still sees every one, and a
//! record that cannot be written is discarded rather than retried forever.

use std::io::{self, Cursor, IoSlice, Seek, SeekFrom, Write};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use super::*;
use crate::formatter::DefaultFormatter;
use crate::level::FemtoLevel;

/// Writer that records offered slice counts and can cap its accepted prefix.
struct RecordingWriter {
    /// Bytes accepted, in order.
    buffer: Cursor<Vec<u8>>,
    /// Number of flush calls.
    flushes: usize,
    /// Number of `write_vectored` calls.
    vectored_calls: usize,
    /// Largest slice count offered in one `write_vectored` call.
    widest_offer: usize,
    /// Maximum bytes accepted per call; `usize::MAX` accepts everything.
    max_prefix: usize,
    /// 1-based call number that reports a terminal error, once; zero disables.
    fail_on_call: usize,
    /// Calls attempted so far.
    calls: usize,
}

impl Default for RecordingWriter {
    fn default() -> Self {
        Self {
            buffer: Cursor::new(Vec::new()),
            flushes: 0,
            vectored_calls: 0,
            widest_offer: 0,
            max_prefix: usize::MAX,
            fail_on_call: 0,
            calls: 0,
        }
    }
}

impl RecordingWriter {
    /// Build a writer with the given per-call prefix cap.
    fn capped(max_prefix: usize) -> Self {
        Self {
            max_prefix,
            ..Self::default()
        }
    }

    /// Build a writer whose `call`th submission fails once.
    fn failing_on_call(call: usize) -> Self {
        Self {
            fail_on_call: call,
            ..Self::default()
        }
    }
}

impl Write for RecordingWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.write_vectored(&[IoSlice::new(buf)])
    }

    fn write_vectored(&mut self, bufs: &[IoSlice<'_>]) -> io::Result<usize> {
        self.vectored_calls += 1;
        self.calls += 1;
        self.widest_offer = self.widest_offer.max(bufs.len());
        if self.fail_on_call != 0 && self.calls == self.fail_on_call {
            return Err(io::Error::from(io::ErrorKind::Other));
        }
        let mut accepted = 0;
        for buf in bufs {
            let take = self.max_prefix.saturating_sub(accepted).min(buf.len());
            accepted += take;
            self.buffer.write_all(&buf[..take])?;
            if accepted == self.max_prefix {
                break;
            }
        }
        Ok(accepted)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.flushes += 1;
        Ok(())
    }
}

impl Seek for RecordingWriter {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.buffer.seek(pos)
    }
}

/// Rotation strategy that records every formatted message it is shown.
#[derive(Default)]
struct PerRecordRotation {
    /// Messages passed to `before_write`, in order.
    seen: Vec<String>,
}

impl<W: Write + Seek> RotationStrategy<W> for PerRecordRotation {
    fn before_write(&mut self, _writer: &mut W, formatted: &str) -> io::Result<bool> {
        self.seen.push(formatted.to_owned());
        Ok(false)
    }
}

/// Build a record command with a stable logger and level.
fn record(message: &str) -> FileCommand {
    FileCommand::Record(Box::new(FemtoLogRecord::new(
        "core",
        FemtoLevel::Info,
        message,
    )))
}

/// Collect the writer's accepted bytes as text.
fn output(writer: &RecordingWriter) -> String {
    String::from_utf8(writer.buffer.get_ref().clone()).expect("output must be UTF-8")
}

/// Build a worker state over `writer` with the given flush interval.
fn state_with(
    writer: RecordingWriter,
    interval: usize,
) -> WorkerState<RecordingWriter, NoRotation> {
    WorkerState::new(writer, NoRotation, interval)
}

/// Flush-point table: interval, records, expected periodic flushes.
#[rstest::rstest]
#[case::disabled(0, 5, 0)]
#[case::every_record(1, 5, 5)]
#[case::every_two(2, 5, 2)]
#[case::boundary_crossed(3, 7, 2)]
#[case::larger_than_batch(64, 5, 0)]
fn grouped_batches_flush_at_record_boundaries(
    #[case] interval: usize,
    #[case] records: usize,
    #[case] expected_flushes: usize,
) {
    let mut state = state_with(RecordingWriter::default(), interval);
    let commands: Vec<FileCommand> = (0..records).map(|i| record(&format!("r{i}"))).collect();
    state.process_batch(&DefaultFormatter, commands);

    assert_eq!(
        state.writer.flushes, expected_flushes,
        "periodic flushes must follow completed record counts, not submission calls",
    );
    let expected: String = (0..records)
        .map(|i| format!("core [INFO] r{i}\n"))
        .collect();
    assert_eq!(output(&state.writer), expected);
}

/// A grouped batch is offered to the writer as one multi-slice call.
#[test]
fn grouped_batch_uses_one_vectored_call() {
    let mut state = state_with(RecordingWriter::default(), 0);
    state.process_batch(
        &DefaultFormatter,
        vec![record("a"), record("b"), record("c")],
    );

    assert_eq!(
        state.writer.vectored_calls, 1,
        "records in one segment must share a vectored submission",
    );
    assert_eq!(state.writer.widest_offer, 3);
}

/// A writer that accepts a tiny prefix still produces byte-identical output.
#[rstest::rstest]
#[case::one_byte(1)]
#[case::three_bytes(3)]
#[case::uneven_seven(7)]
fn capped_writer_preserves_grouped_output(#[case] max_prefix: usize) {
    let mut state = state_with(RecordingWriter::capped(max_prefix), 0);
    let commands: Vec<FileCommand> = (0..6).map(|i| record(&format!("r{i}"))).collect();
    state.process_batch(&DefaultFormatter, commands);

    let expected: String = (0..6).map(|i| format!("core [INFO] r{i}\n")).collect();
    assert_eq!(output(&state.writer), expected);
}

/// A rotation strategy without grouping permission sees every record.
#[test]
fn per_record_rotation_observes_each_record() {
    let mut state = WorkerState::new(RecordingWriter::default(), PerRecordRotation::default(), 0);
    state.process_batch(
        &DefaultFormatter,
        vec![record("first"), record("second"), record("third")],
    );

    assert_eq!(
        state.rotation.seen,
        vec![
            "core [INFO] first".to_owned(),
            "core [INFO] second".to_owned(),
            "core [INFO] third".to_owned(),
        ],
        "a strategy that may rotate must be shown every formatted record",
    );
    assert_eq!(
        output(&state.writer),
        "core [INFO] first\ncore [INFO] second\ncore [INFO] third\n",
    );
}

/// A record that fails is dropped and its successor is still attempted.
///
/// The warning must also report the loss: one dropped record out of the two
/// offered in the segment that failed.
#[test]
#[serial_test::serial]
fn failed_record_is_dropped_and_the_successor_is_written() {
    super::super::test_support::install_test_logger();
    // With an interval of one record per segment, the second submission is the
    // second record alone. The writer fails it once, so the worker must discard
    // that record, warn, and still write the third.
    let mut state = state_with(RecordingWriter::failing_on_call(2), 1);
    state.process_batch(
        &DefaultFormatter,
        vec![record("one"), record("two"), record("three")],
    );

    let text = output(&state.writer);
    assert!(
        text.contains("core [INFO] one\n"),
        "record one must be kept"
    );
    assert!(
        !text.contains("core [INFO] two"),
        "the failing record must be discarded, not replayed: {text:?}",
    );
    assert!(
        text.contains("core [INFO] three\n"),
        "the worker must resume at the failed record's successor: {text:?}",
    );

    let logs = super::super::test_support::take_logged_messages();
    let warning = logs
        .iter()
        .find(|log| log.message.contains("FemtoFileHandler write error"))
        .expect("a failed record must be reported");
    // The interval-one writer submits the failing record as its own segment,
    // so the reported share is one of one rather than one of the batch.
    assert!(
        warning.message.contains("1 of 1 records dropped"),
        "the warning must report the dropped share: {}",
        warning.message,
    );
}

/// A failure inside a multi-record segment reports the dropped share.
///
/// With no periodic flush interval, the three records are submitted as one
/// segment. The writer fails the first record, so the warning must say that
/// one of the three offered records was dropped, not just that an error
/// occurred.
#[test]
#[serial_test::serial]
fn a_multi_record_segment_warning_reports_the_dropped_share() {
    super::super::test_support::install_test_logger();
    let mut state = state_with(RecordingWriter::failing_on_call(1), 0);
    state.process_batch(
        &DefaultFormatter,
        vec![record("one"), record("two"), record("three")],
    );

    let text = output(&state.writer);
    assert!(
        !text.contains("core [INFO] one"),
        "the failing record must be discarded: {text:?}",
    );
    assert!(
        text.contains("core [INFO] two\n") && text.contains("core [INFO] three\n"),
        "the successors must still be written: {text:?}",
    );

    let logs = super::super::test_support::take_logged_messages();
    let warning = logs
        .iter()
        .find(|log| log.message.contains("FemtoFileHandler write error"))
        .expect("a failed record must be reported");
    assert!(
        warning.message.contains("1 of 3 records dropped"),
        "the warning must report the dropped share: {}",
        warning.message,
    );
}

/// Writer that reports when it has entered a write and waits to be released.
///
/// It lets a test hold the worker inside the submission and observe that the
/// flush acknowledgement is still pending, which proves the ordering rather
/// than inferring it from how fast threads happen to run.
struct BlockingWrite {
    /// Bytes the writer accepts.
    buffer: Cursor<Vec<u8>>,
    /// Signalled once a write has been entered.
    entered: mpsc::Sender<()>,
    /// Whether the test has released the write, with its own condition
    /// variable so the release and the wait share one mutex.
    gate: ReleaseGate,
}

/// A release flag and the condition variable that announces it.
type ReleaseGate = Arc<(Mutex<bool>, Condvar)>;

impl BlockingWrite {
    /// Build a writer that blocks its first vector submission.
    fn new() -> (Self, mpsc::Receiver<()>, ReleaseGate) {
        let (entered_tx, entered_rx) = mpsc::channel();
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let writer = Self {
            buffer: Cursor::new(Vec::new()),
            entered: entered_tx,
            gate: Arc::clone(&gate),
        };
        (writer, entered_rx, gate)
    }
}

impl Write for BlockingWrite {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.buffer.write(buf)
    }

    fn write_vectored(&mut self, bufs: &[IoSlice<'_>]) -> io::Result<usize> {
        let _ = self.entered.send(());
        let (lock, changed) = &*self.gate;
        let mut released = lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        while !*released {
            released = changed
                .wait_timeout(released, Duration::from_secs(5))
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .0;
        }
        let mut written = 0;
        for buf in bufs {
            written += self.buffer.write(buf)?;
        }
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Seek for BlockingWrite {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.buffer.seek(pos)
    }
}

/// The flush acknowledgement cannot arrive while a record is still being written.
///
/// The worker handles the record's write before the flush command, so while
/// that write is held the acknowledgement channel must still be empty. This is
/// recorded at the source, independent of how the scenario's threads happen to
/// be scheduled.
#[test]
fn acknowledgement_waits_for_the_preceding_write_to_finish() {
    let (writer, entered, gate) = BlockingWrite::new();
    let mut state = WorkerState::new(writer, NoRotation, 0);
    let (ack_tx, ack_rx) = bounded(1);
    let worker = std::thread::spawn(move || {
        state.process_batch(
            &DefaultFormatter,
            vec![record("held"), FileCommand::Flush(ack_tx)],
        );
    });
    entered
        .recv_timeout(Duration::from_secs(5))
        .expect("the worker must enter the held write");
    assert!(
        ack_rx.try_recv().is_err(),
        "the flush must not be acknowledged while its preceding write is held",
    );
    let (lock, changed) = &*gate;
    *lock
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = true;
    changed.notify_all();
    worker.join().expect("the worker thread must finish");
    assert!(
        ack_rx
            .try_recv()
            .expect("the flush must be acknowledged once the write finishes")
            .is_ok(),
        "the flush result must report success",
    );
}

/// An explicit flush acknowledges only after its preceding records are written.
#[test]
fn explicit_flush_follows_submission_of_preceding_records() {
    let mut state = state_with(RecordingWriter::default(), 0);
    let (ack_tx, ack_rx) = bounded(1);
    state.process_batch(
        &DefaultFormatter,
        vec![record("before"), FileCommand::Flush(ack_tx)],
    );

    assert_eq!(output(&state.writer), "core [INFO] before\n");
    assert_eq!(state.writer.flushes, 1);
    assert!(
        ack_rx
            .try_recv()
            .expect("the flush must be acknowledged")
            .is_ok()
    );
}

/// A successful explicit flush restarts the periodic-flush count.
#[test]
fn explicit_flush_resets_the_periodic_count() {
    let mut state = state_with(RecordingWriter::default(), 2);
    let (ack_tx, ack_rx) = bounded(1);
    state.process_batch(
        &DefaultFormatter,
        vec![record("one"), FileCommand::Flush(ack_tx)],
    );
    assert!(ack_rx.try_recv().expect("acknowledged").is_ok());
    assert_eq!(
        state.writer.flushes, 1,
        "the explicit flush is the only one"
    );

    // One more record must not flush: the count restarted at zero after the
    // explicit flush, so the next periodic boundary is two records away.
    state.process_batch(&DefaultFormatter, vec![record("two")]);
    assert_eq!(state.writer.flushes, 1);
    state.process_batch(&DefaultFormatter, vec![record("three")]);
    assert_eq!(state.writer.flushes, 2);
}
