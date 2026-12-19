//! Preloaded, gated saturated-consumer benchmarks.
//!
//! The end-to-end workloads time a producer enqueueing a burst and waiting for
//! the acknowledged flush, so producer cost is part of the measurement and can
//! dominate it. This module isolates the consumer instead, which is the
//! question drain-loop batching answers:
//!
//! 1. Build a worker whose before-receive hook blocks.
//! 2. Enqueue a full burst while the worker is held before its first receive.
//! 3. Wait until the worker is demonstrably blocked there.
//! 4. Start timing, release the hook, and stop when the flush acknowledgement
//!    arrives.
//!
//! The hook sits before the receive, not before the write, so no arm can
//! exclude receive or format work the other arm pays. Each measured cycle owns
//! a fresh handler, keeping every cycle's preload symmetric. Worker startup,
//! sink creation, and record generation stay outside the timed region, as the
//! plan requires. The file worker owns exactly `BufWriter<std::fs::File>`,
//! matching production buffer capacity and vectored dispatch. Its append-mode
//! file is read through a separate handle after timing and handler destruction;
//! the temporary directory remains alive until verification finishes.
//!
//! Both entrypoints register the same IDs, so a saved baseline from capacity 1
//! compares directly with capacity 64.

#![cfg(feature = "test-util")]

use std::{
    io::{BufWriter, Read},
    sync::{Arc, Condvar, Mutex},
    time::{Duration, Instant},
};

use _femtologging_rs::{
    BatchConfig, DefaultFormatter, FemtoFileHandler, FemtoHandlerTrait, FemtoLevel, FemtoLogRecord,
    FemtoStreamHandler, OverflowPolicy, StreamHandlerConfig, TestConfig,
};
use cap_std::fs::{File, OpenOptions};
use criterion::{BenchmarkId, Criterion, Throughput};

use crate::support::{
    BENCH_LOGGER, FILE_FLUSH_INTERVAL, MESSAGE_SIZES, QUEUE_CAPACITY, RECORDS_PER_ITERATION,
    bench_ok, drain_reader, expected_bytes, formatted_burst, payload,
};

/// How long a test waits for the worker to reach the gate.
pub(crate) const GATE_TIMEOUT: Duration = Duration::from_secs(30);

/// A one-shot gate the worker waits on before its first receive.
///
/// Both flags share one mutex because they share one condition variable. Rust
/// documents that waiting on a condition variable with a different mutex can
/// panic, so a single lock keeps the worker's wait and the verifier's arrival
/// wait on the same primitive.
#[derive(Default)]
pub(crate) struct Gate {
    /// Whether the gate has opened, and whether the worker has arrived.
    state: Mutex<GateState>,
    /// Signalled when the worker arrives or the gate opens.
    changed: Condvar,
}

/// Gate flags guarded by the gate's one mutex.
#[derive(Default)]
struct GateState {
    /// Whether the gate has opened; stays open once released.
    is_open: bool,
    /// Whether the worker has reached the gate.
    is_entered: bool,
}

impl Gate {
    /// Create a closed gate.
    pub(crate) fn closed() -> Self {
        Self::default()
    }

    /// Open the gate and release every waiter.
    pub(crate) fn open(&self) {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_open = true;
        self.changed.notify_all();
    }

    /// Block until the gate opens; later calls return immediately.
    fn pass(&self) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.is_open {
            return;
        }
        state.is_entered = true;
        self.changed.notify_all();
        while !state.is_open {
            state = self
                .changed
                .wait(state)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
    }

    /// Wait until the worker has arrived at the closed gate.
    pub(crate) fn wait_entered(&self) -> bool {
        let deadline = Instant::now() + GATE_TIMEOUT;
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        while !state.is_entered {
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            let (next, _) = self
                .changed
                .wait_timeout(state, deadline - now)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state = next;
        }
        true
    }
}

/// Build the hook that holds a worker at `gate` before its first receive.
fn gate_hook(gate: &Arc<Gate>) -> Arc<dyn Fn() + Send + Sync> {
    let gate = Arc::clone(gate);
    Arc::new(move || gate.pass())
}

/// Build a file handler over a capability-created file, held at `gate`.
pub(crate) fn gated_file_handler(
    gate: &Arc<Gate>,
    file: File,
    interval: usize,
    batch: usize,
) -> FemtoFileHandler {
    let mut config = TestConfig::new(BufWriter::new(file.into_std()), DefaultFormatter);
    config.capacity = QUEUE_CAPACITY;
    config.flush_interval = interval;
    config.overflow_policy = OverflowPolicy::Block;
    config.batch = bench_ok(
        BatchConfig::new(batch),
        "the benchmark batch capacity is non-zero",
    );
    config.before_receive = Some(gate_hook(gate));
    FemtoFileHandler::with_writer_for_test(config)
}

/// Build a stream handler over an OS-backed writer, held at `gate`.
pub(crate) fn gated_stream_handler<W>(
    writer: W,
    gate: &Arc<Gate>,
    batch: usize,
) -> FemtoStreamHandler
where
    W: std::io::Write + Send + 'static,
{
    let config = StreamHandlerConfig::default()
        .with_capacity(QUEUE_CAPACITY)
        .with_batch(bench_ok(
            BatchConfig::new(batch),
            "the benchmark batch capacity is non-zero",
        ))
        .with_before_receive(Some(gate_hook(gate)));
    FemtoStreamHandler::with_test_config(writer, DefaultFormatter, config)
}

/// Build a burst's records before it is timed.
fn build_records(record_len: usize) -> Vec<FemtoLogRecord> {
    (0..RECORDS_PER_ITERATION)
        .map(|index| {
            let message = payload(record_len, index);
            FemtoLogRecord::new(BENCH_LOGGER, FemtoLevel::Info, &message)
        })
        .collect()
}

/// Time one preloaded burst from gate release to acknowledged flush.
fn time_preloaded(
    handler: &dyn FemtoHandlerTrait,
    gate: &Gate,
    records: &[FemtoLogRecord],
) -> Duration {
    for record in records {
        bench_ok(
            handler.handle(record.clone()),
            "the benchmark queue must accept every record",
        );
    }
    assert!(
        gate.wait_entered(),
        "the worker never reached the closed gate within {GATE_TIMEOUT:?}",
    );

    std::thread::scope(|scope| {
        let (result_tx, result_rx) = std::sync::mpsc::channel();
        scope.spawn(move || {
            let _sent = result_tx.send(handler.flush());
        });
        let start = Instant::now();
        gate.open();
        let is_acknowledged = bench_ok(
            result_rx.recv_timeout(GATE_TIMEOUT),
            "the worker must acknowledge the gated flush",
        );
        let elapsed = start.elapsed();
        assert!(is_acknowledged, "the gated flush must be acknowledged");
        elapsed
    })
}

/// A handler built for one cycle, plus the check its sink applies after it.
type Sample = (Box<dyn FemtoHandlerTrait>, Box<dyn FnOnce()>);

/// Register one gated workload for every declared message size.
///
/// Every measured cycle builds a fresh handler, preloads it while its
/// before-receive hook is closed, times release to acknowledged flush, and
/// then checks that the sink received exactly one burst's formatted bytes.
fn benchmark_gated<Build>(c: &mut Criterion, workload: GatedWorkload<'_>, build: Build)
where
    Build: Fn(&Arc<Gate>, usize, usize) -> Sample,
{
    let GatedWorkload {
        group_name,
        kind,
        batch_capacity,
    } = workload;
    let mut group = c.benchmark_group(group_name);
    group.sample_size(50);
    group.throughput(Throughput::Elements(RECORDS_PER_ITERATION as u64));
    for &record_len in MESSAGE_SIZES {
        let id = format!("records_{record_len}_bytes");
        group.bench_with_input(BenchmarkId::new(kind, &id), &record_len, |b, &len| {
            b.iter_custom(|iterations| {
                let records = build_records(len);
                let mut elapsed = Duration::ZERO;
                for _ in 0..iterations {
                    let gate = Arc::new(Gate::closed());
                    let (handler, verify) = build(&gate, batch_capacity, len);
                    elapsed += time_preloaded(&*handler, &gate, &records);
                    drop(handler);
                    verify();
                }
                elapsed
            });
        });
    }
    group.finish();
}

/// One gated workload family.
#[derive(Clone, Copy)]
struct GatedWorkload<'a> {
    /// Benchmark group name.
    group_name: &'a str,
    /// Label distinguishing the arms.
    kind: &'a str,
    /// Drain capacity under measurement.
    batch_capacity: usize,
}

/// Open independent append and read handles while retaining the directory.
pub(crate) fn open_sample_file() -> (File, File, tempfile::TempDir) {
    let temp = bench_ok(tempfile::tempdir(), "creating the benchmark directory");
    let dir = bench_ok(
        cap_std::fs::Dir::open_ambient_dir(temp.path(), cap_std::ambient_authority()),
        "opening the benchmark directory",
    );
    let writer = bench_ok(
        dir.open_with("batching.log", OpenOptions::new().create(true).append(true)),
        "opening the benchmark append writer",
    );
    let reader = bench_ok(dir.open("batching.log"), "opening the benchmark reader");
    (writer, reader, temp)
}

/// Build a file sample with untimed readback after the writer is dropped.
fn file_sample(gate: &Arc<Gate>, batch: usize, len: usize) -> Sample {
    let (writer, mut reader, temp) = open_sample_file();
    let handler = gated_file_handler(gate, writer, FILE_FLUSH_INTERVAL, batch);
    let expected = expected_bytes(1, len);
    let expected_content = formatted_burst(&build_records(len));
    let verify = Box::new(move || {
        let mut content = Vec::new();
        bench_ok(
            reader.read_to_end(&mut content),
            "reading the completed burst",
        );
        assert_eq!(
            content.len() as u64,
            expected,
            "the file must receive exactly one burst's bytes",
        );
        assert_eq!(
            content.iter().filter(|&&byte| byte == b'\n').count(),
            RECORDS_PER_ITERATION,
            "the file must receive one line per completed record",
        );
        assert_eq!(
            content, expected_content,
            "the burst must contain exactly the formatted records",
        );
        // Close both file handles before removing the directory on any platform.
        drop(reader);
        drop(temp);
    });
    (Box::new(handler), verify)
}

/// Benchmark the file handler's saturated consumer over a real file.
pub fn file_workloads(c: &mut Criterion, batch_capacity: usize) {
    benchmark_gated(
        c,
        GatedWorkload {
            group_name: "handler_batching_file_gated",
            kind: "file",
            batch_capacity,
        },
        file_sample,
    );
}

/// Benchmark the stream handler's saturated consumer over an OS pipe.
#[cfg(unix)]
pub fn stream_workloads(c: &mut Criterion, batch_capacity: usize) {
    use std::os::unix::net::UnixStream;
    use std::thread;

    benchmark_gated(
        c,
        GatedWorkload {
            group_name: "handler_batching_stream_gated",
            kind: "stream",
            batch_capacity,
        },
        |gate, batch, len| {
            let (writer, mut reader) = bench_ok(
                UnixStream::pair(),
                "creating a socket pair for the benchmark",
            );
            let expected_content = formatted_burst(&build_records(len));
            let drain =
                thread::spawn(move || drain_reader(&mut reader, expected_bytes(1, len) as usize));
            let handler = gated_stream_handler(writer, gate, batch);
            let verify = Box::new(move || {
                let drained = bench_ok(drain.join(), "the draining reader must finish");
                assert_eq!(
                    drained.bytes as u64,
                    expected_bytes(1, len),
                    "the stream must receive exactly one burst's bytes (reads={})",
                    drained.reads,
                );
                assert_eq!(
                    drained.lines as u64, RECORDS_PER_ITERATION as u64,
                    "the stream must receive one line per completed record (reads={})",
                    drained.reads,
                );
                assert_eq!(
                    drained.capture, expected_content,
                    "the burst must contain exactly the formatted records",
                );
            });
            (Box::new(handler), verify)
        },
    );
}

/// Benchmark the stream handler's saturated consumer (non-Unix stub).
#[cfg(not(unix))]
pub fn stream_workloads(c: &mut Criterion, _batch_capacity: usize) {
    let _ = c;
}
