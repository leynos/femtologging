//! The stream worker's command loop and per-command handlers.
//!
//! The worker owns the writer and formatter on its own thread. Commands are
//! handled in queue order, and the worker drains whatever is already queued
//! before writing, so a burst is submitted as one group while a lone record
//! takes the same path it always did.
//!
//! A flush command flushes the writer and returns the exact I/O result to the
//! producer waiting on it. Because one batch may hold records on both sides of
//! a flush, the drain is split at each flush: the records before it are written
//! as one segment, the flush is acknowledged, and later records form their own
//! segment. That keeps the barrier a caller observes — an acknowledged flush
//! follows every record queued ahead of it — while still grouping records that
//! share a flush.
//!
//! A nonempty segment gets one automatic flush after its records. Under
//! batching that is one flush per segment rather than one per record, which is
//! a deliberate visibility change: a record may sit unwritten until the drain
//! that collected it submits the whole segment. The stream handler already
//! leaves newly written records buffered until the next flush, so the segment
//! boundary is the granularity at which output becomes visible, not a promise
//! about any single record.
//!
//! The loop runs inside a completion guard so that the writer and formatter
//! are dropped, and a panicking worker still wakes every closer, before the
//! guard reports completion.

use std::io::{self, Write};
use std::sync::Arc;

use log::warn;

use super::{StreamCommand, warning::warn_dropped};
use crate::formatter::FemtoFormatter;
use crate::handler::report_drops_then_acknowledge;
use crate::handlers::batching::{BatchConfig, BatchStartError, recv_batch};
use crate::log_record::FemtoLogRecord;
use crate::shutdown::{ShutdownCompletion, run_worker_guarded};
use crate::sync::Receiver;

/// Flushes the writer during worker shutdown and logs, but does not propagate, errors.
fn flush_with_warning<W: Write>(writer: &mut W) {
    if writer.flush().is_err() {
        warn!("FemtoStreamHandler flush error");
    }
}

/// Formats one queued record and appends its newline to `segment`.
///
/// The bytes are held until the segment is submitted, so a write error is
/// reported once for the segment rather than once per record.
fn format_record<F>(formatter: &F, record: &FemtoLogRecord, segment: &mut Vec<u8>)
where
    F: FemtoFormatter,
{
    let message = formatter.format(record);
    segment.extend_from_slice(message.as_bytes());
    segment.push(b'\n');
}

/// Writes a segment's bytes to the writer and empties it.
///
/// A write failure is reported and the bytes are dropped, matching the
/// per-record path's best-effort behaviour: the worker neither retries nor
/// rolls back a partial submission. The caller decides whether a flush follows,
/// so a segment that ends at an explicit flush is not flushed twice.
fn write_segment<W: Write>(writer: &mut W, segment: &mut Vec<u8>) {
    if segment.is_empty() {
        return;
    }
    if writer.write_all(segment).is_err() {
        warn!("FemtoStreamHandler write error");
    }
    segment.clear();
}

/// Flushes the writer and sends the exact I/O result to the waiting producer.
///
/// The flush caller's due drop warning travels on the command so the logging
/// callback runs here, on the worker, rather than on a thread with a deadline
/// to keep. The warning is emitted before the acknowledgement is sent, so a
/// caller that observes the flush succeed cannot do so before the report it
/// carried has been emitted. A logging backend slow enough to consume the
/// caller's remaining budget turns the flush into an acknowledgement timeout;
/// the wait itself is still bounded by that budget.
fn handle_flush_command<W: Write>(
    writer: &mut W,
    ack: &crate::sync::Sender<io::Result<()>>,
    pending_drops: Option<u64>,
) {
    let flush_result = writer.flush();
    let flush_failed = flush_result.is_err();
    report_drops_then_acknowledge(pending_drops, warn_dropped, || {
        let _ = ack.send(flush_result);
    });
    if flush_failed {
        warn!("FemtoStreamHandler flush error");
    }
}

/// Handles one drained batch, splitting it at flush commands.
///
/// Records before a flush are submitted together, then the flush is
/// acknowledged, so no later record in the batch is written before that
/// acknowledgement. A trailing segment with no flush after it is submitted and
/// automatically flushed once; a segment that ends at an explicit flush relies
/// on that flush rather than adding a second one.
fn handle_command_batch<W, F>(writer: &mut W, formatter: &F, commands: Vec<StreamCommand>)
where
    W: Write,
    F: FemtoFormatter,
{
    let mut segment: Vec<u8> = Vec::new();
    for command in commands {
        match command {
            StreamCommand::Record(record) => format_record(formatter, &record, &mut segment),
            StreamCommand::Flush(ack, pending_drops) => {
                // Everything logged before the flush must reach the writer
                // before the acknowledgement; the command's own flush then
                // covers visibility, so no automatic flush is needed here.
                write_segment(writer, &mut segment);
                handle_flush_command(writer, &ack, pending_drops);
            }
        }
    }
    // A trailing segment with no explicit flush must still become visible.
    if !segment.is_empty() {
        write_segment(writer, &mut segment);
        if writer.flush().is_err() {
            warn!("FemtoStreamHandler flush error");
        }
    }
}

/// Owns the writer and formatter on the background thread until the queue closes.
pub(super) fn run_stream_worker<W, F>(
    rx: Receiver<StreamCommand>,
    writer: W,
    formatter: F,
    completion: Arc<ShutdownCompletion>,
    batch: BatchConfig,
) where
    W: Write,
    F: FemtoFormatter,
{
    // The guard is declared before the work moves the writer and formatter in,
    // so those captures drop before completion is reported, including while
    // the worker unwinds. The work closure exists for exactly that lifetime.
    run_worker_guarded(completion, move || {
        let mut writer = writer;
        loop {
            match recv_batch(&rx, batch) {
                Ok(commands) => handle_command_batch(&mut writer, &formatter, commands),
                Err(BatchStartError::Disconnected) => break,
                Err(BatchStartError::ZeroCapacity) => {
                    // The validator refuses a zero capacity at construction, so
                    // reaching here means a caller bypassed it; stop rather than
                    // spin on a batch that can never make progress.
                    warn!("FemtoStreamHandler batch capacity must be greater than zero");
                    break;
                }
            }
        }
        flush_with_warning(&mut writer);
    });
}

#[cfg(test)]
#[path = "worker_batching_tests.rs"]
mod worker_batching_tests;
