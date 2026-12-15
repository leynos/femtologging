//! Ordering evidence for the file worker's flush barrier.
//!
//! The worker must submit the records queued before a flush before it
//! acknowledges that flush. A writer that blocks its vector submission lets
//! the test observe the acknowledgement channel while the write is held, so
//! the ordering is read from the channel rather than inferred from timing.

use std::io::{self, Cursor, IoSlice, Seek, SeekFrom, Write};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use super::*;
use crate::formatter::DefaultFormatter;
use crate::level::FemtoLevel;
use crate::log_record::FemtoLogRecord;

/// Build a record command with the default formatter's stable rendering.
fn record(message: &str) -> FileCommand {
    FileCommand::Record(Box::new(FemtoLogRecord::new(
        "core",
        FemtoLevel::Info,
        message,
    )))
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
