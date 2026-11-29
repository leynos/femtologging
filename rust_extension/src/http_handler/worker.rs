//! Worker thread driving HTTP I/O.
//!
//! The worker maintains a ureq Agent for connection pooling and handles
//! retries with exponential backoff for transient failures.
//!
//! Shutdown is carried on a [`ShutdownSignal`] rather than on the command
//! channel, because the command channel is where the backlog lives. A worker
//! that could only hear a shutdown by reading its queue would have to finish
//! the record in hand first, and against a collector that answers 429 forever
//! "the record in hand" is the rest of the process's life.
//!
//! The queue in front of this worker, and the classification of what comes
//! back, live in `queue.rs` and `response.rs`. What is left here is the part
//! that owns the clock: how long an attempt may run, and how long the loop
//! around it may go on.
//!
//! The whole thread runs inside `transport_origin::enter_http_transport()`.
//! `ureq` reports its progress through the `log` and `tracing` facades, and
//! those diagnostics are ordinary records to a process-wide bridge. The
//! marker lets every HTTP handler recognise and drop a record produced by
//! transport work, so a delivery cannot manufacture its own next delivery.
//! Crate-target warnings remain excluded by the bridges' own-target checks;
//! the marker covers the dependencies those targets do not name. A bridge
//! suspends the scope before running user code, so a formatter, filter, or
//! handler callback reached during dispatch emits an ordinary record instead
//! of inheriting the marker.

use std::{
    io,
    sync::Arc,
    time::{Duration, Instant},
};

use crossbeam_channel::{Receiver, Sender, TryRecvError, bounded};
use log::warn;
use ureq::Agent;

use crate::{
    handler::report_drops_then_acknowledge,
    log_record::FemtoLogRecord,
    rate_limited_warner::RateLimitedWarner,
    shutdown_ack::acknowledge_shutdowns,
    shutdown_signal::{ShutdownSignal, WaitOutcome},
    socket_handler::backoff::BackoffState,
};

use super::{
    config::{HTTPHandlerConfig, SerializationFormat},
    queue::{
        HTTPCommand, discard_rest, flush_drops, flush_drops_naming_cause, warn_cumulative_drops,
        warn_discarded, warn_drops_naming_cause,
    },
    response::ResponseClass,
    serialize::{serialize_json, serialize_url_encoded},
    transport::{build_agent, execute},
    transport_origin::enter_http_transport,
};

/// Spawns a background worker thread to process HTTP commands.
///
/// The worker maintains a connection pool via `ureq::Agent` and handles
/// retries with exponential backoff for transient failures (5xx, 429).
///
/// # Arguments
///
/// * `config` - Configuration for the HTTP handler including URL, auth, timeouts, etc.
/// * `signal` - Shutdown state the handler moves on and the worker watches.
///   Shared rather than moved, so a close that gives up on the worker can
///   still tell it to stop.
///
/// # Returns
///
/// A tuple containing:
/// * A sender for submitting [`HTTPCommand`]s to the worker
/// * A join handle for the spawned thread
pub fn spawn_worker(
    config: HTTPHandlerConfig,
    signal: Arc<ShutdownSignal>,
) -> (Sender<HTTPCommand>, std::thread::JoinHandle<()>) {
    let (tx, rx) = bounded(config.capacity);
    let handle = std::thread::spawn(move || {
        // Covers the worker, agent construction, requests, retries, the drain
        // and destruction: every diagnostic this thread emits while delivering
        // is a transport diagnostic. Detached workers keep the marker too,
        // because the scope lives as long as the closure.
        let _transport_scope = enter_http_transport();
        worker_loop(rx, config, signal);
    });
    (tx, handle)
}

/// Run the worker loop; the spawned thread supplies the receiver and signal.
fn worker_loop(rx: Receiver<HTTPCommand>, config: HTTPHandlerConfig, signal: Arc<ShutdownSignal>) {
    Worker::new(config, signal).run(rx);
}

/// The transport and the time budget for one attempt.
///
/// The two are decided together so the deadline the transport enforces is the
/// one the agent was built for; reading the shutdown budget twice could hand a
/// chain a budget the agent never bounded.
struct Attempt {
    /// Agent the attempt is sent with, pooled outside a drain.
    agent: Agent,
    /// Deadline for the whole attempt, redirects included.
    budget: Duration,
}

/// Owns HTTP request state and retry policy for one worker thread.
struct Worker {
    /// Request settings used to encode and send each record.
    config: HTTPHandlerConfig,
    /// Reusable agent for ordinary requests outside shutdown draining.
    agent: Agent,
    /// Retry delays accumulated across transient request failures.
    backoff: BackoffState,
    /// Counts records lost to request failures and limits warning frequency.
    warner: RateLimitedWarner,
    /// Lets requests and backoff waits observe the handler's shutdown budget.
    signal: Arc<ShutdownSignal>,
}

impl Worker {
    /// Create a worker; it starts with the configured HTTP timeouts.
    fn new(config: HTTPHandlerConfig, signal: Arc<ShutdownSignal>) -> Self {
        let agent = build_agent(config.connect_timeout, config.write_timeout);
        let backoff = BackoffState::new(config.backoff.clone());
        let warner = RateLimitedWarner::new(config.warn_interval);
        Self {
            config,
            agent,
            backoff,
            warner,
            signal,
        }
    }

    /// Send one record; invalid input is counted as dropped without a request.
    fn handle_record_command(&mut self, record: &FemtoLogRecord) {
        let payload = match self.serialize_record(record) {
            Ok(p) => p,
            Err(err) => {
                warn!("FemtoHTTPHandler serialization error: {err}");
                self.warn_serialization_drops();
                return;
            }
        };
        self.send_request(&payload);
    }

    /// Encode the record in the configured format, optionally limiting its fields.
    fn serialize_record(&self, record: &FemtoLogRecord) -> io::Result<String> {
        let fields = self.config.record_fields.as_deref();
        match self.config.format {
            SerializationFormat::UrlEncoded => serialize_url_encoded(record, fields),
            SerializationFormat::Json => serialize_json(record, fields),
        }
    }

    /// Send with retries while running; a retryable response waits through backoff.
    fn send_request(&mut self, payload: &str) {
        loop {
            if self.signal.is_aborted() {
                self.warn_shutdown_drops();
                return;
            }
            let Some(attempt) = self.agent_for_attempt() else {
                self.warn_shutdown_drops();
                return;
            };
            let now = Instant::now();
            let result = self.execute_request(payload, &attempt);
            match result {
                Ok(ResponseClass::Success) => {
                    self.backoff.record_success(now);
                    return;
                }
                Ok(ResponseClass::Retryable) => {
                    match self.should_retry("server returned retryable status", now) {
                        true => continue,
                        false => return,
                    }
                }
                Ok(ResponseClass::Permanent) => {
                    warn!("FemtoHTTPHandler received permanent error (4xx), dropping record");
                    self.warn_permanent_drops();
                    return;
                }
                Err(err) => match self.should_retry(err, now) {
                    true => continue,
                    false => return,
                },
            }
        }
    }

    /// The agent and budget for the next attempt, or `None` if there is no time
    /// left to send one.
    ///
    /// While the signal is running this is the pooled agent and the configured
    /// write timeout, so ordinary traffic keeps its connection reuse. Once a
    /// drain begins, a fresh agent is built around the remaining budget
    /// instead, so no attempt can outlive the deadline the handler is waiting
    /// on. ureq 3 checks its global timeout in every phase, connection
    /// establishment included, so passing the budget as the global timeout
    /// bounds the connect as well as everything after it. The same budget is
    /// handed to the chain, so a redirect cannot restart it either.
    fn agent_for_attempt(&self) -> Option<Attempt> {
        if !self.signal.is_shutting_down() {
            return Some(Attempt {
                agent: self.agent.clone(),
                budget: self.config.write_timeout,
            });
        }
        let budget = self.signal.remaining()?;
        Some(Attempt {
            agent: build_agent(self.config.connect_timeout, budget),
            budget,
        })
    }

    /// Execute one request; HTTP 503 is classified as retryable.
    ///
    /// A transport failure is reported as an application-owned classification
    /// rather than `ureq`'s formatted error text: that text can repeat the
    /// failed URI with its userinfo and query values, so it is never logged.
    fn execute_request(
        &self,
        payload: &str,
        attempt: &Attempt,
    ) -> Result<ResponseClass, &'static str> {
        execute(&self.config, &attempt.agent, payload, attempt.budget)
    }

    /// Logs a retryable failure, then says whether this record gets another
    /// attempt.
    ///
    /// A record is only retried while the signal is running. Any shutdown at
    /// all ends the retries for the record in hand, because the alternative is
    /// to hold the handler's acknowledgement until a backoff deadline the
    /// caller never asked for: a record that cannot be delivered inside the
    /// flush budget is a record the queue is about to discard anyway.
    ///
    /// The backoff sleep is the signal's, not `thread::sleep`'s, so a close
    /// that lands mid-delay is observed now rather than after it.
    ///
    /// `err` is always application-owned static text: a transport
    /// classification, or the fixed retryable-status message. It is never a
    /// dependency's formatted error, which can carry the configured URL's
    /// userinfo, its query values, or a rejected header's value.
    fn should_retry(&mut self, err: &'static str, now: Instant) -> bool {
        warn!("FemtoHTTPHandler request failed: {err}");
        if self.signal.is_shutting_down() {
            self.warn_shutdown_drops();
            return false;
        }
        let Some(delay) = self.backoff.next_sleep(now) else {
            warn_drops_naming_cause(&self.warner, "retry deadline exhaustion");
            return false;
        };
        match self.signal.wait(delay) {
            WaitOutcome::Elapsed => true,
            WaitOutcome::ShutdownRequested | WaitOutcome::Aborted => {
                self.warn_shutdown_drops();
                false
            }
        }
    }

    /// Count a serialization drop; invalid input increments the drop count.
    fn warn_serialization_drops(&self) {
        warn_drops_naming_cause(&self.warner, "serialization failure");
    }

    /// Count a permanent failure; a non-retryable 4xx increments the drop count.
    fn warn_permanent_drops(&self) {
        warn_drops_naming_cause(&self.warner, "permanent error");
    }

    /// Count an abandoned retry; close increments the shutdown drop count.
    fn warn_shutdown_drops(&self) {
        self.warner.record_drop();
        flush_drops_naming_cause(&self.warner, "abandoned retry during shutdown");
    }

    /// Handles a flush command by immediately acknowledging completion.
    ///
    /// Unlike file or socket handlers, HTTP has no persistent connection or
    /// internal buffer to flush. Each request is sent synchronously in
    /// `send_request`, so there is no buffered data awaiting transmission.
    ///
    /// **Important**: This does not wait for in-flight retry attempts. If a
    /// record is currently in a backoff/retry loop, `flush()` returns
    /// immediately without blocking until those retries complete. Callers
    /// should not rely on `flush()` to guarantee delivery of records that
    /// encountered transient failures.
    ///
    /// The drop count the handler moved here is reported before the
    /// acknowledgement is sent, so a caller that observes the flush succeed
    /// cannot do so before the report it carried has been emitted. The
    /// worker's own suppressed count is reported first, for the same reason:
    /// it is a drop the handler-side warner never saw, so a normal flush is
    /// the only report it will get while the interval holds it back.
    fn handle_flush_command(&mut self, ack: &Sender<()>, pending_drops: Option<u64>) {
        flush_drops(&self.warner);
        report_drops_then_acknowledge(
            pending_drops,
            |count| warn_cumulative_drops(count, None),
            || {
                // Ignore send error: if the receiver has dropped, there's nothing to do.
                let _ = ack.send(());
            },
        );
    }

    /// Attempt each queued command once, then acknowledge the shutdown.
    ///
    /// One attempt per record, with no retries: `should_retry` declines once
    /// the signal is shutting down, so a record here costs at most the single
    /// request the budget allows. Nothing is attempted at all once the
    /// deadline has passed, and the rest of the queue is discarded rather than
    /// sent, because a queue that outlasts its deadline is a queue nobody is
    /// still waiting for.
    fn drain_pending(&mut self, rx: &Receiver<HTTPCommand>, shutdown_ack: Option<Sender<()>>) {
        let (discarded, shutdown_acks) = self.discard_queued_commands(rx);
        warn_discarded(discarded);
        flush_drops(&self.warner);
        // Keep every shutdown acknowledgement behind the last request and
        // cleanup. The final send is the worker's final action.
        acknowledge_shutdowns(shutdown_acks, shutdown_ack);
    }

    /// Attempt each queued command once, stopping at abort or on an empty queue.
    fn discard_queued_commands(&mut self, rx: &Receiver<HTTPCommand>) -> (u64, Vec<Sender<()>>) {
        let mut discarded = 0_u64;
        let mut shutdown_acks = Vec::new();
        while !self.signal.is_aborted() {
            match rx.try_recv() {
                Ok(command) => self.apply_drained_command(command, &mut shutdown_acks),
                Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => {
                    return (discarded, shutdown_acks);
                }
            }
        }
        discarded += discard_rest(rx, &mut shutdown_acks);
        (discarded, shutdown_acks)
    }

    /// Apply one command that was still queued when the shutdown started.
    fn apply_drained_command(&mut self, command: HTTPCommand, shutdown_acks: &mut Vec<Sender<()>>) {
        match command {
            HTTPCommand::Record(record) => self.handle_record_command(&record),
            HTTPCommand::Flush(ack, pending_drops) => {
                self.handle_flush_command(&ack, pending_drops);
            }
            HTTPCommand::Shutdown(ack) => shutdown_acks.push(ack),
        }
    }

    /// Consume commands; shutdown starts draining before its acknowledgement.
    #[expect(
        clippy::needless_pass_by_value,
        reason = "the worker thread owns the command receiver for its whole lifetime"
    )]
    fn run(mut self, rx: Receiver<HTTPCommand>) {
        loop {
            // Checked before the blocking receive as well as on the command,
            // because the shutdown is carried on the signal and the command
            // channel is only the second way the worker hears about it. A
            // handler that could not queue its shutdown command has still
            // raised the signal, and the worker must stop for that alone
            // rather than wait for a command that may never arrive.
            if self.signal.is_shutting_down() {
                self.drain_pending(&rx, None);
                return;
            }
            match rx.recv() {
                Ok(HTTPCommand::Record(record)) => self.handle_record_command(&record),
                Ok(HTTPCommand::Flush(ack, pending_drops)) => {
                    self.handle_flush_command(&ack, pending_drops);
                }
                Ok(HTTPCommand::Shutdown(ack)) => {
                    self.drain_pending(&rx, Some(ack));
                    return;
                }
                Err(_) => {
                    self.drain_pending(&rx, None);
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "worker_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "worker_classification_tests.rs"]
mod classification_tests;
