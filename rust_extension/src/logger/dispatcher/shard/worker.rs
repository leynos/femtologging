//! The loop that drains one shard's queue.
//!
//! A panicking handler must not stop the shard, so a panic is caught per
//! handler and the loop continues: one logger's misbehaving handler neither
//! silences the loggers sharing the shard nor deprives its own record's other
//! handlers. The catch around the whole job is a backstop for a panic outside a
//! handler call — a failure in the shard's own bookkeeping — so the worker
//! survives that too rather than ending the shard for every logger on it.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use log::warn;

use super::Job;
use super::budget::Permit;
use crate::handler::FemtoHandlerTrait;
use crate::logger::QueuedRecord;
use crate::logger::flush::flush_handler_snapshot_until;
use crate::logger::flush_clock::FlushDeadline;
use crate::logger::flush_diagnostics::FlushFailureStage;
#[cfg(feature = "tracing-compat")]
use crate::logger::flush_diagnostics::trace_flush_worker_result;
use crate::sync::{Receiver, RecvTimeoutError};

/// Drain a shard's queue, handling each job.
///
/// The receive blocks until a job arrives or the queue is gone. A bounded
/// wait would add a timeout arm that means nothing — a quiet queue is not a
/// stopped shard — and treating that arm as shutdown retires every worker the
/// first time the process logs nothing for the bound, leaving the next flush
/// to wait on a barrier nobody is left to answer. Blocking leaves only one way
/// out, so that mistake cannot be written here.
pub(super) fn run_worker(jobs: &Receiver<Job>) {
    // `recv` fails only once the queue is empty *and* every sender is gone:
    // crossbeam wakes a blocked receiver when the last sender drops, so the
    // end of the shard is still noticed without a tick to poll for it.
    while let Ok(job) = jobs.recv() {
        #[cfg(loom)]
        if matches!(job, Job::Stop) {
            break;
        }
        if catch_unwind(AssertUnwindSafe(|| handle_job(job))).is_err() {
            warn!("FemtoLogger: dispatch worker recovered from a panic while handling a job");
        }
    }
}
/// Perform one job.
fn handle_job(job: Job) {
    match job {
        Job::Record { queued, permit } => handle_record_job(queued, permit),
        Job::Barrier { ack } => {
            // A failed acknowledgement means the waiter has already given up:
            // a full channel cannot happen for a one-shot ack, and a closed
            // one is the flush that queued it having timed out. There is
            // nobody left to tell, so the outcome is recorded and dropped.
            if ack.try_send(()).is_err() {
                log::trace!("FemtoLogger: barrier waiter left before the acknowledgement");
            }
        }
        Job::Flush {
            handlers,
            deadline,
            start,
            ack,
            enqueued_at,
        } => {
            let job = FlushJob {
                handlers,
                deadline,
                start,
                ack,
                enqueued_at,
            };
            // Install the caller's dispatcher for this job: a thread-local
            // subscriber exists only on the thread that created the barrier,
            // so without this the worker's events would go to the global
            // subscriber or be dropped. The guard restores the worker's own
            // dispatcher when the job finishes, so one caller's subscriber
            // cannot leak into the next flush on this shard.
            #[cfg(feature = "tracing-compat")]
            let dispatcher = job.deadline.dispatcher().clone();
            #[cfg(feature = "tracing-compat")]
            tracing::dispatcher::with_default(&dispatcher, move || handle_flush_job(job));
            #[cfg(not(feature = "tracing-compat"))]
            handle_flush_job(job);
        }
        // The loop consumes a stop job before dispatching it, so this arm only
        // keeps the match exhaustive. Doing nothing is safe if it is ever
        // reached: the worker simply finishes without a panic.
        #[cfg(loom)]
        Job::Stop => {}
    }
}

/// One queued flush marker, as the worker receives it.
///
/// The channels and the admission time travel together out of the queue, so
/// the handler takes the arriving job rather than repeating the marker's five
/// fields in its own parameter list.
struct FlushJob {
    /// Receives the handler snapshot after the marker is admitted.
    handlers: Receiver<Vec<Arc<dyn FemtoHandlerTrait>>>,
    /// Deadline shared by queue insertion, acknowledgement, and callbacks.
    deadline: FlushDeadline,
    /// Gate opened after the logger registry lock has been released.
    start: Receiver<()>,
    /// Reports handler success or its first unconfirmed deadline stage.
    ack: crate::sync::Sender<Result<(), FlushFailureStage>>,
    /// Time admission began, so the reported queue wait covers both waiting
    /// for room in the bounded queue and time spent behind it.
    enqueued_at: std::time::Instant,
}

/// Receive the start signal and snapshot using the same remaining budget.
fn handle_flush_job(job: FlushJob) {
    let FlushJob {
        handlers,
        deadline,
        start,
        ack,
        enqueued_at,
    } = job;
    // Without the tracing feature the admission time has no reader.
    #[cfg(not(feature = "tracing-compat"))]
    let _ = enqueued_at;
    // Enter the caller's span for the whole drain: the trace below, and any
    // handler instrumentation, then belong to the flush call that queued this
    // marker. The dispatcher is already installed by the caller.
    #[cfg(feature = "tracing-compat")]
    let _entered = deadline.span().enter();
    #[cfg(feature = "tracing-compat")]
    let started_at = deadline.now();
    let result = receive_flush_snapshot(&start, &handlers, &deadline)
        .and_then(|snapshot| flush_handler_snapshot_until(&snapshot, &deadline));
    #[cfg(feature = "tracing-compat")]
    trace_flush_worker_result(
        result,
        deadline.now().saturating_duration_since(started_at),
        started_at.saturating_duration_since(enqueued_at),
    );
    let _ = ack.try_send(result);
}

/// Receive the start signal and snapshot using the same remaining budget.
fn receive_flush_snapshot(
    start: &Receiver<()>,
    handlers: &Receiver<Vec<Arc<dyn FemtoHandlerTrait>>>,
    deadline: &FlushDeadline,
) -> Result<Vec<Arc<dyn FemtoHandlerTrait>>, FlushFailureStage> {
    let failure_stage = |error| match error {
        RecvTimeoutError::Timeout => FlushFailureStage::WorkerStartTimedOut,
        RecvTimeoutError::Disconnected => FlushFailureStage::WorkerStartDisconnected,
    };
    start
        .recv_timeout(deadline.remaining())
        .map_err(failure_stage)?;
    handlers
        .recv_timeout(deadline.remaining())
        .map_err(failure_stage)
}

/// Dispatch one record to its captured handlers, then release its permit.
fn handle_record_job(queued: Box<QueuedRecord>, permit: Permit) {
    let QueuedRecord {
        record,
        handlers,
        #[cfg(feature = "python")]
        context,
    } = *queued;
    // Caught per handler, not around the whole loop: a handler that panics is
    // one handler's bug, and the record is still the other handlers' to
    // receive. Catching only around the job would make the panicking handler's
    // neighbours lose a record they had every reason to expect.
    for handler in &handlers {
        #[cfg(feature = "tracing-compat")]
        let dispatch_started = std::time::Instant::now();
        #[cfg(feature = "tracing-compat")]
        let handler_kind = if handler.is_python_backed() {
            "python"
        } else {
            "native"
        };
        #[cfg(feature = "python")]
        let result = catch_unwind(AssertUnwindSafe(|| {
            handler.handle_with_context(record.clone(), context.as_ref())
        }));
        #[cfg(not(feature = "python"))]
        let result = catch_unwind(AssertUnwindSafe(|| handler.handle(record.clone())));
        #[cfg(feature = "tracing-compat")]
        let dispatch_outcome = match &result {
            Ok(Ok(())) => "success",
            Ok(Err(_)) => "failed",
            Err(_) => "panicked",
        };
        match result {
            Ok(Ok(())) => {}
            Ok(Err(error)) => warn!("FemtoLogger: handler reported an error: {error}"),
            Err(_) => warn!("FemtoLogger: dispatch worker recovered from a panicking handler"),
        }
        #[cfg(feature = "tracing-compat")]
        tracing::trace!(
            target: "femtologging::internal",
            operation = "worker_handler_dispatch",
            handler_kind,
            dispatch_outcome,
            elapsed_us = dispatch_started.elapsed().as_micros(),
        );
    }
    // Release the record's handler snapshot before publishing completion.
    //
    // The in-flight count is what a logger's drop consults before deciding it
    // has nothing of its own left to wait for, so zero has to mean more than
    // "every handle call returned": this job must no longer own a reference
    // that keeps a handler alive. Otherwise a logger dropped while the job ran
    // could release its attachments and let a caller drop its own handle
    // without that handle being the last owner, so the handler's destructor —
    // the flush and bounded worker wait a stream handler performs there — would
    // not have run when the caller reads the handler's output.
    //
    // Dropping the snapshot can run a handler destructor on this worker, so the
    // permit is held across it and a logger waiting on this record waits for
    // that destructor too. That wait stays bounded because every handler
    // destructor in this crate waits with a timeout.
    drop(handlers);
    // The permit counts this record as in flight until its handlers are done
    // with it and released. If a panic escapes a per-handler catch, unwinding
    // drops the locals — this snapshot included — before the permit parameter.
    drop(permit);
}
