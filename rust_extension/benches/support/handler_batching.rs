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
//! Worker startup, file creation, record generation, and cleanup all happen
//! outside the timed region.

#![cfg(feature = "test-util")]

use std::{
    io::{self, BufWriter, Write},
    sync::Arc,
    time::{Duration, Instant},
};

use _femtologging_rs::{
    BatchConfig, DefaultFormatter, FemtoFileHandler, FemtoHandlerTrait, FemtoLevel, FemtoLogRecord,
    FemtoStreamHandler, OverflowPolicy, StreamHandlerConfig, TestConfig,
};
use criterion::{BenchmarkId, Criterion, Throughput};

/// Records enqueued per measured iteration.
///
/// Large enough that drain batching has a queue to collect, small enough that a
/// sample still completes quickly on an unoptimized test build.
const RECORDS_PER_ITERATION: usize = 256;

/// Declared workload message sizes in bytes.
const MESSAGE_SIZES: &[usize] = &[32, 256, 4096];

/// Queue capacity shared by both handler arms so only the drain bound differs.
const QUEUE_CAPACITY: usize = 1024;

/// File periodic-flush interval for the acceptance workload.
///
/// The default of 1 flushes every record and hides most batching gains; the
/// plan keeps that default and publishes it as a separate control rather than
/// changing it.
const FILE_FLUSH_INTERVAL: usize = 64;

/// Report a setup or submission error at Criterion's non-fallible boundary.
///
/// Invalid benchmark runs must fail rather than contribute timing samples.
///
/// # Examples
///
/// ```ignore
/// let directory = expect_bench(tempfile::tempdir(), "benchmark directory");
/// ```
fn expect_bench<T, E: std::fmt::Debug>(result: Result<T, E>, context: &str) -> T {
    match result {
        Ok(value) => value,
        Err(error) => panic!("{context}: {error:?}"),
    }
}

/// Build a payload of `len` ASCII bytes.
fn payload(len: usize, suffix: usize) -> String {
    let mut message = format!("record-{suffix:06}-");
    while message.len() < len {
        message.push('x');
    }
    message.truncate(len);
    message
}

/// Enqueue `count` records then flush, returning whether the flush succeeded.
///
/// The records are generated before the loop body's timed work only in the
/// sense that formatting happens on the worker; the caller's own enqueue cost
/// is part of what a producer observes, so it stays inside the measured region.
fn drive_records(handler: &dyn FemtoHandlerTrait, count: usize, record_len: usize) -> bool {
    for index in 0..count {
        let message = payload(record_len, index);
        let record = FemtoLogRecord::new("bench", FemtoLevel::Info, &message);
        expect_bench(
            handler.handle(record),
            "the benchmark queue must accept every record",
        );
    }
    handler.flush()
}

/// Time `iterations` bursts against a freshly built handler.
///
/// The handler is built once per sample so worker startup and sink creation sit
/// outside the timed loop, while each burst includes its own acknowledged
/// flush.
fn time_bursts<H, Build>(iterations: u64, record_len: usize, build: Build) -> Duration
where
    H: FemtoHandlerTrait,
    Build: FnOnce() -> H,
{
    let handler = build();
    let mut elapsed = Duration::ZERO;
    for _ in 0..iterations {
        let start = Instant::now();
        let is_flushed = drive_records(&handler, RECORDS_PER_ITERATION, record_len);
        elapsed += start.elapsed();
        assert!(is_flushed, "every measured flush must be acknowledged");
    }
    drop(handler);
    elapsed
}

/// Build a file handler over a real temporary file with the production stack.
fn build_file_handler(batch_capacity: usize) -> FemtoFileHandler {
    // The owned temporary file supplies the write capability and removes its
    // path when the worker drops it, outside the measured interval.
    let file = expect_bench(tempfile::NamedTempFile::new(), "benchmark log file");
    let mut test_config = TestConfig::new(BufWriter::new(file), DefaultFormatter);
    test_config.capacity = QUEUE_CAPACITY;
    test_config.flush_interval = FILE_FLUSH_INTERVAL;
    test_config.overflow_policy = OverflowPolicy::Block;
    test_config.batch = expect_bench(
        BatchConfig::new(batch_capacity),
        "the benchmark batch capacity is non-zero",
    );
    FemtoFileHandler::with_writer_for_test(test_config)
}

/// Build a stream handler over a non-terminal counting sink.
fn build_stream_handler(sink: CountingSink, batch_capacity: usize) -> FemtoStreamHandler {
    let config = StreamHandlerConfig::default()
        .with_capacity(QUEUE_CAPACITY)
        .with_batch(expect_bench(
            BatchConfig::new(batch_capacity),
            "non-zero batch capacity",
        ));
    FemtoStreamHandler::with_test_config(sink, DefaultFormatter, config)
}

/// Benchmark the file handler writing to a real file on the normal filesystem.
pub fn file_workloads(c: &mut Criterion, batch_capacity: usize) {
    let mut group = c.benchmark_group("handler_batching_file");
    group.throughput(Throughput::Elements(RECORDS_PER_ITERATION as u64));
    for &record_len in MESSAGE_SIZES {
        let id = format!("records_{record_len}_bytes");
        group.bench_with_input(BenchmarkId::new("file", &id), &record_len, |b, &len| {
            b.iter_custom(|iterations| {
                time_bursts(iterations, len, || build_file_handler(batch_capacity))
            });
        });
    }
    group.finish();
}

/// Benchmark the stream handler writing to a non-terminal sink.
pub fn stream_workloads(c: &mut Criterion, batch_capacity: usize) {
    let mut group = c.benchmark_group("handler_batching_stream");
    group.throughput(Throughput::Elements(RECORDS_PER_ITERATION as u64));
    for &record_len in MESSAGE_SIZES {
        let id = format!("records_{record_len}_bytes");
        group.bench_with_input(BenchmarkId::new("stream", &id), &record_len, |b, &len| {
            b.iter_custom(|iterations| {
                time_bursts(iterations, len, || {
                    build_stream_handler(CountingSink::default(), batch_capacity)
                })
            });
        });
    }
    group.finish();
}

/// Sink that accepts and discards bytes, counting calls for diagnostics.
#[derive(Clone, Default)]
struct CountingSink {
    /// Shared counters so a test thread can read them after the worker stops.
    counters: Arc<std::sync::Mutex<SinkCounters>>,
}

/// Write and flush call counts for one sink.
#[derive(Default)]
struct SinkCounters {
    /// Number of `write` calls.
    writes: usize,
    /// Number of `flush` calls.
    flushes: usize,
}

impl Write for CountingSink {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        // Recover from poisoning: the counters remain valid data.
        self.counters
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .writes += 1;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        // Recover from poisoning: the counters remain valid data.
        self.counters
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .flushes += 1;
        Ok(())
    }
}
