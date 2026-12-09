//! Shared Criterion routines for the handler batching benchmarks.
//!
//! Two thin entrypoints call these routines with different batch capacities:
//! `handler_batching` passes 64 and `handler_batching_single` passes 1. Both
//! register the same benchmark IDs, so Criterion can compare a saved baseline
//! from one run against the other without reading the environment at runtime.
//!
//! Each measured iteration enqueues a fixed burst of records, then waits for an
//! acknowledged flush. Timing therefore covers the work a caller can observe —
//! formatting, submission, and the flush that makes it durable — rather than
//! the far cheaper cost of enqueueing records a worker has not yet touched.
//! Worker startup, sink creation, record generation, and cleanup all happen
//! outside the timed region.
//!
//! Both arms write to real operating-system sinks, because a counting writer
//! answers a different question. The file arm uses the production
//! `BufWriter<File>` stack over a temporary file, with a counting layer beneath
//! the buffer so trait calls and underlying writes are reported separately: a
//! `BufWriter` coalesces bytes regardless of how many `write` calls it sees, so
//! fewer trait calls alone would prove nothing. The stream arm uses a Unix
//! socket pair with a draining reader thread, so the writer's `write_vectored`
//! reaches the operating system rather than a stub.

#![cfg(feature = "test-util")]

use std::{
    io::{self, BufWriter, Read, Seek, SeekFrom, Write},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use _femtologging_rs::{
    BatchConfig, DefaultFormatter, FemtoFileHandler, FemtoHandlerTrait, FemtoLevel, FemtoLogRecord,
    FemtoStreamHandler, OverflowPolicy, StreamHandlerConfig, TestConfig,
};
use cap_std::fs::File;
use criterion::{BenchmarkId, Criterion, Throughput};

/// Records enqueued per measured iteration.
///
/// Large enough that drain batching has a queue to collect, small enough that a
/// sample still completes quickly on a debug-built worker.
pub(crate) const RECORDS_PER_ITERATION: usize = 256;

/// Declared workload message sizes in bytes.
pub(crate) const MESSAGE_SIZES: &[usize] = &[32, 256, 4096];

/// Queue capacity shared by both handler arms so only the drain bound differs.
pub(crate) const QUEUE_CAPACITY: usize = 4096;

/// File periodic-flush interval for the acceptance workload.
///
/// The default of 1 flushes every record and hides most batching gains; the
/// plan keeps that default and publishes interval 1 as a separate control
/// rather than changing it.
pub(crate) const FILE_FLUSH_INTERVAL: usize = 64;

/// Logger name every benchmark record is logged from.
pub(crate) const BENCH_LOGGER: &str = "bench";

/// Bytes the default formatter prepends to every message from `BENCH_LOGGER`.
pub(crate) const FORMAT_PREFIX_BYTES: usize = "bench [INFO] ".len();

/// Criterion callbacks cannot return setup errors, so this named helper is the
/// single panic boundary for an invalid benchmark environment.
///
/// # Examples
///
/// ```ignore
/// bench_ok(open_bench_file(), "creating the benchmark log file");
/// ```
pub(crate) fn bench_ok<T, E: std::fmt::Debug>(result: Result<T, E>, context: &str) -> T {
    match result {
        Ok(value) => value,
        Err(error) => panic!("{context}: {error:?}"),
    }
}

/// Build a payload of exactly `len` ASCII bytes.
pub(crate) fn payload(len: usize, suffix: usize) -> String {
    let mut message = format!("record-{suffix:06}-");
    while message.len() < len {
        message.push('x');
    }
    message.truncate(len);
    message
}

/// Enqueue `count` records then flush, returning whether the flush succeeded.
/// Build one burst of records before it is timed.
///
/// The plan keeps record generation outside the measured region, so payloads
/// and records are built here and the timed loop only enqueues them.
pub(crate) fn build_records(count: usize, record_len: usize) -> Vec<FemtoLogRecord> {
    (0..count)
        .map(|index| {
            let message = payload(record_len, index);
            FemtoLogRecord::new(BENCH_LOGGER, FemtoLevel::Info, &message)
        })
        .collect()
}

/// Enqueue the prepared records then flush, returning whether it succeeded.
pub(crate) fn drive_records(handler: &dyn FemtoHandlerTrait, records: &[FemtoLogRecord]) -> bool {
    for record in records {
        bench_ok(
            handler.handle(record.clone()),
            "the benchmark queue must accept every record",
        );
    }
    handler.flush()
}

/// Expected formatted bytes for `iterations` bursts of `record_len` messages.
pub(crate) fn expected_bytes(iterations: u64, record_len: usize) -> u64 {
    iterations * RECORDS_PER_ITERATION as u64 * (FORMAT_PREFIX_BYTES + record_len + 1) as u64
}

/// A file that counts the writes and bytes that reach it.
///
/// The counter sits beneath the handler's `BufWriter`, so it reports the writes
/// that survive buffering rather than the calls the worker made.
pub(crate) struct CountingFile {
    /// The real file receiving the bytes.
    file: File,
    /// Writes that reached the file.
    writes: Arc<AtomicUsize>,
    /// Bytes that reached the file.
    bytes: Arc<AtomicUsize>,
}

impl Write for CountingFile {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.writes.fetch_add(1, Ordering::Relaxed);
        let written = self.file.write(buf)?;
        self.bytes.fetch_add(written, Ordering::Relaxed);
        Ok(written)
    }

    fn write_vectored(&mut self, bufs: &[io::IoSlice<'_>]) -> io::Result<usize> {
        self.writes.fetch_add(1, Ordering::Relaxed);
        let written = self.file.write_vectored(bufs)?;
        self.bytes.fetch_add(written, Ordering::Relaxed);
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

impl Seek for CountingFile {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.file.seek(pos)
    }
}

/// Counters read back after a timed run.
#[derive(Clone, Default)]
pub(crate) struct Counters {
    /// Writes that reached the underlying sink.
    writes: Arc<AtomicUsize>,
    /// Bytes that reached the underlying sink.
    bytes: Arc<AtomicUsize>,
}

/// Wrap `file` so its writes are counted into `counters`.
pub(crate) fn counting_file(file: File, counters: &Counters) -> CountingFile {
    CountingFile {
        file,
        writes: Arc::clone(&counters.writes),
        bytes: Arc::clone(&counters.bytes),
    }
}

impl Counters {
    /// Return `(writes, bytes)` observed so far.
    pub(crate) fn snapshot(&self) -> (usize, usize) {
        (
            self.writes.load(Ordering::Relaxed),
            self.bytes.load(Ordering::Relaxed),
        )
    }
}

/// Build a file handler over `writer` with the declared workload settings.
pub(crate) fn file_handler_over<W, F>(
    writer: W,
    formatter: F,
    flush_interval: usize,
    batch_capacity: usize,
) -> FemtoFileHandler
where
    W: Write + Seek + Send + 'static,
    F: _femtologging_rs::FemtoFormatter + Send + 'static,
{
    let mut test_config = TestConfig::new(writer, formatter);
    test_config.capacity = QUEUE_CAPACITY;
    test_config.flush_interval = flush_interval;
    test_config.overflow_policy = OverflowPolicy::Block;
    test_config.batch = bench_ok(
        BatchConfig::new(batch_capacity),
        "the benchmark batch capacity is non-zero",
    );
    FemtoFileHandler::with_writer_for_test(test_config)
}

/// Create the benchmark's sink through a directory capability.
///
/// The repository's Dylint policy forbids `std::fs` in every target, so the
/// benchmark opens a temporary directory with `cap_std` and creates its log
/// file through that handle. The file is a real file on the normal
/// filesystem; dropping the directory removes it once the handle closes.
pub(crate) fn open_bench_file() -> File {
    let temp = bench_ok(tempfile::tempdir(), "creating the benchmark directory");
    let dir = bench_ok(
        cap_std::fs::Dir::open_ambient_dir(temp.path(), cap_std::ambient_authority()),
        "opening the benchmark directory",
    );
    bench_ok(
        dir.create("batching.log"),
        "creating the benchmark log file",
    )
}

/// Build a file handler over a real temporary file with the production stack.
pub(crate) fn build_file_handler(counters: &Counters, batch_capacity: usize) -> FemtoFileHandler {
    file_handler_over(
        BufWriter::new(counting_file(open_bench_file(), counters)),
        DefaultFormatter,
        FILE_FLUSH_INTERVAL,
        batch_capacity,
    )
}

/// Build a stream handler over an OS-backed writer.
pub(crate) fn build_stream_handler<W, F>(
    writer: W,
    formatter: F,
    batch_capacity: usize,
) -> FemtoStreamHandler
where
    W: Write + Send + 'static,
    F: _femtologging_rs::FemtoFormatter + Send + 'static,
{
    let config = StreamHandlerConfig::default()
        .with_capacity(QUEUE_CAPACITY)
        .with_batch(bench_ok(
            BatchConfig::new(batch_capacity),
            "the benchmark batch capacity is non-zero",
        ));
    FemtoStreamHandler::with_test_config(writer, formatter, config)
}

/// Time `iterations` bursts against a handler built once per sample.
fn time_bursts<H, Build>(iterations: u64, record_len: usize, build: Build) -> Duration
where
    H: FemtoHandlerTrait,
    Build: FnOnce() -> H,
{
    let handler = build();
    let mut elapsed = Duration::ZERO;
    for _ in 0..iterations {
        let records = build_records(RECORDS_PER_ITERATION, record_len);
        let start = Instant::now();
        let is_flushed = drive_records(&handler, &records);
        elapsed += start.elapsed();
        assert!(is_flushed, "every measured flush must be acknowledged");
    }
    drop(handler);
    elapsed
}

/// Benchmark the file handler writing to a real file on the normal filesystem.
pub fn file_workloads(c: &mut Criterion, batch_capacity: usize) {
    let mut group = c.benchmark_group("handler_batching_file");
    group.sample_size(20);
    group.throughput(Throughput::Elements(RECORDS_PER_ITERATION as u64));
    for &record_len in MESSAGE_SIZES {
        let id = format!("records_{record_len}_bytes");
        group.bench_with_input(BenchmarkId::new("file", &id), &record_len, |b, &len| {
            b.iter_custom(|iterations| {
                let counters = Counters::default();
                let elapsed = time_bursts(iterations, len, || {
                    build_file_handler(&counters, batch_capacity)
                });
                let (writes, bytes) = counters.snapshot();
                assert_eq!(
                    bytes as u64,
                    expected_bytes(iterations, len),
                    "the file must receive every formatted byte (writes={writes})",
                );
                // `writes` is the number of calls that survived the
                // production buffering stack; it is reported with the byte
                // count rather than asserted, because a `BufWriter` may
                // legitimately pass a submission straight through.
                elapsed
            });
        });
    }
    group.finish();
}

/// Read until the writer closes, returning `(bytes, reads)`.
///
/// A read error other than an interruption ends the drain: the benchmark has
/// already asserted the byte count it expects, and a broken pipe would fail
/// that assertion rather than needing a second report.
pub(crate) fn drain_reader(reader: &mut impl Read) -> (usize, usize) {
    let mut bytes = 0usize;
    let mut reads = 0usize;
    let mut buf = [0u8; 64 * 1024];
    loop {
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(count) => {
                bytes += count;
                reads += 1;
            }
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
    (bytes, reads)
}

/// Benchmark the stream handler writing to an OS-backed pipe.
#[cfg(unix)]
pub fn stream_workloads(c: &mut Criterion, batch_capacity: usize) {
    use std::os::unix::net::UnixStream;
    use std::thread;

    let mut group = c.benchmark_group("handler_batching_stream");
    group.sample_size(20);
    group.throughput(Throughput::Elements(RECORDS_PER_ITERATION as u64));
    for &record_len in MESSAGE_SIZES {
        let id = format!("records_{record_len}_bytes");
        group.bench_with_input(BenchmarkId::new("stream", &id), &record_len, |b, &len| {
            b.iter_custom(|iterations| {
                let (writer, mut reader) = bench_ok(
                    UnixStream::pair(),
                    "creating a socket pair for the benchmark",
                );
                let drain = thread::spawn(move || drain_reader(&mut reader));
                let elapsed = time_bursts(iterations, len, || {
                    build_stream_handler(writer, DefaultFormatter, batch_capacity)
                });
                let (bytes, reads) = bench_ok(drain.join(), "the draining reader must finish");
                assert_eq!(
                    bytes as u64,
                    expected_bytes(iterations, len),
                    "the stream must receive every formatted byte (reads={reads})",
                );
                elapsed
            });
        });
    }
    group.finish();
}

/// Benchmark the stream handler writing to an OS-backed pipe (non-Unix stub).
#[cfg(not(unix))]
pub fn stream_workloads(c: &mut Criterion, _batch_capacity: usize) {
    // The acceptance workload is defined on Linux; other hosts keep the target
    // buildable but publish no stream result.
    let _ = c;
}
