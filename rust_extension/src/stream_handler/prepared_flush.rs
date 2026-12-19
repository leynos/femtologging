//! Test-only prepared flush admission for the stream handler.
//!
//! The flush-handoff diagnostic separates queue admission from the worker's
//! acknowledgement. This seam sends the same production [`StreamCommand::Flush`]
//! as the public caller, carrying any pending drop count, and returns a waiter
//! for the worker's answer. It exists only for tests and the benchmark; normal
//! flush callers and the worker path are unchanged.

use std::io;
use std::time::{Duration, Instant};

use crate::handler::{HandlerError, deadline_after};
use crate::sync::{Receiver, RecvTimeoutError, TrySendError, bounded};

use super::{FemtoStreamHandler, StreamCommand};

impl FemtoStreamHandler {
    /// Enqueue the production flush command and return a waiter for the benchmark.
    ///
    /// Admission uses `try_send`: a full queue returns
    /// [`HandlerError::QueueFull`] and a closed or disconnected handler returns
    /// [`HandlerError::Closed`]. Pending drops travel on the command and are
    /// restored when admission fails. The returned waiter takes a budget, caps
    /// it at this handler's configured flush timeout (one second by default),
    /// and rejects an acknowledgement observed after that deadline.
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
    /// use std::time::Duration;
    /// use _femtologging_rs::{DefaultFormatter, FemtoStreamHandler, StreamHandlerConfig};
    ///
    /// let handler = FemtoStreamHandler::with_test_config(
    ///     Vec::new(),
    ///     DefaultFormatter,
    ///     StreamHandlerConfig::default(),
    /// );
    /// let waiter = handler.prepare_flush_for_test().expect("flush admitted");
    /// waiter(Duration::from_secs(1)).expect("worker acknowledges flush");
    /// handler.close();
    /// ```
    pub fn prepare_flush_for_test(
        &self,
    ) -> Result<impl FnOnce(Duration) -> io::Result<()> + Send + 'static + use<>, HandlerError>
    {
        let tx = self.tx.lock().clone().ok_or(HandlerError::Closed)?;
        let pending_drops = self.warner.take_pending();
        let (ack_tx, ack_rx) = bounded(1);
        if let Err(error) = tx.try_send(StreamCommand::Flush(ack_tx, pending_drops)) {
            if let Some(count) = pending_drops {
                self.warner.restore_drops(count);
            }
            return Err(match error {
                TrySendError::Full(_) => HandlerError::QueueFull,
                TrySendError::Disconnected(_) => HandlerError::Closed,
            });
        }
        let native_timeout = self.flush_timeout;
        Ok(move |budget: Duration| {
            wait_for_stream_acknowledgement(&ack_rx, budget.min(native_timeout))
        })
    }
}

/// Wait for one stream-worker acknowledgement within `budget`.
fn wait_for_stream_acknowledgement(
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
    //! Coverage for the stream handler's prepared flush seam.

    use super::*;
    use crate::formatter::DefaultFormatter;
    use crate::handler::FemtoHandlerTrait;
    use crate::level::FemtoLevel;
    use crate::log_record::FemtoLogRecord;
    use crate::stream_handler::HandlerConfig;
    use proptest::prelude::*;
    use rstest::rstest;
    use std::io::Write;
    use std::sync::{Arc, Barrier, Mutex, PoisonError, mpsc};
    use std::thread;

    /// Writer that blocks each flush until released and records written bytes.
    struct BlockingWriter {
        /// Bytes accepted by the handler's writes.
        buffer: Arc<Mutex<Vec<u8>>>,
        /// Reports that the worker reached a flush.
        started: mpsc::Sender<()>,
        /// Waits for the test to release the blocked flush.
        release: Mutex<mpsc::Receiver<()>>,
    }

    impl BlockingWriter {
        fn new(
            buffer: Arc<Mutex<Vec<u8>>>,
            started: mpsc::Sender<()>,
            release: mpsc::Receiver<()>,
        ) -> Self {
            Self {
                buffer,
                started,
                release: Mutex::new(release),
            }
        }
    }

    impl Write for BlockingWriter {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.buffer
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            self.started.send(()).map_err(|_| {
                io::Error::new(io::ErrorKind::BrokenPipe, "started receiver disconnected")
            })?;
            self.release
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .recv()
                .map_err(|_| {
                    io::Error::new(io::ErrorKind::BrokenPipe, "release sender disconnected")
                })
        }
    }

    /// Writer whose flush reports an I/O failure.
    struct FailingFlush;

    impl Write for FailingFlush {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Err(io::Error::other("flush failed"))
        }
    }

    fn record(message: &str) -> FemtoLogRecord {
        FemtoLogRecord::new("test", FemtoLevel::Info, message)
    }

    /// Build a capacity-one handler held before its first receive by the barriers.
    fn gated_handler(entered: &Arc<Barrier>, release: &Arc<Barrier>) -> FemtoStreamHandler {
        let entered = Arc::clone(entered);
        let release = Arc::clone(release);
        let config = HandlerConfig {
            capacity: 1,
            before_receive: Some(Arc::new(move || {
                entered.wait();
                release.wait();
            })),
            ..HandlerConfig::default()
        };
        FemtoStreamHandler::with_config(Vec::new(), DefaultFormatter, config)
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
                .handle(record("queued"))
                .expect("queue accepts one record");
            entered.wait();
            let admission = handler.prepare_flush_for_test();
            release.wait();
            assert!(matches!(admission, Err(HandlerError::QueueFull)));
            handler.close();
        } else {
            let handler = FemtoStreamHandler::with_config(
                Vec::new(),
                DefaultFormatter,
                HandlerConfig::default(),
            );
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
        let handler = FemtoStreamHandler::with_config(
            FailingFlush,
            DefaultFormatter,
            HandlerConfig::default(),
        );
        let waiter = handler
            .prepare_flush_for_test()
            .expect("the empty queue accepts a flush");
        let error = waiter(Duration::from_secs(1)).expect_err("the worker flush must fail");
        assert_eq!(error.kind(), io::ErrorKind::Other);
        handler.close();
    }

    /// The waiter follows earlier records and runs on another thread.
    #[test]
    fn prepared_flush_is_fifo() {
        let buffer = Arc::new(Mutex::new(Vec::new()));
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let writer = BlockingWriter::new(Arc::clone(&buffer), started_tx, release_rx);
        let handler =
            FemtoStreamHandler::with_config(writer, DefaultFormatter, HandlerConfig::default());
        handler
            .handle(record("first"))
            .expect("queue accepts record");
        let waiter = handler
            .prepare_flush_for_test()
            .expect("the queue accepts the flush");
        let (done_tx, done_rx) = mpsc::channel();
        let waiter_thread = thread::spawn(move || {
            let _ = done_tx.send(waiter(Duration::from_secs(1)));
        });
        started_rx
            .recv_timeout(Duration::from_secs(1))
            .expect("the flush must follow the record");
        assert!(done_rx.recv_timeout(Duration::from_millis(50)).is_err());
        release_tx
            .send(())
            .expect("test release receiver connected");
        drop(release_tx);
        done_rx
            .recv_timeout(Duration::from_secs(1))
            .expect("the released flush must be acknowledged")
            .expect("the acknowledgement must succeed");
        waiter_thread.join().expect("the waiter thread must finish");
        assert_eq!(
            buffer
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .as_slice(),
            b"test [INFO] first\n"
        );
        handler.close();
    }

    /// The waiter remains callable after the handler has closed.
    #[test]
    fn prepared_flush_waiter_survives_handler_close() {
        let handler =
            FemtoStreamHandler::with_config(Vec::new(), DefaultFormatter, HandlerConfig::default());
        let waiter = handler
            .prepare_flush_for_test()
            .expect("the queue accepts the flush");
        handler.close();
        waiter(Duration::from_secs(1)).expect("the acknowledgement survives close");
    }

    /// The waiter's supplied budget is capped at the handler's native timeout.
    #[test]
    fn prepared_flush_waiter_caps_its_budget() {
        let (started_tx, _started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let writer = BlockingWriter::new(Arc::new(Mutex::new(Vec::new())), started_tx, release_rx);
        let config = HandlerConfig::default().with_timeout(Duration::from_millis(50));
        let handler = FemtoStreamHandler::with_config(writer, DefaultFormatter, config);
        let waiter = handler
            .prepare_flush_for_test()
            .expect("the queue accepts the flush");
        let began = Instant::now();
        let error = waiter(Duration::from_secs(5)).expect_err("the stalled worker cannot answer");
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert!(began.elapsed() >= Duration::from_millis(20));
        assert!(began.elapsed() < Duration::from_secs(1));
        drop(release_tx);
        handler.close();
    }

    // Pending drops travel on an admitted marker or return when admission fails.
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(32))]

        #[test]
        fn pending_drops_transfer_and_restore(count in 0u64..=64, outcome in 0u8..3) {
            let expected = (count > 0).then_some(count);
            match outcome {
                0 => {
                    let entered = Arc::new(Barrier::new(2));
                    let release = Arc::new(Barrier::new(2));
                    let handler = gated_handler(&entered, &release);
                    entered.wait();
                    for _ in 0..count {
                        handler.warner.record_drop();
                    }
                    let admission = handler.prepare_flush_for_test();
                    let pending_after = handler.warner.take_pending();
                    release.wait();
                    let result = match admission {
                        Ok(waiter) => waiter(Duration::from_secs(1)),
                        Err(error) => Err(io::Error::other(format!("admission: {error}"))),
                    };
                    handler.close();
                    prop_assert!(result.is_ok(), "prepared flush failed: {result:?}");
                    prop_assert_eq!(pending_after, None, "accepted drops leave the warner");
                }
                1 => {
                    let entered = Arc::new(Barrier::new(2));
                    let release = Arc::new(Barrier::new(2));
                    let handler = gated_handler(&entered, &release);
                    handler.handle(record("queued")).expect("queue accepts one record");
                    entered.wait();
                    for _ in 0..count {
                        handler.warner.record_drop();
                    }
                    let admission = handler.prepare_flush_for_test();
                    let pending_after = handler.warner.take_pending();
                    release.wait();
                    handler.close();
                    prop_assert!(
                        matches!(admission, Err(HandlerError::QueueFull)),
                        "a full queue must refuse the marker"
                    );
                    prop_assert_eq!(pending_after, expected, "failed admission restores drops");
                }
                _ => {
                    let handler = FemtoStreamHandler::with_config(
                        Vec::new(),
                        DefaultFormatter,
                        HandlerConfig::default(),
                    );
                    handler.close();
                    for _ in 0..count {
                        handler.warner.record_drop();
                    }
                    let admission = handler.prepare_flush_for_test();
                    let pending_after = handler.warner.take_pending();
                    prop_assert!(
                        matches!(admission, Err(HandlerError::Closed)),
                        "a closed handler must refuse the marker"
                    );
                    prop_assert_eq!(pending_after, expected, "closed admission leaves drops pending");
                }
            }
        }
    }
}
