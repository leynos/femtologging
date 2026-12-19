//! Flush-handoff diagnostic for the file and stream batching workers.
//!
//! The diagnostic runs one pre-registered 256-observation dataset: 32 blocks
//! per sink, four conditions per block, rotated left by the block index. Each
//! observation preloads 256 256-byte records while the worker is gated, then
//! times gate release to a flush acknowledgement. The current arm uses the
//! public flush caller and forwards its result; the prepared arm queues the
//! production flush command before timing and waits on its direct worker
//! acknowledgement. Output is one JSON row per observation.

#![cfg(feature = "test-util")]

use std::{
    collections::HashSet,
    ffi::{OsStr, OsString},
    io::{self, Read, Write},
    sync::Arc,
    time::{Duration, Instant},
};

use _femtologging_rs::{FemtoHandlerTrait, FemtoLogRecord, HandlerError};
use serde::Serialize;

use crate::support::{
    FILE_FLUSH_INTERVAL, RECORDS_PER_ITERATION, build_records, drain_reader, formatted_burst,
};
use crate::support_gated::{
    GATE_TIMEOUT, Gate, gated_file_handler, gated_stream_handler, open_sample_file,
};

/// Boxed prepared-flush waiter shared by both sink closures.
type PreparedWaiter = Box<dyn FnOnce(Duration) -> io::Result<()> + Send>;

/// CLI flag selecting the diagnostic instead of Criterion benchmarks.
const DIAGNOSTIC_FLAG: &str = "--diagnose-flush-handoff";
/// Blocks per sink; four conditions per block gives 128 observations per sink.
const BLOCK_COUNT: usize = 32;
/// Declared record payload size for the diagnostic.
const RECORD_BYTES: usize = 256;
/// The native one-second acknowledgement budget passed to the prepared waiter.
const ACK_BUDGET: Duration = Duration::from_secs(1);
/// Total observations across both sinks.
const OBSERVATION_COUNT: usize = 2 * BLOCK_COUNT * 4;

/// Which flush handoff an observation measures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// The public flush caller with acknowledgement forwarding.
    Current,
    /// The prepared seam waiting directly on the worker acknowledgement.
    Prepared,
}

impl Mode {
    /// Stable JSON label for this mode.
    fn label(self) -> &'static str {
        match self {
            Self::Current => "current",
            Self::Prepared => "prepared",
        }
    }
}

/// One block condition: handoff mode and drain capacity.
#[derive(Clone, Copy, Debug)]
struct Condition {
    /// Handoff under test.
    mode: Mode,
    /// Worker drain capacity.
    capacity: usize,
}

/// Unrotated `(mode, capacity)` order within every block.
const BASE_ORDER: [(Mode, usize); 4] = [
    (Mode::Current, 1),
    (Mode::Prepared, 1),
    (Mode::Current, 64),
    (Mode::Prepared, 64),
];

/// Condition at `position` after rotating the block order left by the block index.
fn condition_at(block: usize, position: usize) -> Condition {
    let index = (position + block) & (BASE_ORDER.len() - 1);
    let (mode, capacity) = BASE_ORDER.get(index).copied().unwrap_or((Mode::Current, 1));
    Condition { mode, capacity }
}

/// One emitted JSON observation row.
#[derive(Debug, Serialize)]
struct Observation {
    /// Sink name: `file` or `stream`.
    sink: &'static str,
    /// Block index within the sink, 0 through 31.
    block: usize,
    /// Condition index after rotation, 0 through 3.
    position: usize,
    /// Handoff mode label.
    mode: &'static str,
    /// Drain capacity, 1 or 64.
    capacity: usize,
    /// Elapsed gate-release-to-acknowledgement nanoseconds.
    elapsed_ns: u64,
    /// `ok` or the acknowledgement failure description.
    ack_status: String,
    /// `ok` or the output verification failure description.
    output_status: String,
}

/// Start a row for `sink`, `block`, `position`, and `condition`.
fn base_observation(
    sink: &'static str,
    block: usize,
    position: usize,
    condition: Condition,
) -> Observation {
    Observation {
        sink,
        block,
        position,
        mode: condition.mode.label(),
        capacity: condition.capacity,
        elapsed_ns: 0,
        ack_status: String::new(),
        output_status: String::new(),
    }
}

/// Convert a duration to nanoseconds, saturating at `u64::MAX`.
fn as_nanos(duration: Duration) -> u64 {
    u64::try_from(duration.as_nanos()).unwrap_or(u64::MAX)
}

/// Run the diagnostic only when the CLI requests it, validating arguments first.
///
/// Returns `Ok(false)` when the flag is absent so Criterion can run normally.
/// Returns `Ok(true)` after a complete, validated dataset has been emitted.
pub fn maybe_run_diagnostic() -> Result<bool, String> {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    if !args.iter().any(|arg| arg == OsStr::new(DIAGNOSTIC_FLAG)) {
        return Ok(false);
    }
    if args.len() != 1 {
        return Err(format!("usage: {DIAGNOSTIC_FLAG}"));
    }
    let stdout = io::stdout();
    let mut out = io::BufWriter::new(stdout.lock());
    let mut rows = Vec::with_capacity(OBSERVATION_COUNT);
    collect_file(&mut rows, &mut out)?;
    collect_stream(&mut rows, &mut out)?;
    out.flush()
        .map_err(|error| format!("flushing diagnostic output: {error}"))?;
    validate(&rows)?;
    Ok(true)
}

/// Emit one row as JSON and retain it for final validation.
fn emit<W: Write>(
    out: &mut W,
    rows: &mut Vec<Observation>,
    row: Observation,
) -> Result<(), String> {
    serde_json::to_writer(&mut *out, &row)
        .map_err(|error| format!("serialising observation: {error}"))?;
    out.write_all(b"\n")
        .and_then(|()| out.flush())
        .map_err(|error| format!("writing observation: {error}"))?;
    rows.push(row);
    Ok(())
}

/// Collect the 128 file observations.
fn collect_file<W: Write>(rows: &mut Vec<Observation>, out: &mut W) -> Result<(), String> {
    let records = build_records(RECORDS_PER_ITERATION, RECORD_BYTES);
    let expected = formatted_burst(&records);
    for block in 0..BLOCK_COUNT {
        for position in 0..4 {
            let condition = condition_at(block, position);
            let row = file_observation(block, position, condition, &records, &expected);
            emit(out, rows, row)?;
        }
    }
    Ok(())
}

/// Collect the 128 stream observations.
#[cfg(unix)]
fn collect_stream<W: Write>(rows: &mut Vec<Observation>, out: &mut W) -> Result<(), String> {
    let records = build_records(RECORDS_PER_ITERATION, RECORD_BYTES);
    let expected = formatted_burst(&records);
    for block in 0..BLOCK_COUNT {
        for position in 0..4 {
            let condition = condition_at(block, position);
            let row = stream_observation(block, position, condition, &records, &expected);
            emit(out, rows, row)?;
        }
    }
    Ok(())
}

/// Reject the stream sink on platforms without the Unix socket pair.
#[cfg(not(unix))]
fn collect_stream<W: Write>(_rows: &mut Vec<Observation>, _out: &mut W) -> Result<(), String> {
    Err("flush-handoff diagnostic stream sink requires Unix".to_owned())
}

/// Run one observation and capture elapsed time and acknowledgement status.
fn run_observation<H, P>(
    handler: &H,
    gate: &Gate,
    condition: Condition,
    records: &[FemtoLogRecord],
    prepare: P,
) -> (Duration, String)
where
    H: FemtoHandlerTrait,
    P: FnOnce(&H) -> Result<PreparedWaiter, HandlerError>,
{
    for record in records {
        if let Err(error) = handler.handle(record.clone()) {
            gate.open();
            return (Duration::ZERO, format!("preload_error:{error}"));
        }
    }
    if !gate.wait_entered() {
        gate.open();
        return (Duration::ZERO, "gate_timeout".to_owned());
    }
    match condition.mode {
        Mode::Prepared => match prepare(handler) {
            Ok(waiter) => {
                let start = Instant::now();
                gate.open();
                let result = waiter(ACK_BUDGET);
                let elapsed = start.elapsed();
                let status = match result {
                    Ok(()) => "ok".to_owned(),
                    Err(error) => format!("ack_error:{error}"),
                };
                (elapsed, status)
            }
            Err(error) => {
                gate.open();
                (Duration::ZERO, format!("admission_error:{error}"))
            }
        },
        Mode::Current => std::thread::scope(|scope| {
            let (result_tx, result_rx) = std::sync::mpsc::channel();
            scope.spawn(move || {
                let _ = result_tx.send(handler.flush());
            });
            let start = Instant::now();
            gate.open();
            match result_rx.recv_timeout(GATE_TIMEOUT) {
                Ok(true) => (start.elapsed(), "ok".to_owned()),
                Ok(false) => (start.elapsed(), "flush_failed".to_owned()),
                Err(error) => (start.elapsed(), format!("forward_timeout:{error}")),
            }
        }),
    }
}

/// Verify a completed file contains exactly `expected` bytes in order.
fn verify_file(reader: &mut impl Read, expected: &[u8]) -> String {
    let mut content = Vec::new();
    match reader.read_to_end(&mut content) {
        Ok(_) if content == expected => "ok".to_owned(),
        Ok(_) => format!(
            "mismatch:bytes={}expected={}",
            content.len(),
            expected.len()
        ),
        Err(error) => format!("read_error:{error}"),
    }
}

/// Run and verify one file observation.
fn file_observation(
    block: usize,
    position: usize,
    condition: Condition,
    records: &[FemtoLogRecord],
    expected: &[u8],
) -> Observation {
    let gate = Arc::new(Gate::closed());
    let (writer, mut reader, temp) = open_sample_file();
    let handler = gated_file_handler(&gate, writer, FILE_FLUSH_INTERVAL, condition.capacity);
    let (elapsed, ack_status) = run_observation(&handler, &gate, condition, records, |handler| {
        handler
            .prepare_flush_for_test()
            .map(|waiter| Box::new(waiter) as PreparedWaiter)
    });
    drop(handler);
    let output_status = verify_file(&mut reader, expected);
    drop((reader, temp));
    let mut row = base_observation("file", block, position, condition);
    row.elapsed_ns = as_nanos(elapsed);
    row.ack_status = ack_status;
    row.output_status = output_status;
    row
}

/// Run and verify one stream observation.
#[cfg(unix)]
fn stream_observation(
    block: usize,
    position: usize,
    condition: Condition,
    records: &[FemtoLogRecord],
    expected: &[u8],
) -> Observation {
    use std::os::unix::net::UnixStream;
    use std::thread;

    let gate = Arc::new(Gate::closed());
    let (writer, mut reader) = match UnixStream::pair() {
        Ok(pair) => pair,
        Err(error) => {
            let mut row = base_observation("stream", block, position, condition);
            row.ack_status = format!("socket_error:{error}");
            row.output_status = "not_checked".to_owned();
            return row;
        }
    };
    let expected_len = expected.len();
    let drain = thread::spawn(move || drain_reader(&mut reader, expected_len));
    let handler = gated_stream_handler(writer, &gate, condition.capacity);
    let (elapsed, ack_status) = run_observation(&handler, &gate, condition, records, |handler| {
        handler
            .prepare_flush_for_test()
            .map(|waiter| Box::new(waiter) as PreparedWaiter)
    });
    drop(handler);
    let output_status = match drain.join() {
        Ok(drained) if drained.matches(expected) => "ok".to_owned(),
        Ok(drained) => format!(
            "mismatch:bytes={}lines={}expected={}",
            drained.bytes,
            drained.lines,
            expected.len()
        ),
        Err(_) => "drain_join_error".to_owned(),
    };
    let mut row = base_observation("stream", block, position, condition);
    row.elapsed_ns = as_nanos(elapsed);
    row.ack_status = ack_status;
    row.output_status = output_status;
    row
}

/// Check count, expected order, uniqueness, and successful statuses.
fn validate(rows: &[Observation]) -> Result<(), String> {
    if rows.len() != OBSERVATION_COUNT {
        return Err(format!(
            "expected {OBSERVATION_COUNT} observations, got {}",
            rows.len()
        ));
    }
    let mut index = 0;
    let mut seen = HashSet::new();
    for sink in ["file", "stream"] {
        for block in 0..BLOCK_COUNT {
            for position in 0..4 {
                let condition = condition_at(block, position);
                let row = rows
                    .get(index)
                    .ok_or_else(|| format!("missing observation at {index}"))?;
                index += 1;
                let key = (row.sink, row.block, row.position, row.mode, row.capacity);
                if !seen.insert(key) {
                    return Err(format!("duplicate observation key: {key:?}"));
                }
                let expected = (
                    sink,
                    block,
                    position,
                    condition.mode.label(),
                    condition.capacity,
                );
                if key != expected {
                    return Err(format!(
                        "observation order mismatch: {key:?} != {expected:?}"
                    ));
                }
                if row.ack_status != "ok" || row.output_status != "ok" {
                    return Err(format!("observation failed: {row:?}"));
                }
            }
        }
    }
    if index != rows.len() {
        return Err(format!("unexpected extra observations after {index}"));
    }
    Ok(())
}
