//! Additional workloads the plan declares beyond the acceptance comparison.
//!
//! The acceptance pair keeps one workload fixed so the capacity comparison
//! answers one question. These workloads exercise the remaining declared
//! shapes — file flush intervals 0 and 1, Unicode payloads, isolated-record
//! latency, and explicit-flush-heavy traffic — so a change that helps the
//! acceptance case but harms an adjacent one is visible.
//!
//! Every workload prepares its records before the timed region and verifies
//! both the sink's byte count and its completed-record (newline) count
//! afterwards, so a dropped or duplicated record fails the benchmark rather
//! than only shifting the byte total.

#![cfg(feature = "test-util")]

use std::{
    io::{BufWriter, Write},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use _femtologging_rs::{DefaultFormatter, FemtoHandlerTrait, FemtoLevel, FemtoLogRecord};
use criterion::measurement::WallTime;
use criterion::{BenchmarkGroup, BenchmarkId, Criterion, Throughput};

use crate::support::{
    BENCH_LOGGER, Counters, FILE_FLUSH_INTERVAL, FORMAT_PREFIX_BYTES, RECORDS_PER_ITERATION,
    bench_ok, build_stream_handler, counting_file, file_handler_over, open_bench_file, payload,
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

/// Time `iterations` bursts, with the handler built outside the timer.
fn time_bursts<Drive>(
    iterations: u64,
    records: &[FemtoLogRecord],
    handler: Box<dyn FemtoHandlerTrait>,
    drive: Drive,
) -> Duration
where
    Drive: Fn(&dyn FemtoHandlerTrait, &[FemtoLogRecord]) -> bool,
{
    let mut elapsed = Duration::ZERO;
    for _ in 0..iterations {
        let start = Instant::now();
        let did_succeed = drive(&*handler, records);
        elapsed += start.elapsed();
        assert!(did_succeed, "every measured flush must be acknowledged");
    }
    drop(handler);
    elapsed
}

/// In-memory stream sink whose bytes the workload can inspect afterwards.
#[derive(Clone, Default)]
struct SharedSink {
    /// Bytes accepted by the worker.
    bytes: Arc<Mutex<Vec<u8>>>,
}

impl SharedSink {
    /// Return how many bytes the worker wrote.
    fn len(&self) -> usize {
        self.bytes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .len()
    }

    /// Return how many newlines the worker wrote.
    ///
    /// Every formatted record ends in exactly one newline, so this is the
    /// completed-record count.
    fn newlines(&self) -> usize {
        self.bytes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .filter(|&&byte| byte == b'\n')
            .count()
    }
}

impl Write for SharedSink {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.bytes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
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

/// A handler built for one sample, plus the total-bytes check for its sink.
type Sample = (Box<dyn FemtoHandlerTrait>, Box<dyn FnOnce(u64)>);

/// Register one workload: build a handler per sample, time it, then verify
/// that its sink received exactly one burst per iteration.
fn register<Build, Drive>(
    group: &mut BenchmarkGroup<'_, WallTime>,
    case: Case,
    build: Build,
    drive: Drive,
) where
    Build: Fn(usize, usize) -> Sample,
    Drive: Fn(&dyn FemtoHandlerTrait, &[FemtoLogRecord]) -> bool + Copy,
{
    let Case {
        id,
        records,
        burst_bytes,
    } = case;
    let records_per_burst = records.len();
    group.bench_function(id, |b| {
        b.iter_custom(|iterations| {
            let (handler, verify) = build(burst_bytes, records_per_burst);
            let elapsed = time_bursts(iterations, &records, handler, drive);
            verify(iterations);
            elapsed
        });
    });
}

/// Build a file sample and its exact-byte and exact-line check.
fn file_sample(
    counters: Counters,
    interval: usize,
    batch: usize,
    burst_bytes: usize,
    records_per_burst: usize,
) -> Sample {
    let handler = file_handler_over(
        BufWriter::new(counting_file(open_bench_file(), &counters)),
        DefaultFormatter,
        interval,
        batch,
    );
    let verify = Box::new(move |iterations: u64| {
        let (writes, bytes, lines) = counters.snapshot();
        assert_eq!(
            bytes as u64,
            iterations * burst_bytes as u64,
            "the file must receive every completed record's bytes (writes={writes})",
        );
        assert_eq!(
            lines as u64,
            iterations * records_per_burst as u64,
            "the file must receive one line per completed record (writes={writes})",
        );
    });
    (Box::new(handler), verify)
}

/// Build a stream sample over a fresh shared sink and its exact checks.
fn stream_sample(
    sink: SharedSink,
    batch: usize,
    burst_bytes: usize,
    records_per_burst: usize,
) -> Sample {
    let handler = build_stream_handler(sink.clone(), DefaultFormatter, batch);
    let verify = Box::new(move |iterations: u64| {
        assert_eq!(
            sink.len() as u64,
            iterations * burst_bytes as u64,
            "the stream must receive every completed record's bytes",
        );
        assert_eq!(
            sink.newlines() as u64,
            iterations * records_per_burst as u64,
            "the stream must receive one line per completed record",
        );
    });
    (Box::new(handler), verify)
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
            |bytes, records| {
                file_sample(
                    Counters::default(),
                    interval,
                    batch_capacity,
                    bytes,
                    records,
                )
            },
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
        |bytes, records| {
            file_sample(
                Counters::default(),
                workload.file_interval,
                batch_capacity,
                bytes,
                records,
            )
        },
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
        |bytes, records| stream_sample(SharedSink::default(), batch_capacity, bytes, records),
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
