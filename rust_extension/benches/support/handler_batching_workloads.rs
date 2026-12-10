//! Additional workloads the plan declares beyond the acceptance comparison.
//!
//! The acceptance pair keeps one workload fixed so the capacity comparison
//! answers one question. These workloads exercise the remaining declared
//! shapes — file flush intervals 0 and 1, Unicode payloads, isolated-record
//! latency, and explicit-flush-heavy traffic — so a change that helps the
//! acceptance case but harms an adjacent one is visible.
//!
//! Every workload prepares its records before the timed region and verifies
//! the sink's byte count, its completed-record (newline) count, and the exact
//! bytes of the first burst afterwards, so a dropped-and-duplicated pair
//! cannot pass by preserving both totals.

#![cfg(feature = "test-util")]

use std::{
    io::BufWriter,
    time::{Duration, Instant},
};

use _femtologging_rs::{DefaultFormatter, FemtoHandlerTrait, FemtoLevel, FemtoLogRecord};
use criterion::measurement::WallTime;
use criterion::{BenchmarkGroup, BenchmarkId, Criterion, Throughput};

use crate::support::{
    BENCH_LOGGER, Counters, FILE_FLUSH_INTERVAL, FORMAT_PREFIX_BYTES, RECORDS_PER_ITERATION,
    SharedSink, bench_ok, build_stream_handler, counting_file, file_handler_over, formatted_burst,
    open_bench_file, payload,
};

/// Record size shared by the additional workloads.
const RECORD_BYTES: usize = 256;

/// Records in one flush-heavy burst.
const FLUSH_HEAVY_RECORDS: usize = 32;

/// Samples per additional workload.
const SAMPLES: usize = 20;

/// Build ASCII records for one burst, with the exact formatted byte count.
fn ascii_records(count: usize) -> (Vec<FemtoLogRecord>, usize) {
    let records: Vec<FemtoLogRecord> = (0..count)
        .map(|index| {
            let message = payload(RECORD_BYTES, index);
            FemtoLogRecord::new(BENCH_LOGGER, FemtoLevel::Info, &message)
        })
        .collect();
    let bytes = count * (FORMAT_PREFIX_BYTES + RECORD_BYTES + 1);
    (records, bytes)
}

/// Build Unicode records for one burst, with the exact formatted byte count.
fn unicode_records(count: usize) -> (Vec<FemtoLogRecord>, usize) {
    let mut bytes = 0;
    let records: Vec<FemtoLogRecord> = (0..count)
        .map(|index| {
            let mut message = format!("café 你好 ☃ {index:04} ");
            while message.len() < RECORD_BYTES {
                message.push('é');
            }
            while !message.is_char_boundary(RECORD_BYTES) {
                message.pop();
            }
            bytes += FORMAT_PREFIX_BYTES + message.len() + 1;
            FemtoLogRecord::new(BENCH_LOGGER, FemtoLevel::Info, &message)
        })
        .collect();
    (records, bytes)
}

/// Enqueue records, flushing after each, and return whether all succeeded.
fn flush_each(handler: &dyn FemtoHandlerTrait, records: &[FemtoLogRecord]) -> bool {
    records.iter().all(|record| {
        bench_ok(
            handler.handle(record.clone()),
            "the benchmark queue must accept every record",
        );
        handler.flush()
    })
}

/// Enqueue records then flush once, returning whether the flush succeeded.
fn enqueue_then_flush(handler: &dyn FemtoHandlerTrait, records: &[FemtoLogRecord]) -> bool {
    for record in records {
        bench_ok(
            handler.handle(record.clone()),
            "the benchmark queue must accept every record",
        );
    }
    handler.flush()
}

/// A handler built for one sample and the checks that accompany it.
struct Sample {
    /// The handler under measurement.
    handler: Box<dyn FemtoHandlerTrait>,
    /// Clears the sink's capture before each burst.
    reset: Box<dyn Fn()>,
    /// Verifies the burst whose flush was just acknowledged.
    check: Box<dyn Fn()>,
    /// Verifies the cumulative totals after the timed loop.
    verify_total: Box<dyn FnOnce(u64)>,
}

/// Time `iterations` bursts, with the handler built outside the timer.
///
/// Resets and checks run outside the timed region, so every burst's exact
/// bytes are verified without charging that work to the measurement.
fn time_bursts<Drive>(
    iterations: u64,
    records: &[FemtoLogRecord],
    sample: Sample,
    drive: Drive,
) -> Duration
where
    Drive: Fn(&dyn FemtoHandlerTrait, &[FemtoLogRecord]) -> bool,
{
    let Sample {
        handler,
        reset,
        check,
        verify_total,
    } = sample;
    let mut elapsed = Duration::ZERO;
    for _ in 0..iterations {
        reset();
        let start = Instant::now();
        let did_succeed = drive(&*handler, records);
        elapsed += start.elapsed();
        assert!(did_succeed, "every measured flush must be acknowledged");
        check();
    }
    drop(handler);
    verify_total(iterations);
    elapsed
}

/// The expected totals for one burst.
#[derive(Clone)]
struct Burst {
    /// Formatted bytes in one burst.
    bytes: usize,
    /// Completed records in one burst.
    records: usize,
    /// Exact formatted bytes of one burst.
    content: Vec<u8>,
}

/// A prepared workload: the benchmark ID, its records, and their byte count.
struct Case {
    /// Criterion benchmark ID.
    id: BenchmarkId,
    /// Records built before the timed region.
    records: Vec<FemtoLogRecord>,
    /// Formatted bytes in one burst.
    burst_bytes: usize,
}

/// Register one workload: build a handler per sample, time it, then verify
/// that its sink received exactly one burst per iteration.
fn register<Build, Drive>(
    group: &mut BenchmarkGroup<'_, WallTime>,
    case: Case,
    build: Build,
    drive: Drive,
) where
    Build: Fn(Burst) -> Sample,
    Drive: Fn(&dyn FemtoHandlerTrait, &[FemtoLogRecord]) -> bool + Copy,
{
    let Case {
        id,
        records,
        burst_bytes,
    } = case;
    let burst = Burst {
        bytes: burst_bytes,
        records: records.len(),
        content: formatted_burst(&records),
    };
    group.bench_function(id, |b| {
        b.iter_custom(|iterations| {
            let sample = build(burst.clone());
            time_bursts(iterations, &records, sample, drive)
        });
    });
}

/// A sink whose bounded capture and totals can be checked.
trait Capture {
    /// Return the captured bytes.
    fn captured(&self) -> Vec<u8>;
    /// Discard the captured bytes.
    fn reset(&self);
    /// Return `(bytes, lines)` for the whole run.
    fn totals(&self) -> (usize, usize);
}

impl Capture for Counters {
    fn captured(&self) -> Vec<u8> {
        Self::captured(self)
    }

    fn reset(&self) {
        Self::reset_capture(self);
    }

    fn totals(&self) -> (usize, usize) {
        let (_, bytes, lines) = self.snapshot();
        (bytes, lines)
    }
}

impl Capture for SharedSink {
    fn captured(&self) -> Vec<u8> {
        Self::captured(self)
    }

    fn reset(&self) {
        Self::reset_capture(self);
    }

    fn totals(&self) -> (usize, usize) {
        (self.len(), self.newlines())
    }
}

/// Assemble a sample and its per-burst and cumulative checks.
fn assemble_sample<C, H>(handler: H, capture: C, burst: Burst) -> Sample
where
    C: Capture + Clone + 'static,
    H: FemtoHandlerTrait + 'static,
{
    let expected = burst.content;
    let check_capture = capture.clone();
    let check = Box::new(move || {
        assert_eq!(
            check_capture.captured(),
            expected,
            "every burst must contain exactly the formatted records",
        );
    });
    let reset_capture = capture.clone();
    let verify_total = Box::new(move |iterations: u64| {
        let (bytes, lines) = capture.totals();
        assert_eq!(
            bytes as u64,
            iterations * burst.bytes as u64,
            "the sink must receive every completed record's bytes",
        );
        assert_eq!(
            lines as u64,
            iterations * burst.records as u64,
            "the sink must receive one line per completed record",
        );
    });
    Sample {
        handler: Box::new(handler),
        reset: Box::new(move || reset_capture.reset()),
        check,
        verify_total,
    }
}

/// Build a file sample and its exact-byte and exact-line check.
fn file_sample(interval: usize, batch: usize, burst: Burst) -> Sample {
    let counters = Counters::capturing(burst.bytes);
    let handler = file_handler_over(
        BufWriter::new(counting_file(open_bench_file(), &counters)),
        DefaultFormatter,
        interval,
        batch,
    );
    assemble_sample(handler, counters, burst)
}

/// Build a stream sample over a fresh shared sink and its exact checks.
fn stream_sample(batch: usize, burst: Burst) -> Sample {
    let sink = SharedSink::capturing(burst.bytes);
    let handler = build_stream_handler(sink.clone(), DefaultFormatter, batch);
    assemble_sample(handler, sink, burst)
}

/// Benchmark the file worker at the declared flush intervals 0 and 1.
pub fn file_interval_workloads(c: &mut Criterion, batch_capacity: usize) {
    for interval in [0usize, 1] {
        let group_name = format!("handler_batching_file_interval_{interval}");
        let mut group = c.benchmark_group(group_name);
        group.sample_size(SAMPLES);
        group.throughput(Throughput::Elements(RECORDS_PER_ITERATION as u64));
        let (records, burst_bytes) = ascii_records(RECORDS_PER_ITERATION);
        register(
            &mut group,
            Case {
                id: BenchmarkId::new("file", "records_256_bytes"),
                records,
                burst_bytes,
            },
            |burst| file_sample(interval, batch_capacity, burst),
            enqueue_then_flush,
        );
        group.finish();
    }
}

/// One declared workload's parameters for both arms.
struct Workload {
    /// Benchmark group name.
    group_name: &'static str,
    /// Records prepared per burst.
    count: usize,
    /// Elements reported to Criterion.
    elements: u64,
    /// File periodic-flush interval for this workload.
    file_interval: usize,
    /// Builds the burst's records and their formatted byte count.
    records: fn(usize) -> (Vec<FemtoLogRecord>, usize),
    /// Drives one measured burst.
    drive: fn(&dyn FemtoHandlerTrait, &[FemtoLogRecord]) -> bool,
}

/// The workloads declared beyond the acceptance comparison.
const WORKLOADS: [Workload; 3] = [
    Workload {
        group_name: "handler_batching_unicode",
        count: RECORDS_PER_ITERATION,
        elements: RECORDS_PER_ITERATION as u64,
        file_interval: FILE_FLUSH_INTERVAL,
        records: unicode_records,
        drive: enqueue_then_flush,
    },
    Workload {
        group_name: "handler_batching_isolated",
        count: 1,
        elements: 1,
        file_interval: FILE_FLUSH_INTERVAL,
        records: ascii_records,
        drive: enqueue_then_flush,
    },
    Workload {
        group_name: "handler_batching_flush_heavy",
        count: FLUSH_HEAVY_RECORDS,
        elements: FLUSH_HEAVY_RECORDS as u64,
        file_interval: FILE_FLUSH_INTERVAL,
        records: ascii_records,
        drive: flush_each,
    },
];

/// Register one workload for both the file and the stream worker.
fn register_workload(c: &mut Criterion, workload: &Workload, batch_capacity: usize) {
    let mut group = c.benchmark_group(workload.group_name);
    group.sample_size(SAMPLES);
    group.throughput(Throughput::Elements(workload.elements));
    let (file_records, burst_bytes) = (workload.records)(workload.count);
    register(
        &mut group,
        Case {
            id: BenchmarkId::new("file", "burst"),
            records: file_records,
            burst_bytes,
        },
        |burst| file_sample(workload.file_interval, batch_capacity, burst),
        workload.drive,
    );
    let (stream_records, _) = (workload.records)(workload.count);
    register(
        &mut group,
        Case {
            id: BenchmarkId::new("stream", "burst"),
            records: stream_records,
            burst_bytes,
        },
        |burst| stream_sample(batch_capacity, burst),
        workload.drive,
    );
    group.finish();
}

/// Benchmark the declared adjacent workloads: Unicode payloads, isolated
/// records, and explicit-flush-heavy traffic.
pub fn declared_workloads(c: &mut Criterion, batch_capacity: usize) {
    for workload in &WORKLOADS {
        register_workload(c, workload, batch_capacity);
    }
}
