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
//! answers a different question. The file arm uses a `BufWriter<File>` over a
//! temporary file, with a counting layer beneath the buffer so trait calls and
//! underlying writes are reported separately: a `BufWriter` coalesces bytes
//! regardless of how many `write` calls it sees, so fewer trait calls alone
//! would prove nothing.
//!
//! The file arm is not fully production-equivalent at capacity 64. `BufWriter`
//! forwards a vectored write only when the writer beneath it reports
//! `is_write_vectored`, and the counting layer does not; the buffer therefore
//! takes its scalar path and issues buffer-sized `write` calls for a whole
//! segment. Production forwards that segment as one vectored write once it
//! reaches the buffer capacity. The capacity-one arm is unaffected, because its
//! submissions stay below that capacity either way. File results at capacity 64
//! are reported with this divergence recorded, not as production-equivalent
//! throughput. `is_write_vectored` is nightly-only on the pinned toolchain, so
//! the benchmark cannot close the gap itself.
//!
//! The stream arm uses a Unix socket pair with a draining reader thread, so the
//! writer's `write_vectored` reaches the operating system rather than a stub.

#![cfg(feature = "test-util")]

use std::{
    io::{BufWriter, Seek, Write},
    time::{Duration, Instant},
};

use _femtologging_rs::{
    BatchConfig, DefaultFormatter, FemtoFileHandler, FemtoHandlerTrait, FemtoLevel, FemtoLogRecord,
    FemtoStreamHandler, OverflowPolicy, StreamHandlerConfig, TestConfig,
};
use cap_std::fs::File;
use criterion::{BenchmarkId, Criterion, Throughput};

#[path = "handler_batching_sinks.rs"]
mod sinks;

pub(crate) use sinks::{Counters, SharedSink, counting_file, formatted_burst};

#[path = "handler_batching_stream.rs"]
mod stream;

pub(crate) use stream::drain_reader;
pub use stream::stream_workloads;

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

/// Build a file handler over a real temporary file with a counting buffer.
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

/// Per-burst capture hooks, run outside the timed region.
pub(crate) struct BurstHooks<'a> {
    /// Clears the sink's capture before a burst.
    reset: Box<dyn Fn() + 'a>,
    /// Verifies the burst whose flush was just acknowledged.
    check: Box<dyn Fn() + 'a>,
}

impl<'a> BurstHooks<'a> {
    /// Build hooks from a reset and a check.
    pub(crate) fn new(reset: impl Fn() + 'a, check: impl Fn() + 'a) -> Self {
        Self {
            reset: Box::new(reset),
            check: Box::new(check),
        }
    }
}

/// Time `iterations` bursts against a handler built once per sample.
///
/// The hooks bracket every burst outside the timed region, so each measured
/// burst's output is verified without charging the check to the next burst's
/// measurement.
pub(crate) fn time_bursts<H, Build>(
    iterations: u64,
    record_len: usize,
    build: Build,
    hooks: BurstHooks<'_>,
) -> Duration
where
    H: FemtoHandlerTrait,
    Build: FnOnce() -> H,
{
    let BurstHooks { reset, check } = hooks;
    let handler = build();
    let mut elapsed = Duration::ZERO;
    for _ in 0..iterations {
        reset();
        let records = build_records(RECORDS_PER_ITERATION, record_len);
        let start = Instant::now();
        let is_flushed = drive_records(&handler, &records);
        elapsed += start.elapsed();
        assert!(is_flushed, "every measured flush must be acknowledged");
        check();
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
                let burst_bytes = expected_bytes(1, len) as usize;
                let expected = formatted_burst(&build_records(RECORDS_PER_ITERATION, len));
                let counters = Counters::capturing(burst_bytes);
                let elapsed = time_bursts(
                    iterations,
                    len,
                    || build_file_handler(&counters, batch_capacity),
                    BurstHooks::new(
                        || counters.reset_capture(),
                        || {
                            assert_eq!(
                                counters.captured(),
                                expected,
                                "every file burst must contain exactly the formatted records",
                            );
                        },
                    ),
                );
                let (writes, bytes, lines) = counters.snapshot();
                assert_eq!(
                    bytes as u64,
                    expected_bytes(iterations, len),
                    "the file must receive every formatted byte (writes={writes})",
                );
                assert_eq!(
                    lines as u64,
                    iterations * RECORDS_PER_ITERATION as u64,
                    "the file must receive one line per completed record (writes={writes})",
                );
                // `writes` is the number of calls that survived the counting
                // buffer; it is reported with the byte count rather than
                // asserted, because a `BufWriter` may legitimately pass a
                // submission straight through. At capacity 64 the buffer takes
                // its scalar path, as the module docs explain, so this count is
                // not the production vectored-write count.
                elapsed
            });
        });
    }
    group.finish();
}
