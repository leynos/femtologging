//! Unit tests for the file handler implementation.
//!
//! These tests verify the wiring between configuration and worker threads as
//! well as basic flushing behaviour.

use super::test_support::{impl_unsupported_seek, install_test_logger, take_logged_messages};
use super::*;
use crate::handler::HandlerError;
use crate::log_record::FemtoLogRecord;
use log::Level;
use rstest::rstest;
use serial_test::serial;
use std::io::{self, Cursor, Write};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, Mutex, mpsc};
use std::thread;
use std::time::Duration;

mod test_support;
use self::test_support::FailingRotation;

/// Writer backed by a mutex-protected byte buffer for file-handler tests.
#[derive(Clone, Default)]
struct SharedBuf {
    /// Bytes written by the handler and inspected by the test.
    buffer: Arc<Mutex<Vec<u8>>>,
}

impl SharedBuf {
    /// Return the UTF-8 contents of the buffer.
    ///
    /// Recovers from lock poisoning: the bytes remain valid data.
    fn contents(&self) -> Result<String, std::string::FromUtf8Error> {
        let buffer = self
            .buffer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        String::from_utf8(buffer.clone())
    }
}

impl Write for SharedBuf {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        // Recover from poisoning: the buffer contents remain valid data.
        self.buffer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.buffer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .flush()
    }
}

impl_unsupported_seek!(SharedBuf);

/// Rotation strategy that counts each rotation attempt.
struct CountingRotation {
    /// Shared counter updated when the strategy is invoked.
    calls: Arc<AtomicUsize>,
}

impl CountingRotation {
    fn new(calls: Arc<AtomicUsize>) -> Self {
        Self { calls }
    }
}

impl RotationStrategy<SharedBuf> for CountingRotation {
    fn before_write(&mut self, _writer: &mut SharedBuf, _formatted: &str) -> io::Result<bool> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(false)
    }
}

/// Rotation strategy that records whether rotation was invoked.
struct FlagRotation {
    /// Shared flag set when the strategy is invoked.
    flag: Arc<AtomicBool>,
}

impl FlagRotation {
    fn new(flag: Arc<AtomicBool>) -> Self {
        Self { flag }
    }
}

impl RotationStrategy<Cursor<Vec<u8>>> for FlagRotation {
    fn before_write(
        &mut self,
        _writer: &mut Cursor<Vec<u8>>,
        _formatted: &str,
    ) -> io::Result<bool> {
        self.flag.store(true, Ordering::SeqCst);
        Ok(false)
    }
}

#[test]
fn builder_options_default_provides_noop_rotation() {
    let mut options: BuilderOptions<Cursor<Vec<u8>>> = BuilderOptions::default();
    assert!(options.start_barrier.is_none());
    let mut writer = Cursor::new(Vec::new());
    assert!(options.rotation.before_write(&mut writer, "entry").is_ok());
}

#[test]
fn builder_options_new_stores_rotation_and_barrier() {
    let flag = Arc::new(AtomicBool::new(false));
    let barrier = Arc::new(Barrier::new(1));
    let mut options = BuilderOptions::<Cursor<Vec<u8>>, FlagRotation>::new(
        FlagRotation::new(Arc::clone(&flag)),
        Some(Arc::clone(&barrier)),
    );

    let stored = options.start_barrier.take().expect("missing barrier");
    assert!(Arc::ptr_eq(&stored, &barrier));

    let mut writer = Cursor::new(Vec::new());
    options
        .rotation
        .before_write(&mut writer, "check")
        .expect("rotation should succeed");
    assert!(flag.load(Ordering::SeqCst));
}

#[test]
fn build_from_worker_invokes_rotation_strategy() {
    let buffer = SharedBuf::default();
    let writer = buffer.clone();
    let handler_cfg = HandlerConfig {
        capacity: 4,
        flush_interval: 1,
        overflow_policy: OverflowPolicy::Block,
    };
    let calls = Arc::new(AtomicUsize::new(0));
    let rotation = CountingRotation::new(Arc::clone(&calls));
    let handler = FemtoFileHandler::build_from_worker(
        writer,
        DefaultFormatter,
        handler_cfg,
        BuilderOptions::<SharedBuf, _>::new(rotation, None),
    );

    handler
        .handle(FemtoLogRecord::new("core", FemtoLevel::Info, "one"))
        .expect("record one queued");
    handler
        .handle(FemtoLogRecord::new("core", FemtoLevel::Info, "two"))
        .expect("record two queued");

    assert!(handler.flush());
    handler.close();

    assert_eq!(calls.load(Ordering::SeqCst), 2);
    let contents = buffer.contents().expect("buffer must be valid UTF-8");
    assert_eq!(contents, "core [INFO] one\ncore [INFO] two\n");
}

fn setup_overflow_test(policy: OverflowPolicy) -> (SharedBuf, Arc<Barrier>, FemtoFileHandler) {
    let buffer = SharedBuf::default();
    let start_barrier = Arc::new(Barrier::new(2));
    let mut cfg = TestConfig::new(buffer.clone(), DefaultFormatter);
    cfg.capacity = 1;
    cfg.flush_interval = 1;
    cfg.overflow_policy = policy;
    cfg.start_barrier = Some(Arc::clone(&start_barrier));
    let handler = FemtoFileHandler::with_writer_for_test(cfg);
    (buffer, start_barrier, handler)
}

/// Receives the result of handling a record on a spawned thread.
type RecordOutcomeRx = mpsc::Receiver<Result<(), HandlerError>>;

fn spawn_record_thread(
    handler: &Arc<FemtoFileHandler>,
    record: FemtoLogRecord,
) -> (Arc<Barrier>, RecordOutcomeRx, thread::JoinHandle<()>) {
    let (done_tx, done_rx) = mpsc::channel();
    let send_barrier = Arc::new(Barrier::new(2));
    let h = Arc::clone(handler);
    let sb = Arc::clone(&send_barrier);
    let handle = thread::spawn(move || {
        sb.wait();
        // Deliver the outcome to the test; a dropped receiver means the
        // test has already failed, so the send error is deliberately not
        // inspected.
        drop(done_tx.send(h.handle(record)));
    });
    (send_barrier, done_rx, handle)
}

#[test]
fn worker_config_from_handlerconfig_copies_values() {
    use crate::handlers::batching::DEFAULT_BATCH_CAPACITY;

    let cfg = HandlerConfig {
        capacity: 42,
        flush_interval: 7,
        overflow_policy: OverflowPolicy::Drop,
    };
    let worker = WorkerConfig::from(&cfg);
    assert_eq!(worker.capacity, 42);
    assert_eq!(worker.batch.capacity(), DEFAULT_BATCH_CAPACITY);
    assert_eq!(worker.flush_interval, 7);
    assert!(worker.start_barrier.is_none());
}

#[test]
fn build_from_worker_wires_handler_components() {
    let buffer = SharedBuf::default();
    let writer = buffer.clone();
    let handler_cfg = HandlerConfig {
        capacity: 1,
        flush_interval: 1,
        overflow_policy: OverflowPolicy::Block,
    };
    let policy = handler_cfg.overflow_policy;
    let handler = FemtoFileHandler::build_from_worker(
        writer,
        DefaultFormatter,
        handler_cfg,
        BuilderOptions::<SharedBuf>::default(),
    );

    assert!(handler.tx.lock().is_some());
    assert!(handler.handle.lock().is_some());
    assert_eq!(handler.overflow_policy, policy);

    let tx = handler.tx.lock().take().expect("tx missing");
    let completion = Arc::clone(&handler.completion);
    let handle = handler.handle.lock().take().expect("handle missing");

    tx.send(FileCommand::Record(Box::new(FemtoLogRecord::new(
        "core",
        FemtoLevel::Info,
        "test",
    ))))
    .expect("send");
    drop(tx);

    assert!(
        completion.wait(std::time::Duration::from_secs(1)),
        "worker must signal completion after its terminal flush",
    );
    handle.join().expect("worker thread");

    let contents = buffer.contents().expect("buffer must be valid UTF-8");
    assert_eq!(contents, "core [INFO] test\n");
}

// `#[serial]` hides `#[test]` from Whitaker, so this test is not seen as
// test-only and must propagate errors with `?` rather than `.expect(...)`.
#[test]
#[serial]
fn worker_writes_record_when_rotation_fails() -> Result<(), Box<dyn std::error::Error>> {
    let buffer = SharedBuf::default();
    let writer = buffer.clone();
    let handler_cfg = HandlerConfig {
        capacity: 1,
        flush_interval: 1,
        overflow_policy: OverflowPolicy::Block,
    };
    let options = BuilderOptions::<SharedBuf, FailingRotation>::new(FailingRotation, None);
    install_test_logger();
    let handler =
        FemtoFileHandler::build_from_worker(writer, DefaultFormatter, handler_cfg, options);

    handler.handle(FemtoLogRecord::new(
        "core",
        FemtoLevel::Info,
        "after rotation failure",
    ))?;
    if !handler.flush() {
        return Err("flush should succeed even if rotation reported an error".into());
    }
    handler.close();

    let logs = take_logged_messages();
    let rotation_error_logged = logs.iter().any(|record| {
        record.level == Level::Error
            && record
                .message
                .contains("FemtoFileHandler rotation error; writing record without rotating")
    });
    if !rotation_error_logged {
        return Err("rotation error should be logged".into());
    }

    let contents = buffer.contents()?;
    if contents != "core [INFO] after rotation failure\n" {
        return Err(format!("rotated output must hold only the record: {contents:?}").into());
    }
    Ok(())
}

#[test]
fn femto_file_handler_invalid_file_path() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("missing").join("out.log");
    assert!(FemtoFileHandler::new(&path).is_err());
}

#[rstest]
#[case::zero_capacity(0, 1, "capacity must be greater than zero", "zero capacity")]
#[case::zero_flush_interval(
    10,
    0,
    "flush_interval must be greater than zero",
    "zero flush interval"
)]
fn femto_file_handler_rejects_zero_flush_interval(
    #[case] capacity: usize,
    #[case] flush_interval: usize,
    #[case] message: &str,
    #[case] label: &str,
) {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("out.log");
    let cfg = HandlerConfig {
        capacity,
        flush_interval,
        overflow_policy: OverflowPolicy::Drop,
    };

    let result = FemtoFileHandler::with_capacity_flush_policy(&path, DefaultFormatter, cfg);
    assert!(result.is_err(), "{label} should be rejected");
    let err = result
        .err()
        .expect("missing error for zero-value validation");

    assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
    assert_eq!(err.to_string(), message);
    assert!(
        !path.exists(),
        "zero-value validation should avoid creating the log file",
    );
}

// `#[serial]` hides `#[test]` from Whitaker, so this test is not seen as
// test-only and must propagate errors with `?` rather than `.expect(...)`.
#[test]
#[serial]
fn femto_file_handler_queue_overflow_drop_policy() -> Result<(), Box<dyn std::error::Error>> {
    let (buffer, start_barrier, handler) = setup_overflow_test(OverflowPolicy::Drop);

    handler.handle(FemtoLogRecord::new("core", FemtoLevel::Info, "first"))?;
    let second = handler.handle(FemtoLogRecord::new("core", FemtoLevel::Info, "second"));
    if second != Err(HandlerError::QueueFull) {
        return Err(format!("drop policy should refuse the second record: {second:?}").into());
    }
    start_barrier.wait();
    drop(handler);

    let contents = buffer.contents()?;
    if contents != "core [INFO] first\n" {
        return Err(format!("drop policy should keep only the first record: {contents:?}").into());
    }
    Ok(())
}

#[test]
fn femto_file_handler_queue_overflow_block_policy() {
    let (buffer, start_barrier, handler) = setup_overflow_test(OverflowPolicy::Block);
    handler
        .handle(FemtoLogRecord::new("core", FemtoLevel::Info, "first"))
        .expect("first record queued");

    let shared_handler = Arc::new(handler);
    let (send_barrier, done_rx, t) = spawn_record_thread(
        &shared_handler,
        FemtoLogRecord::new("core", FemtoLevel::Info, "second"),
    );

    send_barrier.wait();
    assert!(done_rx.try_recv().is_err());
    start_barrier.wait();
    done_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("worker did not finish")
        .expect("record send");
    t.join().expect("join thread");
    drop(shared_handler);

    let out = buffer.contents().expect("buffer must be valid UTF-8");
    assert!(out.contains("core [INFO] first"));
    assert!(out.contains("core [INFO] second"));
    let first_idx = out.find("core [INFO] first").expect("first log not found");
    let second_idx = out
        .find("core [INFO] second")
        .expect("second log not found");
    assert!(
        first_idx < second_idx,
        "\"core [INFO] first\" does not appear before \"core [INFO] second\" in output",
    );
}
