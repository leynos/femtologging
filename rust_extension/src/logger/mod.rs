//! Core [`FemtoLogger`] implementation for filtering and asynchronous dispatch
//! through the process-wide shard pool, including rebinding after `fork`.
//!
//! A record enters through `log`, passes the `FemtoFilter` chain and each
//! `HandlerAttachment`'s producer-side filters, and is boxed for
//! `Shard::admit`. `producer`, `queue`, `worker` and `dispatcher` carry
//! dispatch; `flush`, `flush_clock` and `flush_diagnostics` the barrier;
//! `python_api` and `py_handler` the PyO3 surface. The re-exports here are the
//! crate-internal API: `QueuedRecord`, `DispatcherError` and `Shard`.

#[cfg(feature = "python")]
mod context_snapshot;
pub(crate) mod convenience_methods;
mod dispatcher;
mod flush;
mod flush_clock;
mod flush_diagnostics;
mod flush_diagnostics_api;
mod flush_measure;
mod flush_metrics;
mod flush_snapshot;
#[cfg(all(feature = "python", feature = "test-util"))]
pub(crate) mod flush_test;
#[cfg(all(feature = "python", feature = "test-util", not(loom)))]
pub(crate) mod fork_guard_test;
#[cfg(not(loom))]
mod pid_reservation;
pub(crate) mod producer;

mod py_handler;
mod python_api;
pub(crate) mod python_helpers;
mod queue;
#[cfg(feature = "python")]
mod runtime_mutation;
#[cfg(all(feature = "python", any(test, feature = "test-util")))]
mod test_identity;
mod worker;

use pyo3::prelude::*;
use std::sync::Arc;

use crate::filters::FemtoFilter;
use crate::handler::{FemtoHandlerTrait, HandlerError};
use crate::rate_limited_warner::RateLimitedWarner;
#[cfg(feature = "python")]
use context_snapshot::ContextSnapshotProvider;

#[cfg(all(test, not(loom)))]
use crate::log_record::FemtoLogRecord;
use crate::{formatter::SharedFormatter, level::FemtoLevel};
// The seam resolves to parking_lot, which avoids poisoning and matches the
// crate-wide locking strategy, outside `--cfg loom`.
use crate::sync::RwLock;
use flush_diagnostics::FlushDiagnostics;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};

pub use dispatcher::DispatcherError;
#[cfg(all(
    test,
    not(loom),
    any(feature = "log-compat", feature = "tracing-compat")
))]
pub(crate) use dispatcher::worker_count_for_test;
pub(crate) use dispatcher::{LoggerBudget, Shard};
// The convenience-function test is the only caller of the diagnostic wording;
// without the gate, `-D unused-imports` fails a build with tests compiled out.
#[cfg(test)]
pub(crate) use producer::context_drop_diagnostic;
// The `log` bridge is the only caller, so the re-export follows that feature
// or `-D unused-imports` fails a lane with the bridge compiled out.
#[cfg(feature = "log-compat")]
pub(crate) use flush::{process_flush_metrics, record_bridge_flush_failure};
// The bridge sweep names the storage type so a test can direct its failure
// count into counters it owns.
#[cfg(feature = "log-compat")]
pub(crate) use flush_metrics::FlushMetrics;

pub use py_handler::{PyHandler, validate_handler};
// The consuming unit tests are excluded under `--cfg loom`, so the re-export
// must be too or `-D unused-imports` fails the Loom Clippy lane.
#[cfg(all(feature = "python", test, not(loom)))]
pub(crate) use python_helpers::should_capture_exc_info;
pub use queue::QueuedRecord;
pub(crate) use queue::{HandlerAttachment, HandlerRecordSnapshot};
#[cfg(feature = "python")]
pub(crate) use runtime_mutation::DetachedOwners;

/// Threshold applied to loggers when the manager creates them.
pub(crate) const DEFAULT_LOGGER_LEVEL: FemtoLevel = FemtoLevel::Info;

/// Maximum time one flush barrier receives for its Rust-side work, in milliseconds.
const LOGGER_FLUSH_TIMEOUT_MS: u64 = 2_000;

/// Basic logger used for early experimentation.
#[pyclass]
pub struct FemtoLogger {
    /// Identifier used to distinguish log messages from different loggers.
    name: String,
    /// Parent logger name for dotted hierarchy.
    #[pyo3(get)]
    parent: Option<String>,
    /// Formatter shared by records emitted through this logger.
    formatter: SharedFormatter,
    /// Atomically readable level threshold shared with the manager's level index.
    level: Arc<AtomicU8>,
    /// Whether accepted records are also sent to the parent logger.
    propagate: AtomicBool,
    /// Whether configuration has disabled this logger.
    ///
    /// Only the emitting logger checks this flag, so a disabled logger rejects
    /// its own records without changing how an *enabled* logger's ancestors
    /// dispatch. `disable_existing_loggers` relies on it to stop omitted
    /// loggers reaching ancestor handlers through propagation.
    disabled: AtomicBool,
    /// Lock-protected live handlers; each queued record owns the snapshot it captured.
    handlers: Arc<RwLock<Vec<HandlerAttachment>>>,
    /// Filters applied only to calls made through this logger before dispatch.
    filters: Arc<RwLock<Vec<Arc<dyn FemtoFilter>>>>,
    /// Number of records refused because the dispatch budget was exhausted.
    dropped_records: AtomicU64,
    /// Number of records dropped because Rust context payload validation failed.
    context_dropped_records: AtomicU64,
    /// Number of records refused because configuration disabled this logger.
    ///
    /// Counted before level filtering, filters, formatting and dispatch, so the
    /// value measures traffic aimed at a disabled logger rather than records
    /// that would have been rejected anyway.
    disabled_dropped_records: AtomicU64,
    /// Number of calls whose message conversion failed ordinarily.
    ///
    /// Each contained failure increments this once, including limit and
    /// recursive-conversion failures. It is independent of the queue-drop
    /// counters: a formatting failure still emits the fixed sentinel through
    /// the normal pipeline.
    message_format_errors: AtomicU64,
    /// Number of calls whose successful message was clipped by the output budget.
    ///
    /// A clipped message still reaches the pipeline, ending in the truncation
    /// marker. This counter records that clipping, not a failure.
    message_truncations: AtomicU64,
    /// Fixed-cardinality accounting for flush barrier outcomes and durations.
    flush_diagnostics: FlushDiagnostics,
    /// Rate limiter for warnings about refused dispatch records.
    drop_warner: RateLimitedWarner,
    /// Captures Python context for queued handlers when they need it.
    #[cfg(feature = "python")]
    context_snapshot_provider: Arc<dyn ContextSnapshotProvider>,
    /// Number of attempts that failed while capturing Python context.
    #[cfg(feature = "python")]
    context_capture_failures: AtomicU64,
    /// Rate limiter for warnings about failed context captures.
    #[cfg(feature = "python")]
    context_capture_warner: RateLimitedWarner,
    #[cfg(not(loom))]
    /// Inline process-specific shard state, refreshed after a fork.
    dispatch: worker::DispatchState,
    #[cfg(loom)]
    /// A Loom model's shard is owned by the logger and shut down on drop.
    shard: Arc<Shard>,
    /// In-flight allowance used by this logger in its Loom model.
    ///
    /// Ordinary builds keep the budget with the shard in [`DispatchState`],
    /// so the two can be replaced together after a fork.
    #[cfg(loom)]
    budget: Arc<LoggerBudget>,
    /// Test-only notification that the token-free flush method has started.
    #[cfg(all(feature = "python", feature = "test-util"))]
    flush_test_hooks: flush_test::FlushTestHooks,
}

impl FemtoLogger {
    /// Attach a handler.
    ///
    /// # Errors
    ///
    /// Returns [`crate::handler::HandlerError::MissingContextDispatch`] when a
    /// Python-backed handler lacks contextual dispatch support.
    pub fn add_handler(
        &self,
        handler: Arc<dyn FemtoHandlerTrait>,
    ) -> Result<(), crate::handler::HandlerError> {
        self.add_handler_attachment(HandlerAttachment::new(handler))
    }

    /// Validate contextual dispatch support before publishing a handler attachment.
    fn add_handler_attachment(&self, attachment: HandlerAttachment) -> Result<(), HandlerError> {
        #[cfg(feature = "python")]
        if attachment.handler.is_python_backed() && !attachment.handler.provides_context_dispatch()
        {
            return Err(HandlerError::MissingContextDispatch);
        }
        self.handlers.write().push(attachment);
        Ok(())
    }

    /// Attach a handler with filters evaluated on the producer thread.
    ///
    /// Only the producer tests use this helper, and those use real threads.
    /// The Loom models reach the same attachment through the public API, so
    /// the helper is not compiled into a Loom test build, where feature
    /// unification from the self dev-dependency would otherwise leave it dead.
    #[cfg(all(test, feature = "python", not(loom)))]
    pub(crate) fn add_handler_with_filters(
        &self,
        handler: Arc<dyn FemtoHandlerTrait>,
        filters: Vec<Arc<dyn FemtoFilter>>,
    ) -> Result<(), HandlerError> {
        self.add_handler_attachment(HandlerAttachment::with_filters(handler, filters))
    }

    /// Attach a filter to this logger.
    pub fn add_filter(&self, filter: Arc<dyn FemtoFilter>) {
        self.filters.write().push(filter);
    }

    /// Detach a handler previously added to this logger.
    pub fn remove_handler(&self, handler: &Arc<dyn FemtoHandlerTrait>) -> bool {
        // Destructors and finalizers must not run while a collection guard is
        // held: dropping the last owner of a Python handler can re-enter this
        // logger and try to acquire the same lock.
        let removed = {
            let mut handlers = self.handlers.write();
            handlers
                .iter()
                .position(|attachment| Arc::ptr_eq(&attachment.handler, handler))
                .map(|pos| handlers.remove(pos))
        };
        let is_removed = removed.is_some();
        drop(removed);
        is_removed
    }

    /// Remove all handlers from this logger.
    ///
    /// Note: This affects only records enqueued after the call. Any records
    /// already queued retain their captured handler set and will still be
    /// dispatched to those handlers.
    pub fn clear_handlers(&self) {
        // Take the collection under the guard and release it before the
        // attachments drop; a handler's finalizer may log back through this
        // logger and would otherwise deadlock on the write lock.
        let removed = {
            let mut handlers = self.handlers.write();
            std::mem::take(&mut *handlers)
        };
        drop(removed);
    }

    /// Detach a filter previously added to this logger, matching by identity.
    ///
    /// Removes the first matching attachment. Returns `true` if one was removed.
    pub fn remove_filter(&self, filter: &Arc<dyn FemtoFilter>) -> bool {
        // As with handlers, a filter may own the last reference to user code
        // whose finalizer re-enters this logger.
        let removed = {
            let mut filters = self.filters.write();
            filters
                .iter()
                .position(|candidate| Arc::ptr_eq(candidate, filter))
                .map(|pos| filters.remove(pos))
        };
        let is_removed = removed.is_some();
        drop(removed);
        is_removed
    }

    /// Remove all filters from this logger, so later records are not filtered by them.
    pub fn clear_filters(&self) {
        // See `clear_handlers`: release the guard before dropping filters.
        let removed = {
            let mut filters = self.filters.write();
            std::mem::take(&mut *filters)
        };
        drop(removed);
    }

    /// Return whether configuration has disabled this logger.
    ///
    /// Only the emitting logger checks this flag; [`Self::dispatch_to_handlers`]
    /// deliberately does not, so an *enabled* logger still reaches ancestor
    /// handlers after propagation.
    pub fn is_disabled(&self) -> bool {
        self.disabled.load(Ordering::SeqCst)
    }

    /// Set whether configuration disables this logger.
    ///
    /// Sequentially consistent, matching the propagation flag. Records already
    /// snapshotted by [`Self::send_to_local_handlers`] are not retracted, as
    /// with [`Self::clear_handlers`].
    #[cfg(feature = "python")]
    pub(crate) fn set_disabled(&self, flag: bool) {
        self.disabled.store(flag, Ordering::SeqCst);
    }

    /// Snapshot of the attached handlers, for assertions in tests.
    #[cfg(test)]
    pub fn handlers_for_test(&self) -> Vec<Arc<dyn FemtoHandlerTrait>> {
        self.handlers
            .read()
            .iter()
            .map(|attachment| attachment.handler.clone())
            .collect()
    }

    /// Capture handler addresses for Rust transaction tests.
    #[cfg(test)]
    pub(crate) fn handler_ptrs_for_test_native(&self) -> Vec<usize> {
        self.handlers
            .read()
            .iter()
            .map(|attachment| Arc::as_ptr(&attachment.handler) as *const () as usize)
            .collect()
    }

    /// Capture filter addresses for Rust transaction tests.
    #[cfg(test)]
    pub(crate) fn filter_ptrs_for_test_native(&self) -> Vec<usize> {
        self.filters
            .read()
            .iter()
            .map(|filter| Arc::as_ptr(filter) as *const () as usize)
            .collect()
    }
}

impl Drop for FemtoLogger {
    fn drop(&mut self) {
        // Report losses before the logger goes quiet for good: after this point
        // nothing is left to warn on the logger's behalf, so a suppressed
        // interval would take its final count with it.
        self.flush_drop_warners();
        // A model's shard is the logger's own, so the drop is what ends the
        // model thread and, by joining it, what guarantees the queued records
        // were handled.
        #[cfg(loom)]
        self.shard.shut_down();
        // A pool shard's worker is shared and stays, so the drop waits for what
        // *this* logger queued — and only then. Waiting unconditionally would
        // make every logger's drop wait on the whole shard's backlog, including
        // other loggers' work: dropping ten thousand loggers at once would pay
        // the barrier timeout ten thousand times over, each while holding the
        // registry lock that is dropping them. A logger with nothing in flight
        // has nothing of its own to drain.
        #[cfg(not(loom))]
        self.finish_dispatch_state();
    }
}

#[cfg(all(test, not(loom)))]
mod test_modules;
