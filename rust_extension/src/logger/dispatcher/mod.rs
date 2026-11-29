//! Background dispatch of queued log records.
//!
//! One logger used to mean one worker thread, so a process holding a logger per
//! component held a thread per component. Threads are the expensive half of
//! that: each carries a stack, a kernel scheduling object and a slot against
//! the process's thread limit, and a process that registers loggers from
//! caller-supplied names runs out of them long before it runs out of memory.
//!
//! A dispatcher owns a small, fixed pool of *shards* instead, and every logger
//! is assigned one. Threads spent on logging are then a function of the
//! machine, not of how many loggers exist, and the pool is shared by every
//! logger in the process.
//!
//! What the pool must not change:
//!
//! - **Per-logger FIFO order.** Every record a logger dispatches goes to that
//!   logger's shard, and a shard runs its queue in order, so one logger's
//!   records are handled in the order they were logged. Two loggers sharing a
//!   shard have no order relative to each other, which was never promised.
//! - **Flush before returning.** A flush acknowledges through the same queue,
//!   so an acknowledgement means everything queued ahead of it was handled.
//! - **Draining on drop.** A logger's `Drop` waits for its shard to drain what
//!   is already queued, so no record is lost on the way out.
//! - **Isolation from a panicking handler.** A shard catches a panic, reports
//!   it and continues, so one logger's handler cannot silence the loggers
//!   sharing the shard.
//!
//! Nothing here blocks the logging call: a full shard returns the record to be
//! counted as dropped, exactly as a full per-logger queue did, so a slow
//! handler degrades the loggers on its shard rather than the process.
//!
//! Each process gets one pool, started on first use and deliberately never torn
//! down: a process that has finished with the loggers it created will make
//! more, and reclaiming a handful of idle threads would buy nothing. A child
//! detects that the inherited pool belongs to its parent and replaces it
//! before assigning a shard to a newly created logger.
//! Starting it can fail, because a process at its thread limit cannot have
//! them; that failure is returned to the caller rather than panicking, and a
//! later logger retries.

#[cfg(not(loom))]
mod pool_start;
mod shard;
#[cfg(not(loom))]
mod shards;

use pyo3::{PyErr, exceptions::PyRuntimeError};

#[cfg(all(test, not(loom)))]
#[path = "../dispatcher_tests.rs"]
mod dispatcher_tests;

#[cfg(all(test, not(loom)))]
mod shards_property_tests;

#[cfg(not(loom))]
use super::flush_clock::FlushDeadline;
pub(crate) use shard::{AdmissionRefusal, LoggerBudget, Shard};
// Gated with the module it draws from: `mod shards` is `not(loom)`, so an
// ungated import is an unresolved path in the Loom build, which CI lints with
// `-D warnings`.
#[cfg(not(loom))]
use crate::sync::RwLock;
#[cfg(not(loom))]
use shards::Shards;
#[cfg(not(loom))]
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

/// Threads a dispatcher starts when the machine reports no useful limit.
///
/// Four shards are enough that one logger with a slow handler does not hold up
/// every other logger in the process, and few enough that the threads are not
/// themselves the problem.
#[cfg(not(loom))]
const DEFAULT_SHARD_COUNT: usize = 4;

/// Shallowest pool a machine's available parallelism may produce.
#[cfg(not(loom))]
const MIN_SHARD_COUNT: usize = 1;

/// Records one shard will hold in flight per point of shard count.
///
/// The depth is multiplied by the shard count, so the pool holds as much queued
/// work in total as the per-logger queues it replaced.
///
/// It doubles as one logger's in-flight allowance on a shard, which is the
/// bound that makes sharing safe: the shard-wide pool alone bounds what the
/// shard holds, not what one logger takes from it, so a single logger whose
/// handler never returns could otherwise consume every permit. Both uses are
/// this constant so the total the pool holds and the share one logger may take
/// are stated in one place.
pub(crate) const RECORDS_PER_LOGGER: usize = 1024;

/// The depth a Loom model's shard is built with.
///
/// A real shard's depth is [`RECORDS_PER_LOGGER`], and filling its permit pool
/// costs one channel send per slot. Under Loom every send is a scheduling
/// point, so a 1024-deep pool spends the whole branch budget before the model
/// has exercised any behaviour — the topology models then fail with "exceeded
/// maximum number of branches" rather than on a property.
///
/// The models assert which handlers a record reaches and how often, and that
/// needs three records in flight at most. Eight is comfortably above that and
/// small enough that the branch space stays explorable.
#[cfg(loom)]
pub(crate) const LOOM_RECORDS_PER_LOGGER: usize = 8;

/// A running pool of dispatch shards.
///
/// Absent under `--cfg loom`, where a model owns its one shard instead; see
/// [`POOL`]. Gated rather than left unused so a Loom build, which CI lints with
/// `-D warnings`, does not fail on dead code it structurally cannot reach.
#[cfg(not(loom))]
pub(crate) struct Dispatcher {
    /// Process whose workers consume this dispatcher's queues.
    process_id: u32,
    /// Shards that share the process-wide dispatch workload.
    ///
    /// Held as [`Shards`] rather than a plain vector so the "at least one
    /// shard" invariant is part of the type and assignment cannot fail.
    shards: Shards,
    /// Index used to assign new loggers to shards in round-robin order.
    next_shard: AtomicUsize,
}

/// The current process's pool, started on first use.
///
/// Deliberately not built under `--cfg loom`: `loom::model` runs its closure
/// repeatedly in one process, so a pool started in one iteration would still
/// be running its workers, blocked on channels, in the next. Under Loom each
/// model builds and ends its own dispatcher instead. Publication instead of
/// assignment is what keeps published pools alive: logger instances can
/// retain references to a parent's shard across a fork, so replacing the slot
/// in a child must leave those inherited references valid until the child
/// exits. A leaked pool is therefore never reclaimed; a pool replaces its
/// predecessor rather than freeing it.
///
/// The lock is held for one reference copy on the lookup path and one store on
/// the publication path, never across a worker start, which is why the
/// reservation that serialises startup stays lock-free: a fork can copy a lock
/// held by a vanished thread, and a reservation held for the length of a
/// worker start would be the dangerous one. The window here is a handful of
/// instructions, matching the atomic load it replaces.
#[cfg(not(loom))]
static POOL: RwLock<Option<&'static Dispatcher>> = RwLock::new(None);

/// Process ID holding the lock-free pool-start reservation, or zero when free.
///
/// A child that inherits its parent's reservation can replace it because the
/// owner PID differs; no mutex left locked by a vanished thread can strand it.
#[cfg(not(loom))]
static POOL_STARTING_PROCESS: AtomicU32 = AtomicU32::new(0);

/// Why the dispatch pool could not be started.
///
/// Returned by the logger constructors rather than panicking: a process at its
/// thread limit cannot have a pool, and that is a resource refusal the caller
/// can report, retry later, or run without — not a logic error.
#[derive(Debug)]
pub struct DispatcherError {
    /// How many shards were started before the refusal.
    started: usize,
    /// How many shards the pool was trying to start.
    total: usize,
    /// The operating system's refusal to start the next thread.
    source: std::io::Error,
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
    pub(super) const fn new(started: usize, total: usize, source: std::io::Error) -> Self {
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
    const fn invalid_pool(source: std::io::Error) -> Self {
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

#[cfg(not(loom))]
impl Dispatcher {
    /// Return the published pool if it belongs to `process_id`.
    ///
    /// The recorded PID makes the lookup process-sensitive because a child
    /// inherits the parent's static but not its workers. The published
    /// reference stays valid after a child replaces the slot, so callers can
    /// safely inspect the owner PID of a pool they cannot use.
    #[cfg(not(loom))]
    fn pool_for_process(process_id: u32) -> Option<&'static Self> {
        // Copy the `'static` reference out before releasing the guard: the
        // pool it names is leaked for process lifetime, so the reference
        // cannot be invalidated once the lock is free.
        let current = *POOL.read();
        current.filter(|dispatcher| dispatcher.process_id == process_id)
    }

    /// Return the process-wide pool, starting it if it is not running.
    ///
    /// # Errors
    ///
    /// Returns [`DispatcherError`] when the pool is not running and the system
    /// refuses to start its threads. The failure is not recorded, so a later
    /// caller retries — a process that has closed loggers may well be able to
    /// start the threads it could not start before.
    ///
    /// # Examples
    ///
    /// ```ignore
    /// let dispatcher = Dispatcher::shared()?;
    /// let shard = dispatcher.assign_shard();
    /// ```
    #[cfg(not(loom))]
    pub(crate) fn shared() -> Result<&'static Self, DispatcherError> {
        let process_id = std::process::id();
        loop {
            if let Some(dispatcher) = Self::pool_for_process(process_id) {
                return Ok(dispatcher);
            }

            Self::start_or_wait(process_id)?;
        }
    }

    /// Resolve the process pool without waiting past a caller's deadline.
    #[cfg(not(loom))]
    pub(crate) fn shared_until(
        deadline: &FlushDeadline,
    ) -> Result<Option<&'static Self>, DispatcherError> {
        let process_id = std::process::id();
        loop {
            if deadline.is_late() {
                return Ok(None);
            }
            if let Some(dispatcher) = Self::pool_for_process(process_id) {
                return Ok((!deadline.is_late()).then_some(dispatcher));
            }

            Self::start_or_wait_until(process_id, deadline)?;
        }
    }

    /// Assign a shard to a newly created logger.
    ///
    /// Round robin over a fixed pool spreads loggers evenly without a lock and
    /// without consulting the machine again. The access is total: [`Shards`]
    /// always holds at least one shard, and its slot lookup falls back to the
    /// first one if the counter ever names an empty slot, so assignment has no
    /// failure or panic path even after the counter wraps.
    pub(crate) fn assign_shard(&self) -> &Shard {
        let index = self.next_shard.fetch_add(1, Ordering::Relaxed);
        // `checked_rem` states the wrap-around explicitly; it returns `None`
        // only for a zero divisor, which [`Shards`] cannot have. The slot
        // lookup's own fallback covers that impossible case.
        let slot = index.checked_rem(self.shards.len()).unwrap_or(0);
        self.shards.get(slot)
    }

    /// Start one shard per thread the machine can usefully run.
    fn start() -> Result<Self, DispatcherError> {
        Self::start_with(std::process::id(), shard_count(), Shard::start)
    }

    /// Start a fixed shard count through an injectable worker-start seam.
    ///
    /// Production supplies [`Shard::start`]. Tests can refuse a chosen start
    /// deterministically without exhausting the process's thread resources.
    ///
    /// # Errors
    ///
    /// Returns [`DispatcherError`] when a worker cannot be started, and when
    /// `count` asks for no shards at all: a pool without a shard could not
    /// assign one, so the request is refused here rather than left to fail at
    /// the first logger.
    fn start_with(
        process_id: u32,
        count: usize,
        mut start_shard: impl FnMut(usize, usize) -> Result<Shard, std::io::Error>,
    ) -> Result<Self, DispatcherError> {
        let mut started = Vec::with_capacity(count);
        for index in 0..count {
            let shard = start_shard(index, RECORDS_PER_LOGGER * count)
                .map_err(|source| DispatcherError::new(index, count, source))?;
            started.push(shard);
        }
        Ok(Self {
            process_id,
            shards: Shards::from_started(started)?,
            next_shard: AtomicUsize::new(0),
        })
    }
}

/// Number of shards to start, given the machine's available parallelism.
///
/// Pure and separate from the spawn so the clamp can be asserted without
/// starting threads, which is what keeps the pool's threads a function of the
/// machine rather than of how many loggers exist.
#[cfg(not(loom))]
pub(crate) fn shards_for(available_parallelism: Option<usize>) -> usize {
    available_parallelism
        .unwrap_or(DEFAULT_SHARD_COUNT)
        .clamp(MIN_SHARD_COUNT, DEFAULT_SHARD_COUNT)
}

/// Number of shards this process should run.
#[cfg(not(loom))]
pub(crate) fn shard_count() -> usize {
    shards_for(
        std::thread::available_parallelism()
            .ok()
            .map(std::num::NonZeroUsize::get),
    )
}

/// Return the number of workers actually started by the process-wide pool.
#[cfg(all(
    test,
    not(loom),
    any(feature = "log-compat", feature = "tracing-compat")
))]
pub(crate) fn worker_count_for_test() -> usize {
    Dispatcher::pool_for_process(std::process::id()).map_or(0, |dispatcher| dispatcher.shards.len())
}

/// Start the process-wide pool from a test-controlled shard count.
#[cfg(all(test, not(loom)))]
pub(crate) use test_support::shared_with_shards_for_test;

#[cfg(all(test, not(loom)))]
mod test_support {
    //! Test-only entry points into the process-wide pool.
    //!
    //! Built only outside Loom: the whole point is to construct a [`Dispatcher`]
    //! at a chosen shard count, and a Loom model has no pool to construct.

    use super::{Dispatcher, DispatcherError, Shard, Shards};

    /// A pool a test has started itself, with a shard count it chose.
    ///
    /// Returned rather than installed as the process-wide pool: the tests that
    /// want a specific shard count are asserting the pool's own behaviour, and
    /// installing it would make every other test in the binary share it.
    ///
    /// # Errors
    ///
    /// Returns [`DispatcherError`] when a worker cannot be started, and when
    /// `count` asks for no shards: a pool must own at least one.
    pub(crate) fn shared_with_shards_for_test(count: usize) -> Result<Dispatcher, DispatcherError> {
        let mut started = Vec::with_capacity(count);
        for index in 0..count {
            let shard = Shard::start(index, super::RECORDS_PER_LOGGER * count)
                .map_err(|source| DispatcherError::new(index, count, source))?;
            started.push(shard);
        }
        Ok(Dispatcher {
            process_id: std::process::id(),
            shards: Shards::from_started(started)?,
            next_shard: std::sync::atomic::AtomicUsize::new(0),
        })
    }
}
