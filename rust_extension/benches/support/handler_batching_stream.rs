//! Stream-handler benchmark sinks and workloads.
//!
//! The OS-backed stream arm drains its socket through a queue so every
//! measured burst's exact bytes can be checked after the flush
//! acknowledgement, outside the timed region. The gated single-burst arm
//! uses the simpler bounded capture in `drain_reader`.

use std::{
    collections::VecDeque,
    io::{self, Read},
    sync::{Arc, Condvar, Mutex},
    time::{Duration, Instant},
};

use _femtologging_rs::DefaultFormatter;
use criterion::{BenchmarkId, Criterion, Throughput};

use super::{
    BurstHooks, MESSAGE_SIZES, RECORDS_PER_ITERATION, bench_ok, build_records,
    build_stream_handler, expected_bytes, formatted_burst, time_bursts,
};

/// What a draining reader observed from the sink.
pub(crate) struct Drained {
    /// Bytes read.
    pub(crate) bytes: usize,
    /// Newline bytes read; every formatted record ends in exactly one.
    pub(crate) lines: usize,
    /// Read calls that returned data.
    pub(crate) reads: usize,
    /// The first `capture_limit` bytes read.
    pub(crate) capture: Vec<u8>,
}

impl Drained {
    /// Return whether the drain observed exactly `expected` bytes in order.
    pub(crate) fn matches(&self, expected: &[u8]) -> bool {
        self.bytes == expected.len()
            && self.lines == RECORDS_PER_ITERATION
            && self.capture == expected
    }
}

/// Account for one read chunk's lines and captured prefix.
fn note_chunk(drained: &mut Drained, chunk: &[u8], capture_limit: usize) {
    drained.lines += chunk.iter().filter(|&&byte| byte == b'\n').count();
    if drained.capture.len() >= capture_limit {
        return;
    }
    let room = capture_limit - drained.capture.len();
    let take = room.min(chunk.len());
    if let Some(prefix) = chunk.get(..take) {
        drained.capture.extend_from_slice(prefix);
    }
}

/// Read until the writer closes.
///
/// A read error other than an interruption ends the drain: the benchmark has
/// already asserted the byte and line counts it expects, and a broken pipe
/// would fail those assertions rather than needing a second report.
pub(crate) fn drain_reader(reader: &mut impl Read, capture_limit: usize) -> Drained {
    let mut drained = Drained {
        bytes: 0,
        lines: 0,
        reads: 0,
        capture: Vec::new(),
    };
    let mut buf = [0u8; 64 * 1024];
    loop {
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(count) => {
                drained.bytes += count;
                if let Some(chunk) = buf.get(..count) {
                    note_chunk(&mut drained, chunk, capture_limit);
                }
                drained.reads += 1;
            }
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
    drained
}

/// A draining reader that yields each measured burst's exact bytes.
#[derive(Default)]
struct DrainQueue {
    /// Shared capture state.
    state: Mutex<DrainState>,
    /// Signalled when bytes arrive or the reader finishes.
    changed: Condvar,
}

/// State shared between the reader and the burst verifier.
#[derive(Default)]
struct DrainState {
    /// Bytes read but not yet consumed by a burst check.
    bytes: VecDeque<u8>,
    /// Total bytes read.
    total: usize,
    /// Total newlines read.
    lines: usize,
    /// Read calls that returned data.
    reads: usize,
    /// Whether the reader has finished.
    is_finished: bool,
}

impl DrainQueue {
    /// Record one read chunk.
    fn push(&self, chunk: &[u8]) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.total += chunk.len();
        state.lines += chunk.iter().filter(|&&byte| byte == b'\n').count();
        state.reads += 1;
        state.bytes.extend(chunk);
        self.changed.notify_all();
    }

    /// Mark the reader as finished.
    fn finish(&self) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.is_finished = true;
        self.changed.notify_all();
    }

    /// Take the next `len` bytes, waiting for the reader to deliver them.
    ///
    /// A reader that finishes or stalls returns what it has; the caller's
    /// equality check then reports the shortfall rather than hanging.
    fn take_burst(&self, len: usize) -> Vec<u8> {
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        loop {
            if state.bytes.len() >= len {
                return state.bytes.drain(..len).collect();
            }
            if state.is_finished || Instant::now() >= deadline {
                return state.bytes.drain(..).collect();
            }
            let now = Instant::now();
            let (next, _) = self
                .changed
                .wait_timeout(state, deadline - now)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state = next;
        }
    }

    /// Return `(bytes, lines, reads)` observed by the reader.
    fn totals(&self) -> (usize, usize, usize) {
        let state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (state.total, state.lines, state.reads)
    }
}

/// Read until the writer closes, queueing every chunk for burst checks.
fn drain_to_queue(reader: &mut impl Read, queue: &DrainQueue) {
    let mut buf = [0u8; 64 * 1024];
    loop {
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(count) => {
                if let Some(chunk) = buf.get(..count) {
                    queue.push(chunk);
                }
            }
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
    queue.finish();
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
                let burst_bytes = expected_bytes(1, len) as usize;
                let expected = formatted_burst(&build_records(RECORDS_PER_ITERATION, len));
                let (writer, mut reader) = bench_ok(
                    UnixStream::pair(),
                    "creating a socket pair for the benchmark",
                );
                let queue = Arc::new(DrainQueue::default());
                let reader_queue = Arc::clone(&queue);
                let drain = thread::spawn(move || drain_to_queue(&mut reader, &reader_queue));
                let elapsed = time_bursts(
                    iterations,
                    len,
                    || build_stream_handler(writer, DefaultFormatter, batch_capacity),
                    BurstHooks::new(
                        || (),
                        || {
                            assert_eq!(
                                queue.take_burst(burst_bytes),
                                expected,
                                "every stream burst must contain exactly the formatted records",
                            );
                        },
                    ),
                );
                bench_ok(drain.join(), "the draining reader must finish");
                let (bytes, lines, reads) = queue.totals();
                assert_eq!(
                    bytes as u64,
                    expected_bytes(iterations, len),
                    "the stream must receive every formatted byte (reads={reads})",
                );
                assert_eq!(
                    lines as u64,
                    iterations * RECORDS_PER_ITERATION as u64,
                    "the stream must receive one line per completed record (reads={reads})",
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
