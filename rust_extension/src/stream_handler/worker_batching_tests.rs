//! Unit tests for the stream worker's batch segmentation.
//!
//! The worker groups a drained batch into segments split at flush commands.
//! These tests drive `handle_command_batch` and `recv_batch` directly so the
//! ordering — records before a flush reach the writer before its
//! acknowledgement, and later records do not — is observed as a writer and
//! acknowledgement event log rather than inferred from thread scheduling.

use std::io::{self, Write};
use std::sync::{Arc, Mutex};

use rstest::rstest;

use super::*;
use crate::formatter::DefaultFormatter;
use crate::handlers::batch_io::MAX_SEGMENT_BYTES;
use crate::level::FemtoLevel;
use crate::log_record::FemtoLogRecord;
use crate::sync::bounded;

/// One observable writer operation, in the order the worker performed it.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Event {
    /// Bytes accepted by `write_all`.
    Write(Vec<u8>),
    /// A `flush` call.
    Flush,
}

/// Writer that records every write and flush for order assertions.
#[derive(Clone, Default)]
struct EventWriter {
    /// Shared event log, cloned so the test keeps access after the worker owns it.
    events: Arc<Mutex<Vec<Event>>>,
}

impl EventWriter {
    /// Return a snapshot of the events recorded so far.
    fn events(&self) -> Vec<Event> {
        // Recover from poisoning: recorded events remain valid data.
        self.events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

impl Write for EventWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        // Recover from poisoning: recorded events remain valid data.
        self.events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(Event::Write(buf.to_vec()));
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        // Recover from poisoning: recorded events remain valid data.
        self.events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(Event::Flush);
        Ok(())
    }
}

/// Build a record command with the default formatter's stable rendering.
fn record(message: &str) -> StreamCommand {
    StreamCommand::Record(FemtoLogRecord::new("core", FemtoLevel::Info, message))
}

/// Collect the bytes written across every `Write` event, concatenated.
fn written_bytes(events: &[Event]) -> String {
    let mut bytes = Vec::new();
    for event in events {
        if let Event::Write(chunk) = event {
            bytes.extend_from_slice(chunk);
        }
    }
    String::from_utf8(bytes).expect("formatted output must be UTF-8")
}

/// Two records, a flush, then a third record: the first two are written and
/// flushed before the acknowledgement, and the third only afterwards.
#[test]
fn batch_splits_records_at_the_flush_acknowledgement() {
    let mut writer = EventWriter::default();
    let (ack_tx, ack_rx) = bounded(1);
    let commands = vec![
        record("first"),
        record("second"),
        StreamCommand::Flush(ack_tx, None),
    ];

    handle_command_batch(&mut writer, &DefaultFormatter, commands);
    assert!(
        ack_rx
            .try_recv()
            .expect("the flush must be acknowledged")
            .is_ok(),
        "the segment flush must report success"
    );

    // The segment preceding the flush is written, then the command's own
    // flush makes it visible; the flush is not duplicated.
    assert_eq!(
        written_bytes(&writer.events()),
        "core [INFO] first\ncore [INFO] second\n",
    );
    assert_eq!(
        writer
            .events()
            .iter()
            .filter(|e| **e == Event::Flush)
            .count(),
        1,
        "the explicit flush both closes the segment and acknowledges the caller",
    );
}

/// A record after the flush is written only after the acknowledgement.
#[test]
fn batch_writes_later_records_after_the_flush() {
    let mut writer = EventWriter::default();
    let (ack_tx, ack_rx) = bounded(1);
    let commands = vec![
        record("first"),
        StreamCommand::Flush(ack_tx, None),
        record("third"),
    ];

    handle_command_batch(&mut writer, &DefaultFormatter, commands);
    assert!(
        ack_rx.try_recv().expect("acknowledged").is_ok(),
        "the flush must succeed",
    );

    let events = writer.events();
    // The flush command's completion is the second event; the third record's
    // write must come after it.
    let flush_index = events
        .iter()
        .position(|e| *e == Event::Flush)
        .expect("the flush must appear in the log");
    let third_write = events
        .iter()
        .position(|e| matches!(e, Event::Write(bytes) if bytes == b"core [INFO] third\n"))
        .expect("the third record must be written");
    assert!(
        third_write > flush_index,
        "a record after the flush must not be written before its acknowledgement",
    );
}

/// Consecutive flushes each acknowledge once, with no records between them.
#[test]
fn batch_handles_consecutive_flushes() {
    let mut writer = EventWriter::default();
    let (first_tx, first_rx) = bounded(1);
    let (second_tx, second_rx) = bounded(1);
    let commands = vec![
        StreamCommand::Flush(first_tx, None),
        StreamCommand::Flush(second_tx, None),
    ];

    handle_command_batch(&mut writer, &DefaultFormatter, commands);
    assert!(first_rx.try_recv().expect("first ack").is_ok());
    assert!(second_rx.try_recv().expect("second ack").is_ok());
    // No record segment means no extra flush before either command flush; the
    // two command flushes are the only writer flushes.
    assert_eq!(
        writer
            .events()
            .iter()
            .filter(|e| **e == Event::Flush)
            .count(),
        2,
    );
}

/// A batch of records with no flush still submits and flushes its segment once.
#[test]
fn batch_flushes_a_trailing_segment_once() {
    let mut writer = EventWriter::default();
    handle_command_batch(
        &mut writer,
        &DefaultFormatter,
        vec![record("only"), record("more")],
    );

    assert_eq!(
        written_bytes(&writer.events()),
        "core [INFO] only\ncore [INFO] more\n",
    );
    assert_eq!(
        writer
            .events()
            .iter()
            .filter(|e| **e == Event::Flush)
            .count(),
        1,
        "a nonempty trailing segment is flushed exactly once",
    );
}

/// A disconnected acknowledgement receiver must not stop the worker.
#[test]
fn batch_tolerates_a_dropped_acknowledgement_receiver() {
    let mut writer = EventWriter::default();
    let (ack_tx, ack_rx) = bounded(1);
    drop(ack_rx);
    // No panic and the preceding record still reaches the writer.
    handle_command_batch(
        &mut writer,
        &DefaultFormatter,
        vec![record("kept"), StreamCommand::Flush(ack_tx, None)],
    );
    assert_eq!(written_bytes(&writer.events()), "core [INFO] kept\n");
}

/// An empty batch performs no writes and no flushes.
#[test]
fn batch_with_no_commands_does_nothing() {
    let mut writer = EventWriter::default();
    handle_command_batch(&mut writer, &DefaultFormatter, Vec::new());
    assert!(writer.events().is_empty());
}

/// Return the cumulative accepted-byte count at every flush.
fn flush_offsets(events: &[Event]) -> Vec<usize> {
    let mut accepted = 0;
    let mut offsets = Vec::new();
    for event in events {
        match event {
            Event::Write(bytes) => accepted += bytes.len(),
            Event::Flush => offsets.push(accepted),
        }
    }
    offsets
}

/// Every full record segment becomes visible before the next segment starts.
#[rstest]
#[case::one_full_segment(65, &[64, 65])]
#[case::two_full_segments(130, &[64, 128, 130])]
fn batch_flushes_at_record_boundaries(
    #[case] record_count: usize,
    #[case] flushed_record_counts: &[usize],
) {
    let messages: Vec<_> = (0..record_count).map(|i| format!("record-{i}")).collect();
    let lines: Vec<_> = messages
        .iter()
        .map(|message| format!("core [INFO] {message}\n"))
        .collect();
    let commands = messages.iter().map(|message| record(message)).collect();
    let mut writer = EventWriter::default();

    handle_command_batch(&mut writer, &DefaultFormatter, commands);

    let events = writer.events();
    let expected_offsets: Vec<usize> = flushed_record_counts
        .iter()
        .map(|count| lines.iter().take(*count).map(String::len).sum())
        .collect();
    assert_eq!(written_bytes(&events), lines.concat());
    assert_eq!(flush_offsets(&events), expected_offsets);
    assert_eq!(events.last(), Some(&Event::Flush));
}

/// A byte-full segment is flushed before the next record reaches the writer.
#[rstest]
fn batch_flushes_at_the_byte_boundary() {
    // Two formatted lines fit the ceiling exactly. The third must start a new
    // segment despite the drain remaining far below the record-count bound.
    let message_len = MAX_SEGMENT_BYTES / 2 - "core [INFO] \n".len();
    let messages = [
        "a".repeat(message_len),
        "b".repeat(message_len),
        "tail".into(),
    ];
    let expected: String = messages
        .iter()
        .map(|message| format!("core [INFO] {message}\n"))
        .collect();
    let commands = messages.iter().map(|message| record(message)).collect();
    let mut writer = EventWriter::default();

    handle_command_batch(&mut writer, &DefaultFormatter, commands);

    let events = writer.events();
    assert_eq!(written_bytes(&events), expected);
    assert_eq!(
        flush_offsets(&events),
        vec![MAX_SEGMENT_BYTES, expected.len()]
    );
    assert_eq!(events.last(), Some(&Event::Flush));
}
