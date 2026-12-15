//! Background worker thread for [`FemtoFileHandler`].
//!
//! This module owns the asynchronous file writing loop. The worker receives
//! `FileCommand` values over a channel, writes log records, flushes the
//! underlying writer, and notifies the handler when flushes complete. Tests
//! can spawn a worker with [`spawn_worker`] and inspect `FlushTracker` to
//! verify flushing behaviour.

use std::{
    io::{self, Seek, Write},
    sync::{Arc, Barrier},
};

use log::{error, warn};

use super::config::HandlerConfig;
use super::flush_tracker::FlushTracker;
use crate::handlers::batch_io::{self, Segment};
use crate::handlers::batching::{BatchConfig, BatchStartError, recv_batch};
use crate::shutdown::{CompleteOnDrop, ShutdownCompletion, TerminalStatus};
use crate::sync::{JoinHandle, Sender, bounded, spawn};
use crate::{formatter::FemtoFormatter, log_record::FemtoLogRecord};

/// Commands sent to the worker thread.
///
/// The worker processes these commands in sequence, writing records or
/// performing explicit flushes as directed.
pub enum FileCommand {
    /// Write a log record to the underlying writer.
    Record(Box<FemtoLogRecord>),
    /// Flush the writer and acknowledge completion on the provided channel.
    Flush(Sender<io::Result<()>>),
}

/// Strategy for rotating the log file before writes.
///
/// Implementations can inspect the formatted message and writer state to decide
/// whether rotation is needed. The worker calls `before_write` before each record
/// is written.
pub trait RotationStrategy<W>: Send
where
    W: Write + Seek,
{
    /// Inspect the writer and message; rotate if needed.
    ///
    /// Returns `Ok(true)` if rotation occurred, `Ok(false)` if no rotation was needed,
    /// or `Err` if rotation failed.
    fn before_write(&mut self, writer: &mut W, formatted: &str) -> io::Result<bool>;

    /// Report whether the worker may submit several records in one write.
    ///
    /// The default is deliberately conservative: a strategy that consults each
    /// record's formatted length or the writer's current position must observe
    /// every record boundary, and grouping would hide them. Returning `true`
    /// certifies that [`before_write`] has no record-dependent side effects and
    /// that omitting its calls for grouped records cannot change behaviour.
    ///
    /// [`before_write`]: RotationStrategy::before_write
    fn groups_records(&self) -> bool {
        false
    }
}

/// Explicit strategy representing the absence of rotation logic.
///
/// A dedicated type avoids relying on the unit type to convey intent and keeps
/// error handling straightforward. The strategy guarantees it never reports an
/// error so the worker avoids logging spurious rotation failures when
/// rotation is disabled.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoRotation;

impl<W: Write + Seek> RotationStrategy<W> for NoRotation {
    fn before_write(&mut self, _writer: &mut W, _formatted: &str) -> io::Result<bool> {
        Ok(false)
    }

    fn groups_records(&self) -> bool {
        // The callback is a no-op, so grouping records cannot skip work that
        // depended on seeing each one.
        true
    }
}

/// Configuration for the background worker thread.
///
/// Specifies the channel `capacity`, batch-drain configuration, `flush_interval`,
/// and optional synchronisation `start_barrier` for tests.
pub struct WorkerConfig {
    /// Capacity of the command channel.
    pub capacity: usize,
    /// Maximum number of commands to drain after the blocking receive.
    pub batch: BatchConfig,
    /// Number of writes between automatic flushes (0 disables periodic flushing).
    pub flush_interval: usize,
    /// Optional barrier for synchronising worker startup in tests.
    pub start_barrier: Option<Arc<Barrier>>,
    /// Optional hook called once before the first receive.
    ///
    /// Benchmarks hold the consumer here until the queued burst is ready, so
    /// no measured arm pays receive work the other does not. Calling it once
    /// keeps the hook's own cost out of the per-receive loop for every arm,
    /// including capacity one, which receives far more often. Production
    /// construction leaves it unset.
    #[cfg(any(test, feature = "test-util"))]
    pub before_receive: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl WorkerConfig {
    /// Build a configuration with the default batch and no test-only seams.
    const fn base(capacity: usize, flush_interval: usize) -> Self {
        Self {
            capacity,
            batch: BatchConfig::DEFAULT,
            flush_interval,
            start_barrier: None,
            #[cfg(any(test, feature = "test-util"))]
            before_receive: None,
        }
    }
}

impl Default for WorkerConfig {
    fn default() -> Self {
        Self::base(super::config::DEFAULT_CHANNEL_CAPACITY, 1)
    }
}

impl From<&HandlerConfig> for WorkerConfig {
    fn from(cfg: &HandlerConfig) -> Self {
        Self::base(cfg.capacity, cfg.flush_interval)
    }
}

/// Groups the writer, rotation state, and flush counter that are owned by one
/// worker thread.
struct WorkerState<W, R> {
    /// Buffered writer mutated only by the worker thread.
    writer: W,
    /// Rotation policy invoked immediately before each formatted record write.
    rotation: R,
    /// Tracks writes and periodic flush boundaries for this writer.
    tracker: FlushTracker,
}

impl<W, R> WorkerState<W, R>
where
    W: Write + Seek,
    R: RotationStrategy<W>,
{
    /// Creates worker-owned state and starts a fresh flush-counting epoch.
    const fn new(writer: W, rotation: R, flush_interval: usize) -> Self {
        Self {
            writer,
            rotation,
            tracker: FlushTracker::new(flush_interval),
        }
    }

    /// Formats and writes a record on the worker thread; rotation failures are
    /// logged and do not prevent the record write from being attempted.
    fn handle_record<F>(&mut self, formatter: &F, record: &FemtoLogRecord)
    where
        F: FemtoFormatter,
    {
        let message = formatter.format(record);
        if let Err(err) = self.rotation.before_write(&mut self.writer, &message) {
            error!("FemtoFileHandler rotation error; writing record without rotating: {err}");
        }
        if let Err(err) =
            super::io_utils::write_record(&mut self.writer, &message, &mut self.tracker)
        {
            warn!("FemtoFileHandler write error: {err}");
        }
    }

    /// Flushes buffered output, resets the write counter on success, and sends
    /// the result to the waiting caller.
    fn handle_flush(&mut self, ack_tx: &Sender<io::Result<()>>) {
        let flush_result = self.writer.flush();
        if let Err(err) = &flush_result {
            warn!("FemtoFileHandler flush error: {err}");
        } else {
            self.tracker.reset();
        }
        if ack_tx.send(flush_result).is_err() {
            warn!("FemtoFileHandler flush ack channel disconnected");
        }
    }

    /// Performs the terminal flush used when the command channel closes.
    fn final_flush(&mut self) {
        if let Err(err) = self.writer.flush() {
            warn!("FemtoFileHandler final flush error: {err}");
        }
    }

    /// Processes commands in receive order so records and flush acknowledgements
    /// observe one worker-owned I/O sequence.
    ///
    /// A strategy that permits grouping drains consecutive records into one
    /// bounded segment and submits them with a vectored write; every other
    /// strategy keeps the per-record path, where `before_write` precedes the
    /// matching record's write.
    fn process_batch<F>(&mut self, formatter: &F, commands: Vec<FileCommand>)
    where
        F: FemtoFormatter,
    {
        if self.rotation.groups_records() {
            self.process_grouped_batch(formatter, commands);
            return;
        }
        for command in commands {
            match command {
                FileCommand::Record(record) => self.handle_record(formatter, &record),
                FileCommand::Flush(ack_tx) => self.handle_flush(&ack_tx),
            }
        }
    }

    /// Maximum records the next segment may hold before a flush is due.
    fn segment_record_cap(&self) -> usize {
        self.tracker
            .records_until_flush()
            .min(batch_io::MAX_SEGMENT_RECORDS)
    }

    /// Drains a grouped batch, splitting it at explicit flushes and periodic
    /// flush boundaries.
    fn process_grouped_batch<F>(&mut self, formatter: &F, commands: Vec<FileCommand>)
    where
        F: FemtoFormatter,
    {
        let mut segment = Segment::new();
        for command in commands {
            match command {
                FileCommand::Record(record) => {
                    let line = format_line(formatter, &record);
                    self.retain_line(line, &mut segment);
                }
                FileCommand::Flush(ack_tx) => {
                    // Everything queued before the flush must be submitted
                    // before its acknowledgement.
                    self.submit_segment(&mut segment);
                    self.handle_flush(&ack_tx);
                }
            }
        }
        self.submit_segment(&mut segment);
    }

    /// Retains `line` in `segment`, submitting first when either bound is met.
    fn retain_line(&mut self, line: Vec<u8>, segment: &mut Segment) {
        let mut pending = line;
        let mut cap = self.segment_record_cap();
        while let Err(returned) = segment.push(pending, cap) {
            self.submit_segment(segment);
            // A submission can cross a periodic-flush boundary, so the next
            // segment's ceiling is recomputed rather than reused.
            cap = self.segment_record_cap();
            pending = returned;
        }
        if segment.len() >= cap {
            self.submit_segment(segment);
        }
    }

    /// Submits the segment's records and counts only whole ones for flushing.
    fn submit_segment(&mut self, segment: &mut Segment) {
        if segment.is_empty() {
            return;
        }
        let lines = segment.take();
        let outcome = batch_io::submit_segment(&mut self.writer, &lines);
        let dropped = outcome.dropped_records();
        let offered = outcome.offered_records;
        if let Some(err) = outcome.first_error {
            warn!("FemtoFileHandler write error: {err}; {dropped} of {offered} records dropped");
        }
        // The tracker warns about a failed periodic flush itself, and the
        // write path has no further recovery to attempt for it.
        let _flush_error = self
            .tracker
            .record_writes(&mut self.writer, outcome.completed_records);
    }
}

/// Formats one record and appends the newline the handler has always written.
fn format_line<F>(formatter: &F, record: &FemtoLogRecord) -> Vec<u8>
where
    F: FemtoFormatter,
{
    let mut line = formatter.format(record).into_bytes();
    line.push(b'\n');
    line
}

/// Spawn a background worker thread for file handling.
///
/// The worker receives [`FileCommand`] values over a channel, writes formatted
/// records to `writer`, applies the `rotation` strategy before each write, and
/// flushes periodically according to `config.flush_interval`.
///
/// # Parameters
///
/// - `writer`: The underlying writer (typically a file).
/// - `formatter`: Formats log records into strings.
/// - `config`: Worker configuration (capacity, flush interval, optional start barrier).
/// - `rotation`: Strategy for rotating the log file before writes.
///
/// # Returns
///
/// A tuple containing:
/// - Command sender for enqueueing records and flush requests.
/// - Completion broadcast signalled when the worker thread exits, shared with
///   every closer rather than consumed by one.
/// - Terminal verdict recorded by the worker as it leaves, so a closer that
///   no longer owns the join handle still learns whether the exit was clean.
/// - Join handle for the worker thread.
pub fn spawn_worker<W, F, R>(
    writer: W,
    formatter: F,
    config: WorkerConfig,
    rotation: R,
) -> (
    Sender<FileCommand>,
    Arc<ShutdownCompletion>,
    Arc<TerminalStatus>,
    JoinHandle<()>,
)
where
    W: Write + Seek + Send + 'static,
    F: FemtoFormatter + Send + 'static,
    R: RotationStrategy<W> + Send + 'static,
{
    let WorkerConfig {
        capacity,
        batch,
        flush_interval,
        start_barrier,
        #[cfg(any(test, feature = "test-util"))]
        before_receive,
    } = config;
    let (tx, rx) = bounded(capacity);
    let completion = ShutdownCompletion::new();
    let terminal = TerminalStatus::new();
    let worker_completion = Arc::clone(&completion);
    let worker_terminal = Arc::clone(&terminal);
    let handle = spawn(move || {
        // Declared first so it drops last: the worker state below is torn down
        // before closers are told the worker has stopped, and a panic in that
        // state still signals them instead of leaving every closer to time out.
        // The terminal verdict is recorded from this frame, where a panic is
        // still visible, so a closer without the join handle can report it.
        let _signal = CompleteOnDrop::with_terminal(worker_completion, worker_terminal);
        // Captured variables drop after this body's locals, so `rx` and
        // `formatter` would outlive `_signal`. Rebinding under distinct names
        // makes them drop first, so every resource the worker owns is released
        // before closers wake.
        let (worker_rx, worker_formatter) = (rx, formatter);
        if let Some(b) = start_barrier {
            b.wait();
        }
        let mut state = WorkerState::new(writer, rotation, flush_interval);
        // Benchmarks hold the worker here until the burst is queued. The hook
        // runs once, before the first receive, so no per-receive cost can
        // favour the arm that receives less often.
        #[cfg(any(test, feature = "test-util"))]
        if let Some(hook) = before_receive.as_ref() {
            hook();
        }
        // Keep receive, record, flush, and terminal-shutdown work on the same
        // worker-owned writer so their I/O stays in channel order.
        loop {
            match recv_batch(&worker_rx, batch) {
                Ok(commands) => state.process_batch(&worker_formatter, commands),
                Err(BatchStartError::Disconnected) => break,
                Err(BatchStartError::ZeroCapacity) => {
                    error!("FemtoFileHandler batch capacity must be greater than zero");
                    break;
                }
            }
        }
        state.final_flush();
    });
    (tx, completion, terminal, handle)
}

// The grouping tests drive concrete `crossbeam_channel` endpoints and a
// concrete writer, which the Loom configuration does not provide; the heavy
// lane's file model covers the Loom configuration.
#[cfg(all(test, not(loom)))]
#[path = "worker_grouping_tests.rs"]
mod worker_grouping_tests;

#[cfg(all(test, not(loom)))]
#[path = "worker_flush_barrier_tests.rs"]
mod worker_flush_barrier_tests;
