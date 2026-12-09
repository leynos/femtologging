//! Flush-deadline tests for the stream handler.
//!
//! Most tests stall the worker inside the writer, so nothing can answer the
//! handler's flush marker until the test releases the writer. That makes two
//! budget properties deterministic: an acknowledgement whose budget was
//! already spent by admission returns without waiting, and a marker that never
//! enters a full queue hands its deferred drop count back to the warner. One
//! test uses a writer that never blocks, so the worker really answers, and
//! shows that an answer the caller only observes after the deadline is refused
//! rather than counted as confirmed.

use std::io::{self, Write};
use std::sync::{Arc, Condvar, Mutex, PoisonError, mpsc};
use std::time::{Duration, Instant};

use crate::formatter::DefaultFormatter;
use crate::handler::{FemtoHandlerTrait, FlushContext, HandlerError};
use crate::level::FemtoLevel;
use crate::log_record::FemtoLogRecord;
use crate::monotonic_clock::{SharedClock, system_clock};
use crate::rate_limited_warner::RateLimitedWarner;
use crate::stream_handler::{FemtoStreamHandler, HandlerConfig};
use crate::test_utils::flush_budget::{ScriptedClock, SharedScriptedClock, WarningClock};

use crate::handlers::file::test_support::{install_test_logger, take_logged_messages};

/// Writer whose `flush` blocks until the test releases it.
///
/// `write` succeeds immediately so the record that occupies the worker is
/// consumed from the queue; only the flush keeps the worker stalled.
#[derive(Clone)]
struct BlockingFlushWriter {
    /// State shared with every clone of the writer.
    state: Arc<BlockingFlushState>,
}

/// Coordination shared between the writer and the controlling test.
struct BlockingFlushState {
    /// Number assigned to each flush invocation.
    flushes: Mutex<usize>,
    /// Highest flush number the test has released.
    released: Mutex<usize>,
    /// Wakes blocked flush calls when the test advances `released`.
    release: Condvar,
    /// Reports each started flush to the controlling test.
    started: mpsc::Sender<usize>,
}

impl BlockingFlushWriter {
    /// Build a writer that reports each flush entry to `started`.
    fn new(started: mpsc::Sender<usize>) -> Self {
        Self {
            state: Arc::new(BlockingFlushState {
                flushes: Mutex::new(0),
                released: Mutex::new(0),
                release: Condvar::new(),
                started,
            }),
        }
    }

    /// Release every blocked flush call.
    fn release_all(&self) {
        *self
            .state
            .released
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = usize::MAX;
        self.state.release.notify_all();
    }
}

impl Write for BlockingFlushWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        let flush_number = {
            let mut flushes = self
                .state
                .flushes
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            *flushes += 1;
            *flushes
        };
        self.state.started.send(flush_number).map_err(|_| {
            io::Error::new(
                io::ErrorKind::BrokenPipe,
                "flush start receiver disconnected",
            )
        })?;

        let mut released = self
            .state
            .released
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        while *released < flush_number {
            released = self
                .state
                .release
                .wait(released)
                .unwrap_or_else(PoisonError::into_inner);
        }
        Ok(())
    }
}

/// Build a record for the tests.
fn record(message: &str) -> FemtoLogRecord {
    FemtoLogRecord::new("flush-budget", FemtoLevel::Info, message)
}

/// A budget already spent on admission leaves the acknowledgement nothing to
/// wait with, even though the handler's own timeout would still allow a wait.
#[test]
fn acknowledgement_stops_at_the_shared_deadline() {
    let (started_tx, started_rx) = mpsc::channel();
    let writer = BlockingFlushWriter::new(started_tx);
    let handler = FemtoStreamHandler::with_capacity_timeout(
        writer.clone(),
        DefaultFormatter,
        2,
        Duration::from_secs(1),
    );

    FemtoHandlerTrait::handle(&handler, record("occupies the worker"))
        .expect("the worker should take the first record");
    assert_eq!(
        started_rx
            .recv_timeout(Duration::from_secs(1))
            .expect("the worker must reach the writer"),
        1
    );
    // One queue slot is now taken, leaving the other for the flush marker.
    FemtoHandlerTrait::handle(&handler, record("occupies one queue slot"))
        .expect("the free slot should accept the second record");

    // Admission spends 600 ms of the handler's one-second budget, so the
    // marker is admitted with only the 400 ms that remain, and the
    // acknowledgement is offered what is left of the same deadline. That runs
    // out at the third sample, which is why the wait returns at once instead
    // of waiting out the full handler timeout.
    let mut clock = ScriptedClock::new(&[0, 600, 1_000]);
    let deadline = clock.deadline();
    let began = Instant::now();
    let confirmed = handler.flush_by_at(deadline, &mut || clock.now());

    assert!(
        !confirmed,
        "a worker blocked inside the writer cannot acknowledge this flush"
    );
    assert!(
        began.elapsed() < Duration::from_secs(1),
        "the acknowledgement must stop at the spent budget, not wait out the handler timeout"
    );
    assert_eq!(
        clock.samples(),
        3,
        "the cap, queue admission and acknowledgement must each sample the clock"
    );

    writer.release_all();
    handler.close();
}

/// A caller deadline shorter than the handler's own timeout bounds the flush
/// through the `flush_until` entry point the logger barrier calls.
#[test]
fn a_caller_deadline_shorter_than_the_handler_timeout_bounds_the_flush() {
    let (started_tx, started_rx) = mpsc::channel();
    let writer = BlockingFlushWriter::new(started_tx);
    let handler = FemtoStreamHandler::with_capacity_timeout(
        writer.clone(),
        DefaultFormatter,
        2,
        Duration::from_secs(5),
    );

    // Stall the worker inside the writer, so only its own budget can free it.
    FemtoHandlerTrait::handle(&handler, record("occupies the worker"))
        .expect("the worker should take the first record");
    assert_eq!(
        started_rx
            .recv_timeout(Duration::from_secs(1))
            .expect("the worker must reach the writer"),
        1
    );

    // The caller allows fifty milliseconds; the handler would allow five
    // seconds. The second sample is already past the caller's deadline, so
    // neither queue wait may block.
    let clock = Arc::new(SharedScriptedClock::new(&[0, 100]));
    let injected: SharedClock = clock.clone();
    let context = FlushContext::with_clock(
        clock.started_at(),
        Some(clock.deadline_within(Duration::from_millis(50))),
        injected,
    );

    let began = Instant::now();
    let confirmed = handler.flush_until(&context);
    let elapsed = began.elapsed();

    assert!(
        !confirmed,
        "a worker blocked inside the writer cannot acknowledge this flush"
    );
    assert!(
        elapsed < Duration::from_secs(1),
        "the caller's 50 ms deadline must bound the wait, not the handler's five-second timeout"
    );
    assert_eq!(
        clock.samples(),
        3,
        "the cap, queue admission and acknowledgement must each sample the context clock"
    );

    writer.release_all();
    handler.close();
}

/// A flush whose marker never enters a saturated queue must keep its due drop
/// count for the next warning, rather than swallowing it with the failed flush.
///
/// The installed test logger is process-wide, so this test must not overlap a
/// sibling — in this module or another handler's — that reads or replaces the
/// same buffer.
#[test]
#[serial_test::serial]
fn failed_flush_enqueue_reports_its_drops_on_the_next_warning() {
    install_test_logger();
    let clock = Arc::new(WarningClock::default());
    let warner = RateLimitedWarner::with_clock(Duration::from_secs(5), clock.clone());

    let (started_tx, started_rx) = mpsc::channel();
    let writer = BlockingFlushWriter::new(started_tx);
    let config = HandlerConfig {
        capacity: 1,
        flush_timeout: Duration::from_millis(100),
        warner,
        clock: system_clock(),
        batch: Default::default(),
        #[cfg(any(test, feature = "test-util"))]
        before_receive: None,
    };
    let handler = FemtoStreamHandler::with_config(writer.clone(), DefaultFormatter, config);

    FemtoHandlerTrait::handle(&handler, record("occupies the worker"))
        .expect("the worker should take the first record");
    assert_eq!(
        started_rx
            .recv_timeout(Duration::from_secs(1))
            .expect("the worker must reach the writer"),
        1
    );
    FemtoHandlerTrait::handle(&handler, record("occupies the only slot"))
        .expect("the free slot should accept one record");

    // The first drop is due and warns at once; the next two stay pending
    // because the interval has not elapsed.
    for _ in 0..3 {
        assert_eq!(
            FemtoHandlerTrait::handle(&handler, record("dropped")),
            Err(HandlerError::QueueFull),
            "a full queue must refuse every further record"
        );
    }

    // Let the interval elapse so the next flush is the vehicle for the count.
    clock.advance(Duration::from_secs(5));
    take_logged_messages();
    assert!(
        !handler.flush(),
        "a full queue must refuse the flush marker"
    );

    // One more dropped record makes the next warning due. The count it carries
    // is the restored one; the record dropped here supplies only one.
    assert_eq!(
        FemtoHandlerTrait::handle(&handler, record("dropped after the flush")),
        Err(HandlerError::QueueFull)
    );
    let warnings = take_logged_messages();
    assert!(
        warnings
            .iter()
            .any(|warning| warning.message.contains("2 log records dropped")),
        "the restored count must reach the next warning, saw {warnings:?}"
    );

    writer.release_all();
    handler.close();
}

/// An answer the caller only observes after the deadline must not confirm the
/// flush, even though the worker sent it and the receive took it.
///
/// The writer is a plain buffer, so the worker's flush completes at once and
/// the acknowledgement is genuinely ready when the caller's receive begins.
/// The zero-budget variant — an answer ready *before* the wait begins, received
/// with nothing left to wait with — is pinned in `handler_tests.rs`, because a
/// live worker cannot be scheduled to have answered that early.
#[test]
fn a_ready_acknowledgement_observed_after_the_deadline_does_not_confirm() {
    let handler = FemtoStreamHandler::with_capacity_timeout(
        Vec::new(),
        DefaultFormatter,
        2,
        Duration::from_secs(1),
    );

    // The first three samples sit at the start: the marker is admitted, the
    // answer is really received, and the handler's one-second budget is still
    // whole for both waits. Only the lateness sample sees the deadline passed.
    let mut clock = ScriptedClock::new(&[0, 0, 0, 31_000]);
    let deadline = clock.deadline();
    let began = Instant::now();
    let confirmed = handler.flush_by_at(deadline, &mut || clock.now());

    assert!(
        !confirmed,
        "an answer observed after the deadline must not confirm the flush"
    );
    assert!(
        began.elapsed() < Duration::from_secs(1),
        "the refusal must not wait out the handler's timeout"
    );
    assert_eq!(
        clock.samples(),
        4,
        "the cap, queue admission, acknowledgement and lateness check must each sample the clock"
    );

    handler.close();
}
