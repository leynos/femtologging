//! Stream-worker tests for write failures and acknowledgement barriers.
//!
//! A scripted writer plays back accept counts and terminal errors so the
//! worker's partial-progress and flush-barrier contracts are observed as an
//! event sequence. The generated model compares those positions with a
//! sequential model of the same command stream.

use std::io::{self, Write};
use std::sync::{Arc, Mutex};

use proptest::prelude::*;

use super::*;
use crate::formatter::DefaultFormatter;
use crate::level::FemtoLevel;
use crate::log_record::FemtoLogRecord;
use crate::sync::bounded;

/// One observable writer operation, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Event {
    /// Bytes accepted by a write call.
    Write(Vec<u8>),
    /// A flush call.
    Flush,
}

/// Build a record command with the default formatter's stable rendering.
fn record(message: &str) -> StreamCommand {
    StreamCommand::Record(FemtoLogRecord::new("core", FemtoLevel::Info, message))
}

/// Concatenate the bytes of every `Write` event.
fn written_bytes(events: &[Event]) -> String {
    let mut bytes = Vec::new();
    for event in events {
        if let Event::Write(chunk) = event {
            bytes.extend_from_slice(chunk);
        }
    }
    String::from_utf8(bytes).expect("formatted output must be UTF-8")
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
/// The interval case: record A completes, record B's write accepts two of its
/// bytes and then fails terminally, and no later record follows. The accepted
/// prefix stays as best-effort output, the unfinished record is discarded, and
/// the segment is flushed once for the completed record.
#[test]
fn partial_error_flushes_the_completed_prefix() {
    // 18 bytes is record A; two more are the start of record B's payload.
    let mut writer = ScriptedWriter::new(vec![Reply::Accept(20), Reply::Fail]);
    handle_command_batch(
        &mut writer,
        &DefaultFormatter,
        vec![record("alpha"), record("beta")],
    );
    let events = writer.events();
    let text = written_bytes(&events);
    assert!(
        text.starts_with("core [INFO] alpha\nco"),
        "record A and record B's accepted prefix must be kept: {text:?}",
    );
    assert!(
        !text.contains("core [INFO] beta\n"),
        "record B's remainder must be discarded, not replayed: {text:?}",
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
        let mut writer = ScriptedWriter::new(Vec::new());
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
        prop_assert_eq!(&actual_positions, &expected_positions);
        // `handle_flush_command` sends the acknowledgement synchronously,
        // immediately after `writer.flush()` and before returning to the
        // batch loop, so each `Event::Flush` above is also that flush's
        // acknowledgement position: no write can fall between them. The
        // position list therefore proves every acknowledgement follows its
        // preceding records and precedes the next record.
        let command_flushes = sequence
            .iter()
            .filter(|command| matches!(command, Generated::Flush))
            .count();
        prop_assert!(
            actual_positions.len() >= command_flushes,
            "every flush command must reach the writer",
        );
        for ack in acks {
            let acknowledged = ack.try_recv().expect("every flush must be acknowledged");
            prop_assert!(acknowledged.is_ok());
        }
    }
}
