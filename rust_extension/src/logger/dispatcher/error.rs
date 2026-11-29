//! Why the dispatch pool could not be started.
//!
//! The error lives apart from pool startup and dispatch so the module that
//! owns the pool stays within the repository's line limit. It is shared by
//! both `--cfg loom` arms: the Loom logger's own shard start reports the same
//! refusal as a pool start.

use pyo3::{PyErr, exceptions::PyRuntimeError};

/// Why the dispatch pool could not be started.
///
/// Returned by the logger constructors rather than panicking: a process at its
/// thread limit cannot have a pool, and that is a resource refusal the caller
/// can report, retry later, or run without — not a logic error.
#[derive(Debug)]
pub struct DispatcherError {
    /// How many shards were started before the refusal.
    pub(super) started: usize,
    /// How many shards the pool was trying to start.
    pub(super) total: usize,
    /// The operating system's refusal to start the next thread.
    pub(super) source: std::io::Error,
}

impl From<DispatcherError> for PyErr {
    /// Report a pool that could not start as a Python exception.
    ///
    /// A process that cannot start threads is out of a resource, so this maps
    /// to `RuntimeError`: the call was well-formed and the environment refused
    /// it. The message names how many shards were started, so an operator can
    /// tell a partly started pool from one that never began.
    fn from(error: DispatcherError) -> Self {
        PyRuntimeError::new_err(error.to_string())
    }
}

impl DispatcherError {
    /// Build an error for a pool that started `started` shards before failing.
    ///
    /// Pool start and the Loom logger's own shard start both report the same
    /// refusal this way, so the two paths present one error type to callers.
    /// `started` counts the shards already running: zero for the Loom arm,
    /// which has no pool to have started any.
    pub(in crate::logger) const fn new(
        started: usize,
        total: usize,
        source: std::io::Error,
    ) -> Self {
        Self {
            started,
            total,
            source,
        }
    }

    /// Build an error for a pool size the dispatcher cannot honour.
    ///
    /// A pool needs at least one shard, so a zero-shard request is refused
    /// before any worker is started. It is reported through this type so every
    /// way a pool can fail to exist has one error for callers to handle.
    #[cfg(not(loom))]
    pub(super) const fn invalid_pool(source: std::io::Error) -> Self {
        Self {
            started: 0,
            total: 0,
            source,
        }
    }
}

impl std::fmt::Display for DispatcherError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.total == 0 {
            // A refused pool size, not a partial start: no worker was ever
            // attempted, so the "started before" wording would misdescribe it.
            return write!(f, "could not start the log dispatch pool: {}", self.source);
        }
        write!(
            f,
            "could not start the log dispatch pool: {} of {} shards started before the system \
             refused another thread: {}",
            self.started, self.total, self.source,
        )
    }
}

impl std::error::Error for DispatcherError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.source)
    }
}
