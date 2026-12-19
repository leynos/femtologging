//! Flush requests for the file handler.
//!
//! A flush travels the same queue as a record, so its acknowledgement proves
//! the worker has handled everything buffered ahead of it. The enqueue and the
//! acknowledgement share one deadline but are reported separately: a request
//! that never reached the worker and a request the worker never answered point
//! at different faults.

use std::io;
use std::time::{Duration, Instant};

#[cfg(all(any(test, feature = "test-util"), not(loom)))]
use crate::handler::HandlerError;
use crate::handler::{
    DEFAULT_FLUSH_TIMEOUT, FlushContext, QueueFlushFailure, capped_deadline, deadline_after,
    flush_command_until,
};
#[cfg(all(any(test, feature = "test-util"), not(loom)))]
use crate::sync::TrySendError;
use crate::sync::{Receiver, RecvTimeoutError, SendTimeoutError, bounded};

use super::{FemtoFileHandler, FileCommand, FlushOutcome};

impl FemtoFileHandler {
    /// Flush the worker's buffer, waiting up to one second. Returns `true` only when the flush
    /// is confirmed in time; `false` if the handler is closed, unreachable or the flush fails.
    pub fn flush(&self) -> bool {
        matches!(self.flush_outcome(), FlushOutcome::Acknowledged)
    }

    /// Flush and report why the attempt finished.
    ///
    /// The Python binding records this outcome so an operator can tell a
    /// timed-out flush from a flush of an already-closed handler, which the
    /// public `bool` cannot express.
    pub(crate) fn flush_outcome(&self) -> FlushOutcome {
        let now = Instant::now();
        let Some(deadline) = deadline_after(now, DEFAULT_FLUSH_TIMEOUT) else {
            // The clock sits at the end of its representable range, so no
            // acknowledgement can be waited for.
            return FlushOutcome::AckTimedOut;
        };
        self.flush_outcome_at(deadline, &mut Instant::now)
    }

    /// Flush the worker, waiting no longer than the context's deadline.
    ///
    /// The wait also stops at [`DEFAULT_FLUSH_TIMEOUT`], so a bare `flush()`
    /// keeps the second it documents and a barrier flush cannot outlive the
    /// deadline it was given. Time is sampled from the context, so a barrier
    /// test controls this handler's deadline transition as well as the
    /// logger's.
    pub(crate) fn flush_by(&self, context: &FlushContext) -> bool {
        let Some(deadline) = context.deadline() else {
            return false;
        };
        matches!(
            self.flush_outcome_at(deadline, &mut || context.now()),
            FlushOutcome::Acknowledged
        )
    }

    /// Flush against `deadline`, sampling each queue wait from `now`.
    ///
    /// Production passes [`Instant::now`] here; tests pass a scripted source,
    /// so a stalled worker queue can be shown to consume exactly the budget
    /// the caller supplied rather than a fresh copy for each wait.
    #[cfg(test)]
    pub(super) fn flush_by_at(&self, deadline: Instant, now: &mut dyn FnMut() -> Instant) -> bool {
        matches!(
            self.flush_outcome_at(deadline, now),
            FlushOutcome::Acknowledged
        )
    }

    /// Classify one flush attempt bounded by `deadline`.
    ///
    /// The enqueue and the acknowledgement share one deadline but are reported
    /// separately: a request that never reached the worker and a request the
    /// worker answered too late point at different faults.
    fn flush_outcome_at(
        &self,
        deadline: Instant,
        now: &mut dyn FnMut() -> Instant,
    ) -> FlushOutcome {
        // Whichever comes first — the caller's deadline or this handler's own
        // budget — is the one instant both waits below share.
        let effective = capped_deadline(deadline, now(), DEFAULT_FLUSH_TIMEOUT);
        // Bind first: a guard in the `match` scrutinee lives through the send.
        let tx = self.tx.lock().clone();
        let Some(tx) = tx else {
            return FlushOutcome::Closed;
        };

        // `flush_command_until` reports only that admission failed, so the send
        // error is kept here to tell a dead worker from a full queue.
        let mut admission_failure = None;
        let outcome = flush_command_until(effective, now, |budget| {
            let (ack_tx, ack_rx) = bounded(1);
            match tx.send_timeout(FileCommand::Flush(ack_tx), budget) {
                Ok(()) => Some(move |budget| Some(Self::classify_acknowledgement(&ack_rx, budget))),
                Err(err) => {
                    admission_failure = Some(err);
                    None
                }
            }
        });
        match outcome {
            Ok(outcome) => outcome,
            Err(QueueFlushFailure::Enqueue) => match admission_failure {
                Some(SendTimeoutError::Disconnected(_)) => FlushOutcome::Disconnected,
                _ => FlushOutcome::EnqueueTimedOut,
            },
            // Either the closure's own receive timed out, or it returned an
            // answer the shared helper saw arrive after the deadline. Both are
            // a late acknowledgement from this handler's point of view.
            Err(QueueFlushFailure::Acknowledgement) => FlushOutcome::AckTimedOut,
        }
    }

    /// Classifies the worker's answer to a flush request.
    ///
    /// `budget` is what remains of the shared deadline, not a fresh timeout, so
    /// a slow enqueue leaves the acknowledgement less to spend.
    fn classify_acknowledgement(
        ack_rx: &Receiver<io::Result<()>>,
        budget: Duration,
    ) -> FlushOutcome {
        match ack_rx.recv_timeout(budget) {
            Ok(Ok(())) => FlushOutcome::Acknowledged,
            Ok(Err(_)) => FlushOutcome::Failed,
            Err(RecvTimeoutError::Timeout) => FlushOutcome::AckTimedOut,
            // The worker dropped the acknowledgement sender without answering,
            // which means it died between accepting the request and replying.
            Err(RecvTimeoutError::Disconnected) => FlushOutcome::Disconnected,
        }
    }
}

#[cfg(all(any(test, feature = "test-util"), not(loom)))]
impl FemtoFileHandler {
    /// Enqueue the production flush command and return a waiter for the benchmark.
    ///
    /// This test-only seam separates queue admission from the worker's
    /// acknowledgement for the flush-handoff diagnostic. It sends the same
    /// [`FileCommand::Flush`] as the public caller, using `try_send` so a full
    /// queue reports [`HandlerError::QueueFull`] and a closed or disconnected
    /// handler reports [`HandlerError::Closed`]. The returned waiter takes a
    /// budget, caps it at the one-second native flush timeout, and rejects an
    /// acknowledgement observed after that deadline.
    ///
    /// # Errors
    ///
    /// Returns [`HandlerError::QueueFull`] if the queue cannot accept the
    /// marker immediately, or [`HandlerError::Closed`] if the handler has no
    /// connected sender.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::io::Cursor;
    /// use std::time::Duration;
    /// use _femtologging_rs::{DefaultFormatter, FemtoFileHandler, TestConfig};
    ///
    /// let config = TestConfig::new(Cursor::new(Vec::new()), DefaultFormatter);
    /// let handler = FemtoFileHandler::with_writer_for_test(config);
    /// let waiter = handler.prepare_flush_for_test().expect("flush admitted");
    /// waiter(Duration::from_secs(1)).expect("worker acknowledges flush");
    /// handler.close();
    /// ```
    pub fn prepare_flush_for_test(
        &self,
    ) -> Result<impl FnOnce(Duration) -> io::Result<()> + Send + 'static + use<>, HandlerError>
    {
        let tx = self.tx.lock().clone().ok_or(HandlerError::Closed)?;
        let (ack_tx, ack_rx) = bounded(1);
        tx.try_send(FileCommand::Flush(ack_tx))
            .map_err(|error| match error {
                TrySendError::Full(_) => HandlerError::QueueFull,
                TrySendError::Disconnected(_) => HandlerError::Closed,
            })?;
        Ok(move |budget: Duration| {
            wait_for_file_acknowledgement(&ack_rx, budget.min(DEFAULT_FLUSH_TIMEOUT))
        })
    }
}

/// Wait for one file-worker acknowledgement within `budget`.
#[cfg(all(any(test, feature = "test-util"), not(loom)))]
fn wait_for_file_acknowledgement(
    ack_rx: &Receiver<io::Result<()>>,
    budget: Duration,
) -> io::Result<()> {
    let Some(deadline) = deadline_after(Instant::now(), budget) else {
        return Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "flush acknowledgement deadline overflowed",
        ));
    };
    let result = match ack_rx.recv_timeout(budget) {
        Ok(result) => result,
        Err(RecvTimeoutError::Timeout) => {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "flush acknowledgement timed out",
            ));
        }
        Err(RecvTimeoutError::Disconnected) => {
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "flush acknowledgement channel disconnected",
            ));
        }
    };
    if Instant::now() > deadline {
        return Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "flush acknowledgement arrived after its deadline",
        ));
    }
    result
}

#[cfg(all(test, not(loom)))]
mod tests {
    //! Coverage for the file handler's prepared flush seam.

    use super::super::flush_ack_support::BlockingFlushWriter;
    use super::*;
    use crate::formatter::DefaultFormatter;
    use crate::handler::FemtoHandlerTrait;
    use crate::handlers::file::{OverflowPolicy, TestConfig};
    use crate::level::FemtoLevel;
    use crate::log_record::FemtoLogRecord;
    use rstest::rstest;
    use std::io::{Cursor, Seek, SeekFrom, Write};
    use std::sync::{Arc, Barrier, mpsc};
    use std::thread;

    /// A writer whose flush reports an I/O failure.
    struct FailingFlush(Cursor<Vec<u8>>);

    impl Write for FailingFlush {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.write(buf)
        }

        fn flush(&mut self) -> io::Result<()> {
            Err(io::Error::other("flush failed"))
        }
    }

    impl Seek for FailingFlush {
        fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
            self.0.seek(pos)
        }
    }

    /// Build a handler held before its first receive by `entered` and `release`.
    fn gated_handler(entered: &Arc<Barrier>, release: &Arc<Barrier>) -> FemtoFileHandler {
        let mut config = TestConfig::new(Cursor::new(Vec::new()), DefaultFormatter);
        config.capacity = 1;
        config.overflow_policy = OverflowPolicy::Block;
        let entered = Arc::clone(entered);
        let release = Arc::clone(release);
        config.before_receive = Some(Arc::new(move || {
            entered.wait();
            release.wait();
        }));
        FemtoFileHandler::with_writer_for_test(config)
    }

    /// Admission failures distinguish a full queue from a closed handler.
    #[rstest]
    #[case::full_queue(true)]
    #[case::closed_handler(false)]
    fn admission_errors_reflect_queue_state(#[case] fill_queue: bool) {
        if fill_queue {
            let entered = Arc::new(Barrier::new(2));
            let release = Arc::new(Barrier::new(2));
            let handler = gated_handler(&entered, &release);
            handler
                .handle(FemtoLogRecord::new("test", FemtoLevel::Info, "queued"))
                .expect("the gated queue accepts one record");
            entered.wait();
            let admission = handler.prepare_flush_for_test();
            release.wait();
            assert!(matches!(admission, Err(HandlerError::QueueFull)));
            handler.close();
        } else {
            let handler = FemtoFileHandler::with_writer_for_test(TestConfig::new(
                Cursor::new(Vec::new()),
                DefaultFormatter,
            ));
            handler.close();
            assert!(matches!(
                handler.prepare_flush_for_test(),
                Err(HandlerError::Closed)
            ));
        }
    }

    /// A worker flush error is returned by the prepared waiter.
    #[test]
    fn prepared_flush_reports_the_acknowledgement_error() {
        let handler = FemtoFileHandler::with_writer_for_test(TestConfig::new(
            FailingFlush(Cursor::new(Vec::new())),
            DefaultFormatter,
        ));
        let waiter = handler
            .prepare_flush_for_test()
            .expect("the empty queue accepts a flush");
        let error = waiter(Duration::from_secs(1)).expect_err("the worker flush must fail");
        assert_eq!(error.kind(), io::ErrorKind::Other);
        handler.close();
    }

    /// The waiter follows earlier records and outlives a closed handler.
    #[test]
    fn prepared_flush_is_fifo_and_outlives_the_handler() {
        let (started_tx, started_rx) = mpsc::channel();
        let writer = BlockingFlushWriter::new(started_tx);
        let mut config = TestConfig::new(writer.clone(), DefaultFormatter);
        config.capacity = 4;
        config.flush_interval = 16;
        config.overflow_policy = OverflowPolicy::Block;
        let handler = FemtoFileHandler::with_writer_for_test(config);
        handler
            .handle(FemtoLogRecord::new("test", FemtoLevel::Info, "first"))
            .expect("the queue accepts the record");
        let waiter = handler
            .prepare_flush_for_test()
            .expect("the queue accepts the flush");
        let (done_tx, done_rx) = mpsc::channel();
        let waiter_thread = thread::spawn(move || {
            let _ = done_tx.send(waiter(Duration::from_secs(1)));
        });
        assert_eq!(
            started_rx
                .recv_timeout(Duration::from_secs(1))
                .expect("the flush must follow the record"),
            1
        );
        assert!(done_rx.recv_timeout(Duration::from_millis(50)).is_err());
        writer.release_all_flushes();
        done_rx
            .recv_timeout(Duration::from_secs(1))
            .expect("the released flush must be acknowledged")
            .expect("the acknowledgement must succeed");
        waiter_thread.join().expect("the waiter thread must finish");
        handler.close();
    }

    /// The waiter remains callable after the handler has closed.
    #[test]
    fn prepared_flush_waiter_survives_handler_close() {
        let handler = FemtoFileHandler::with_writer_for_test(TestConfig::new(
            Cursor::new(Vec::new()),
            DefaultFormatter,
        ));
        let waiter = handler
            .prepare_flush_for_test()
            .expect("the empty queue accepts a flush");
        handler.close();
        waiter(Duration::from_secs(1)).expect("the acknowledgement survives close");
    }

    /// The waiter's supplied budget is capped at the native one-second timeout.
    #[test]
    fn prepared_flush_waiter_caps_its_budget() {
        let (started_tx, _started_rx) = mpsc::channel();
        let writer = BlockingFlushWriter::new(started_tx);
        let handler = FemtoFileHandler::with_writer_for_test(TestConfig::new(
            writer.clone(),
            DefaultFormatter,
        ));
        let waiter = handler
            .prepare_flush_for_test()
            .expect("the queue accepts the flush");
        let began = Instant::now();
        let error = waiter(Duration::from_secs(5)).expect_err("the stalled worker cannot answer");
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert!(began.elapsed() >= Duration::from_millis(500));
        assert!(began.elapsed() < Duration::from_secs(2));
        writer.release_all_flushes();
        handler.close();
    }
}
