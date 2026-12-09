//! Preloaded, gated saturated-consumer benchmarks.
//!
//! The end-to-end workloads time a producer enqueueing a burst and waiting for
//! the acknowledged flush, so producer cost is part of the measurement and can
//! dominate it. This module isolates the consumer instead, which is the
//! question drain-loop batching actually answers:
//!
//! 1. Close a gate the worker must pass through before its first write.
//! 2. Enqueue a full burst while the worker is held at the gate.
//! 3. Wait until the worker is demonstrably blocked there.
//! 4. Start timing, release the gate, and stop when the flush acknowledgement
//!    arrives.
//!
//! Worker startup, sink creation, and record generation are outside the timed
//! region, as the plan requires. Both entrypoints register the same IDs, so a
//! saved baseline from capacity 1 compares directly with capacity 64.

#![cfg(feature = "test-util")]

use std::{
    io::BufWriter,
    sync::{Arc, Condvar, Mutex},
    time::{Duration, Instant},
};

use _femtologging_rs::{
    DefaultFormatter, FemtoFormatter, FemtoHandlerTrait, FemtoLevel, FemtoLogRecord,
};
use criterion::{BenchmarkId, Criterion, Throughput};

use crate::support::{
    BENCH_LOGGER, Counters, FILE_FLUSH_INTERVAL, MESSAGE_SIZES, RECORDS_PER_ITERATION, bench_ok,
    build_stream_handler, counting_file, drain_reader, expected_bytes, file_handler_over,
    open_bench_file, payload,
};

/// How long a test waits for the worker to reach or leave the gate.
///
/// Generous enough for a loaded host; a passing run reaches the gate almost
/// immediately.
const GATE_TIMEOUT: Duration = Duration::from_secs(30);

/// Shared state behind the gate.
#[derive(Default)]
struct GateState {
    /// Whether the worker may pass.
    is_open: bool,
    /// Whether the worker has arrived at the gate since it was closed.
    entered: bool,
}

/// A re-armable gate the worker blocks on before its first write.
#[derive(Default)]
struct Gate {
    /// Open/entered state, guarded by one mutex.
    state: Mutex<GateState>,
    /// Signalled when the gate opens or the worker enters.
    changed: Condvar,
}

impl Gate {
    /// Create a gate that is initially open.
    fn new() -> Self {
        Self {
            state: Mutex::new(GateState {
                is_open: true,
                entered: false,
            }),
            changed: Condvar::new(),
        }
    }

    /// Hold the next writer call until [`Gate::open`] runs.
    fn close(&self) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.is_open = false;
        state.entered = false;
    }

    /// Release every waiter and every later arrival.
    fn open(&self) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.is_open = true;
        self.changed.notify_all();
    }

    /// Block the caller until the gate opens, recording its arrival.
    fn pass(&self) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.is_open {
            return;
        }
        state.entered = true;
        self.changed.notify_all();
        while !state.is_open {
            state = self
                .changed
                .wait(state)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
    }

    /// Wait until the worker has arrived at a closed gate.
    fn wait_entered(&self) -> bool {
        let deadline = Instant::now() + GATE_TIMEOUT;
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        while !state.entered {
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

/// Formatter that blocks on `gate` before its first formatting call.
///
/// The gate must block *before* the worker formats anything. Blocking the
/// writer instead would let the capacity-64 arm format its first segment
/// before timing starts while the capacity-one arm formats one record, which
/// flatters batching. Every arm now stops on the same first-record boundary.
struct GatedFormatter<F> {
    /// The real formatter.
    inner: F,
    /// Gate the worker must pass before formatting.
    gate: Arc<Gate>,
}

impl<F> GatedFormatter<F> {
    /// Wrap `inner` so its first call passes through `gate`.
    fn new(inner: F, gate: Arc<Gate>) -> Self {
        Self { inner, gate }
    }
}

impl<F: FemtoFormatter> FemtoFormatter for GatedFormatter<F> {
    fn format(&self, record: &FemtoLogRecord) -> String {
        self.gate.pass();
        self.inner.format(record)
    }
}

/// Enqueue one burst at `record_len`, then time the consumer from release to
/// acknowledged flush.
fn time_gated_burst<H>(handler: &H, gate: &Gate, record_len: usize) -> Duration
where
    H: FemtoHandlerTrait + ?Sized,
{
    gate.close();
    for index in 0..RECORDS_PER_ITERATION {
        let message = payload(record_len, index);
        bench_ok(
            handler.handle(FemtoLogRecord::new(
                BENCH_LOGGER,
                FemtoLevel::Info,
                &message,
            )),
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

/// One sample's environment: the handler, its gate, and its sink check.
struct GatedCase {
    /// Handler under measurement.
    handler: Box<dyn FemtoHandlerTrait>,
    /// Gate the worker is held at before its first write.
    gate: Arc<Gate>,
    /// Verifies, after the sample, that the sink received every byte.
    verify: Box<dyn FnOnce(u64, usize)>,
}

/// Identifies one gated benchmark family.
struct GatedBench<'a> {
    /// Criterion instance the group is registered on.
    c: &'a mut Criterion,
    /// Benchmark group name.
    group_name: &'a str,
    /// Label distinguishing the file and stream arms.
    kind: &'a str,
    /// Drain capacity under measurement.
    batch_capacity: usize,
}

/// Register one gated workload for every declared message size.
///
/// The file and stream arms differ only in how their sink is built and
/// checked, so that difference arrives as `build`; the gate lifecycle, timing
/// loop, and sample configuration live here once.
fn benchmark_gated<Build>(bench: GatedBench<'_>, build: Build)
where
    Build: Fn(usize, &Arc<Gate>) -> GatedCase,
{
    let GatedBench {
        c,
        group_name,
        kind,
        batch_capacity,
    } = bench;
    let mut group = c.benchmark_group(group_name);
    group.sample_size(50);
    group.throughput(Throughput::Elements(RECORDS_PER_ITERATION as u64));
    for &record_len in MESSAGE_SIZES {
        let id = format!("records_{record_len}_bytes");
        group.bench_with_input(BenchmarkId::new(kind, &id), &record_len, |b, &len| {
            b.iter_custom(|iterations| {
                let gate = Arc::new(Gate::new());
                let GatedCase {
                    handler,
                    gate,
                    verify,
                } = build(batch_capacity, &gate);
                let mut elapsed = Duration::ZERO;
                for _ in 0..iterations {
                    elapsed += time_gated_burst(&*handler, &gate, len);
                }
                drop(handler);
                verify(iterations, len);
                elapsed
            });
        });
    }
    group.finish();
}

/// Benchmark the file handler's saturated consumer over a real file.
pub fn file_workloads(c: &mut Criterion, batch_capacity: usize) {
    benchmark_gated(
        GatedBench {
            c,
            group_name: "handler_batching_file_gated",
            kind: "file",
            batch_capacity,
        },
        |batch, gate| {
            let counters = Counters::default();
            let counting = counting_file(open_bench_file(), &counters);
            let formatter = GatedFormatter::new(DefaultFormatter, Arc::clone(gate));
            let handler = file_handler_over(
                BufWriter::new(counting),
                formatter,
                FILE_FLUSH_INTERVAL,
                batch,
            );
            let verify = Box::new(move |iterations: u64, len: usize| {
                let (writes, bytes) = counters.snapshot();
                assert_eq!(
                    bytes as u64,
                    expected_bytes(iterations, len),
                    "the file must receive every formatted byte (writes={writes})",
                );
            });
            GatedCase {
                handler: Box::new(handler),
                gate: Arc::clone(gate),
                verify,
            }
        },
    );
}

/// Benchmark the stream handler's saturated consumer over an OS pipe.
#[cfg(unix)]
pub fn stream_workloads(c: &mut Criterion, batch_capacity: usize) {
    use std::os::unix::net::UnixStream;
    use std::thread;

    benchmark_gated(
        GatedBench {
            c,
            group_name: "handler_batching_stream_gated",
            kind: "stream",
            batch_capacity,
        },
        |batch, gate| {
            let (writer, mut reader) = bench_ok(
                UnixStream::pair(),
                "creating a socket pair for the benchmark",
            );
            let drain = thread::spawn(move || drain_reader(&mut reader));
            let formatter = GatedFormatter::new(DefaultFormatter, Arc::clone(gate));
            let handler = build_stream_handler(writer, formatter, batch);
            let verify = Box::new(move |iterations: u64, len: usize| {
                let (bytes, reads) = bench_ok(drain.join(), "the draining reader must finish");
                assert_eq!(
                    bytes as u64,
                    expected_bytes(iterations, len),
                    "the stream must receive every formatted byte (reads={reads})",
                );
            });
            GatedCase {
                handler: Box::new(handler),
                gate: Arc::clone(gate),
                verify,
            }
        },
    );
}

/// Benchmark the stream handler's saturated consumer (non-Unix stub).
#[cfg(not(unix))]
pub fn stream_workloads(c: &mut Criterion, _batch_capacity: usize) {
    let _ = c;
}
