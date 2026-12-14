//! Stream-worker tests for write failures and flush acknowledgements.
//!
//! A scripted writer plays back accept counts and terminal errors so the
//! worker's partial-progress contract is observed as an event sequence. Its
//! acknowledgement polling also provides the trace primitives for the
//! generated ordering model in `worker_barrier_tests.rs`.

use std::io::{self, Write};
use std::sync::{Arc, Mutex};

use crossbeam_channel::TryRecvError;

use super::*;
use crate::formatter::DefaultFormatter;
use crate::level::FemtoLevel;
use crate::log_record::FemtoLogRecord;
use crate::sync::{Receiver, bounded};

/// One observable event, in the order the worker produced it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Event {
    /// Bytes accepted by a write call.
    Write(Vec<u8>),
    /// A flush call.
    Flush,
    /// A flush acknowledgement, with whether the flush reported success.
    ///
    /// The writer polls the acknowledgement channels at each write and flush
    /// boundary, so an acknowledgement the worker has already sent is recorded
    /// at the first boundary after it, before any later write. That places the
    /// acknowledgement in the trace rather than inferring its position from
    /// the flush event.
    Ack(bool),
}

/// Build a record command with the default formatter's stable rendering.
pub(super) fn record(message: &str) -> StreamCommand {
    StreamCommand::Record(FemtoLogRecord::new("core", FemtoLevel::Info, message))
}

/// Concatenate the bytes of every `Write` event.
pub(super) fn written_bytes(events: &[Event]) -> String {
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
pub(super) enum Reply {
    /// Accept at most this many bytes from the offered slices.
    Accept(usize),
    /// Report a terminal error.
    Fail,
}

/// Writer that plays back responses and records every event.
#[derive(Clone, Default)]
pub(super) struct ScriptedWriter {
    /// Responses in order; once exhausted, everything is accepted.
    script: Arc<Mutex<Vec<Reply>>>,
    /// Shared event log.
    events: Arc<Mutex<Vec<Event>>>,
    /// Acknowledgement channels not yet observed.
    pending_acks: Arc<Mutex<Vec<Receiver<io::Result<()>>>>>,
    /// The terminal error every flush reports, if any.
    flush_error: Option<io::ErrorKind>,
}

impl ScriptedWriter {
    /// Build a writer that follows `script` and whose flushes succeed.
    pub(super) fn new(script: Vec<Reply>) -> Self {
        Self {
            script: Arc::new(Mutex::new(script)),
            events: Arc::new(Mutex::new(Vec::new())),
            pending_acks: Arc::new(Mutex::new(Vec::new())),
            flush_error: None,
        }
    }

    /// Build a writer whose flushes report `kind`.
    fn with_failing_flush(script: Vec<Reply>, kind: io::ErrorKind) -> Self {
        Self {
            flush_error: Some(kind),
            ..Self::new(script)
        }
    }

    /// Return a snapshot of the events recorded so far.
    pub(super) fn events(&self) -> Vec<Event> {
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

    /// Register an acknowledgement channel to observe at the next boundary.
    pub(super) fn register_ack(&self, ack: Receiver<io::Result<()>>) {
        self.pending_acks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(ack);
    }

    /// Record every acknowledgement the worker has already sent.
    ///
    /// The worker sends an acknowledgement synchronously, after the flush and
    /// before it handles another command. Polling here, on the worker's own
    /// thread and before the next write or flush, therefore observes that
    /// acknowledgement before any event that followed it, with no reliance on
    /// scheduler timing. A channel that is still empty stays pending.
    pub(super) fn poll_acks(&self) {
        let mut pending = self
            .pending_acks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut events = self
            .events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut index = 0;
        while index < pending.len() {
            match pending[index].try_recv() {
                Ok(result) => {
                    events.push(Event::Ack(result.is_ok()));
                    pending.remove(index);
                }
                Err(TryRecvError::Empty) => index += 1,
                // A sender dropped without acknowledging can never deliver;
                // discarding it keeps the pending list from growing.
                Err(TryRecvError::Disconnected) => {
                    pending.remove(index);
                }
            }
        }
    }
}

impl Write for ScriptedWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.write_vectored(&[std::io::IoSlice::new(buf)])
    }

    fn write_vectored(&mut self, bufs: &[io::IoSlice<'_>]) -> io::Result<usize> {
        self.poll_acks();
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
        self.poll_acks();
        self.record(Event::Flush);
        match self.flush_error {
            Some(kind) => Err(io::Error::from(kind)),
            None => Ok(()),
        }
    }
}

/// A completed prefix is flushed even when the next record fails.
///
/// The interval case: record A completes, record B's write accepts two of its
/// bytes and then fails terminally, and no later record follows. The accepted
/// prefix stays as best-effort output, the unfinished record is discarded, and
/// the segment is flushed once for the completed record. The warning reports
/// the one dropped record out of the two offered.
#[test]
#[serial_test::serial]
fn partial_error_flushes_the_completed_prefix() {
    crate::handlers::file::test_support::install_test_logger();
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
    let logs = crate::handlers::file::test_support::take_logged_messages();
    let warning = logs
        .iter()
        .find(|log| log.message.contains("FemtoStreamHandler write error"))
        .expect("a failed record must be reported");
    assert!(
        warning.message.contains("1 of 2 records dropped"),
        "the warning must report the dropped share: {}",
        warning.message,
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

/// A failed flush reports its error and later records still proceed.
///
/// The acknowledgement carries the writer's exact I/O result, so the caller
/// sees the failure rather than an empty success. Nothing after the failure
/// depends on the flush having worked: the remaining record is still written.
#[test]
fn failed_flush_acknowledges_the_error_and_later_records_proceed() {
    let mut writer = ScriptedWriter::with_failing_flush(
        vec![Reply::Accept(usize::MAX)],
        io::ErrorKind::BrokenPipe,
    );
    let (ack_tx, ack_rx) = bounded(1);
    handle_command_batch(
        &mut writer,
        &DefaultFormatter,
        vec![
            record("alpha"),
            StreamCommand::Flush(ack_tx, None),
            record("gamma"),
        ],
    );
    let acknowledged = ack_rx
        .try_recv()
        .expect("a failed flush must still be acknowledged");
    let error = match acknowledged {
        Ok(()) => panic!("the flush error must reach the caller, not become a success"),
        Err(error) => error,
    };
    assert_eq!(
        error.kind(),
        io::ErrorKind::BrokenPipe,
        "the acknowledgement must carry the writer's exact error",
    );
    let events = writer.events();
    let text = written_bytes(&events);
    assert!(
        text.contains("core [INFO] alpha\n"),
        "alpha must be written"
    );
    assert!(
        text.contains("core [INFO] gamma\n"),
        "a later record must proceed after a failed flush: {text:?}",
    );
    let flush_index = events
        .iter()
        .position(|event| *event == Event::Flush)
        .expect("the failed flush must appear in the trace");
    let gamma_index = events
        .iter()
        .position(|event| matches!(event, Event::Write(bytes) if bytes == b"core [INFO] gamma\n"))
        .expect("gamma must be written");
    assert!(
        gamma_index > flush_index,
        "gamma must be written after the failed flush",
    );
}
