//! Receive-side batching shared by the handler worker threads.
//!
//! Every logging worker blocks on one command, then keeps draining whatever is
//! already queued before doing any I/O. Grouping the ready commands lets a
//! worker submit several records with one write while, crucially, adding no
//! dwell time: the first command still arrives by blocking receive, and the
//! additional commands are taken only when they are already available.
//!
//! [`BatchConfig`] bounds how many commands one drain may collect, and
//! [`recv_batch`] performs the receive-and-drain. Both workers share this
//! module rather than each carrying a near-identical copy, so the ordering and
//! non-blocking guarantees have one implementation to reason about.
//!
//! The drain is deliberately not time-bounded. A timeout would trade latency
//! under light traffic for throughput under heavy traffic, whereas a drain
//! that stops at the first empty read keeps a quiet logger's first record on
//! the same path it always took.

use crate::sync::{Receiver, RecvError};

/// Number of commands one worker drains before dispatching them.
///
/// The default is deliberately modest: a batch larger than the OS can submit
/// in one vectored write is split later, and a smaller batch keeps the memory
/// a worker holds for one drain bounded without user configuration.
pub(crate) const DEFAULT_BATCH_CAPACITY: usize = 64;

/// Configuration for batch draining in a worker loop.
///
/// `capacity` is the maximum number of commands processed in one blocking
/// receive plus non-blocking drain cycle. The bound counts every command, so an
/// explicit flush consumes one slot exactly as a record does.
///
/// # Examples
///
/// ```ignore
/// use crate::handlers::batching::BatchConfig;
///
/// let config = BatchConfig::new(8).expect("a non-zero capacity is valid");
/// assert_eq!(config.capacity(), 8);
/// ```
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BatchConfig {
    /// Limits the number of commands handled in one receive-and-drain cycle.
    capacity: usize,
}

/// Reports why a worker batch could not be assembled.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BatchConfigError {
    /// The requested batch capacity was zero.
    ZeroCapacity,
}

impl BatchConfig {
    /// Create a batch configuration with a non-zero drain capacity.
    ///
    /// # Errors
    ///
    /// Returns [`BatchConfigError::ZeroCapacity`] when `capacity` is zero. A
    /// zero capacity cannot make progress: the blocking receive alone would
    /// exceed the batch it is asked to fill.
    ///
    /// # Examples
    ///
    /// ```ignore
    /// use crate::handlers::batching::{BatchConfig, BatchConfigError};
    ///
    /// assert_eq!(BatchConfig::new(0), Err(BatchConfigError::ZeroCapacity));
    /// assert!(BatchConfig::new(1).is_ok());
    /// ```
    pub const fn new(capacity: usize) -> Result<Self, BatchConfigError> {
        if capacity == 0 {
            return Err(BatchConfigError::ZeroCapacity);
        }
        Ok(Self { capacity })
    }

    /// Return the maximum number of commands drained in one batch.
    ///
    /// # Examples
    ///
    /// ```ignore
    /// use crate::handlers::batching::BatchConfig;
    ///
    /// assert_eq!(BatchConfig::default().capacity(), 64);
    /// ```
    pub const fn capacity(self) -> usize {
        self.capacity
    }
}

impl BatchConfig {
    /// The default drain capacity, available in constant position.
    ///
    /// `Default::default()` performs the same construction but cannot be called
    /// from a `const fn` or a constant initializer, which the worker
    /// configurations use.
    pub(crate) const DEFAULT: Self = Self {
        capacity: DEFAULT_BATCH_CAPACITY,
    };
}

impl Default for BatchConfig {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Reports why a batch could not be started.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum BatchStartError {
    /// The command channel closed before a first command arrived.
    Disconnected,
    /// A caller supplied an invalid zero drain capacity.
    ZeroCapacity,
}

/// Receive one command, then drain up to `capacity - 1` more without blocking.
///
/// The first receive blocks, so an idle worker still wakes for a lone record
/// with no added delay. Each subsequent command is taken only when it is
/// already queued: the drain stops at the first empty channel, at disconnection,
/// or when `config.capacity()` commands have been collected, whichever comes
/// first. Commands come back in channel order.
///
/// # Errors
///
/// Returns [`BatchStartError::Disconnected`] when the channel closes before any
/// command arrives, and [`BatchStartError::ZeroCapacity`] when `capacity` is
/// zero. A channel that closes after the first command is not an error: the
/// commands already drained are returned and the next call reports the closure.
///
/// # Examples
///
/// ```ignore
/// // The first receive blocks; the drain does not.
/// let batch = recv_batch(&rx, BatchConfig::new(4).expect("non-zero"))?;
/// assert!(!batch.is_empty() && batch.len() <= 4);
/// ```
pub(crate) fn recv_batch<T>(
    rx: &Receiver<T>,
    capacity: BatchConfig,
) -> Result<Vec<T>, BatchStartError> {
    let batch_capacity = capacity.capacity();
    if batch_capacity == 0 {
        return Err(BatchStartError::ZeroCapacity);
    }
    let first = rx
        .recv()
        .map_err(|_: RecvError| BatchStartError::Disconnected)?;
    // Grow from what actually arrives rather than reserving the configured
    // capacity up front: a caller is free to configure a very large drain, and
    // the channel, not that number, is what bounds the real batch.
    let mut batch = Vec::with_capacity(1);
    batch.push(first);
    while batch.len() < batch_capacity {
        match rx.try_recv() {
            Ok(command) => batch.push(command),
            Err(_) => break,
        }
    }
    Ok(batch)
}

#[cfg(test)]
#[path = "batching_tests.rs"]
mod batching_tests;
