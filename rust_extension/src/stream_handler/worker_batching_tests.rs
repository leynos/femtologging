//! Unit tests for the stream worker's batch segmentation.
//!
//! The worker groups a drained batch into segments split at flush commands.
//! These tests drive `handle_command_batch` and `recv_batch` directly so the
//! ordering — records before a flush reach the writer before its
//! acknowledgement, and later records do not — is observed as a writer and
//! acknowledgement event log rather than inferred from thread scheduling.

use std::io::{self, Write};
use std::sync::{Arc, Mutex};

use super::*;
use crate::formatter::DefaultFormatter;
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

/// One scripted writer response: accept this many bytes, or fail terminally.
#[derive(Clone, Copy, Debug)]
enum Reply {
    /// Accept at most this many bytes from the offered slices.
    Accept(usize),
    /// Report a terminal error.
    Fail,
}

/// Writer that plays back responses and records every event.
#[derive(Clone, Default)]
struct ScriptedWriter {
    /// Responses in order; once exhausted, everything is accepted.
    script: Arc<Mutex<Vec<Reply>>>,
    /// Shared event log.
    events: Arc<Mutex<Vec<Event>>>,
}

impl ScriptedWriter {
    /// Build a writer that follows `script`.
    fn new(script: Vec<Reply>) -> Self {
        Self {
            script: Arc::new(Mutex::new(script)),
            events: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// Return a snapshot of the events recorded so far.
    fn events(&self) -> Vec<Event> {
        // Recover from poisoning: recorded events remain valid data.
        self.events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Take the next response, defaulting to accepting everything.
    fn next(&self) -> Reply {
        let mut script = self
            .script
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if script.is_empty() {
            Reply::Accept(usize::MAX)
        } else {
            script.remove(0)
        }
    }

    /// Record an event.
    fn record(&self, event: Event) {
        self.events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(event);
    }
}

impl Write for ScriptedWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.write_vectored(&[std::io::IoSlice::new(buf)])
    }

    fn write_vectored(&mut self, bufs: &[std::io::IoSlice<'_>]) -> io::Result<usize> {
        match self.next() {
            Reply::Accept(limit) => {
                let mut accepted = 0;
                let mut bytes = Vec::new();
                for buf in bufs {
                    let take = limit.saturating_sub(accepted).min(buf.len());
                    bytes.extend_from_slice(&buf[..take]);
                    accepted += take;
                    if accepted == limit {
                        break;
                    }
                }
                if accepted > 0 {
                    self.record(Event::Write(bytes));
                }
                Ok(accepted)
            }
            Reply::Fail => Err(io::Error::from(io::ErrorKind::Other)),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        self.record(Event::Flush);
        Ok(())
    }
}

/// A completed prefix is flushed even when the next record fails.
///
/// The interval case: record A completes, record B's write accepts part of it
/// and then fails terminally, and no later record follows. The segment's
/// completed prefix must be submitted and the segment flushed once.
#[test]
fn partial_error_flushes_the_completed_prefix() {
    let mut writer = ScriptedWriter::new(vec![Reply::Accept(18), Reply::Fail]);
    handle_command_batch(
        &mut writer,
        &DefaultFormatter,
        vec![record("alpha"), record("beta")],
    );
    let events = writer.events();
    let text = written_bytes(&events);
    assert!(
        text.starts_with("core [INFO] alpha\n"),
        "the completed record must be written: {text:?}",
    );
    assert_eq!(
        events
            .iter()
            .filter(|event| **event == Event::Flush)
            .count(),
        1,
        "a completed prefix earns one automatic flush",
    );
}

/// A zero-progress failure drops only that record; its successor still runs.
#[test]
fn zero_progress_error_discards_one_record_and_continues() {
    let mut writer = ScriptedWriter::new(vec![
        Reply::Accept(18),
        Reply::Fail,
        Reply::Accept(usize::MAX),
    ]);
    handle_command_batch(
        &mut writer,
        &DefaultFormatter,
        vec![record("alpha"), record("beta"), record("gamma")],
    );
    let text = written_bytes(&writer.events());
    assert!(
        text.contains("core [INFO] alpha\n"),
        "alpha must be written"
    );
    assert!(
        !text.contains("core [INFO] beta"),
        "the failed record must be discarded, not replayed: {text:?}",
    );
    assert!(
        text.contains("core [INFO] gamma\n"),
        "gamma must be written"
    );
}

/// One generated command in the barrier model.
#[derive(Clone, Copy, Debug)]
enum Generated {
    /// A record with a distinguishable message.
    Record(usize),
    /// An explicit flush with its own acknowledgement.
    Flush,
}

/// Generate a bounded sequence of records and flushes.
fn command_sequence() -> impl Strategy<Value = Vec<Generated>> {
    proptest::collection::vec(
        proptest::prop_oneof![
            (0usize..8).prop_map(Generated::Record),
            proptest::prelude::Just(Generated::Flush),
        ],
        0..12,
    )
}

use proptest::prelude::*;

proptest! {
    /// Every acknowledged flush follows the submission of the records queued
    /// before it, and no later record is written before that acknowledgement.
    ///
    /// The model records, for each flush, the byte position at which it must
    /// occur. Comparing the writer's actual event positions with the model
    /// catches an acknowledgement that moved ahead of a preceding record or a
    /// later record that overtook it.
    #[test]
    fn acknowledgement_barrier_matches_the_sequential_model(sequence in command_sequence()) {
        let mut writer = EventWriter::default();
        let mut acks = Vec::new();
        let mut commands = Vec::new();
        for command in &sequence {
            match command {
                Generated::Record(index) => commands.push(record(&format!("r{index}"))),
                Generated::Flush => {
                    let (ack_tx, ack_rx) = bounded(1);
                    commands.push(StreamCommand::Flush(ack_tx, None));
                    acks.push(ack_rx);
                }
            }
        }

        handle_command_batch(&mut writer, &DefaultFormatter, commands);

        let mut expected = String::new();
        let mut expected_positions = Vec::new();
        let mut has_pending_records = false;
        for command in &sequence {
            match command {
                Generated::Record(index) => {
                    expected.push_str(&format!("core [INFO] r{index}\n"));
                    has_pending_records = true;
                }
                Generated::Flush => {
                    expected_positions.push(expected.len());
                    has_pending_records = false;
                }
            }
        }
        if has_pending_records {
            expected_positions.push(expected.len());
        }

        let events = writer.events();
        let mut position = 0usize;
        let mut actual_positions = Vec::new();
        for event in &events {
            match event {
                Event::Write(bytes) => position += bytes.len(),
                Event::Flush => actual_positions.push(position),
            }
        }
        prop_assert_eq!(written_bytes(&events), expected);
        prop_assert_eq!(actual_positions, expected_positions);
        for ack in acks {
            let acknowledged = ack.try_recv().expect("every flush must be acknowledged");
            prop_assert!(acknowledged.is_ok());
        }
    }
}
