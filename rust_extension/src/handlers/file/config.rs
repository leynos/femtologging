//! Configuration structures for [`FemtoFileHandler`].
//!
//! This module defines the various configuration types used when constructing
//! and testing file handlers. The public API exposes [`HandlerConfig`] for Rust
//! callers. Overflow handling and channel capacity are also defined here so
//! they can be shared between the handler implementation and worker thread
//! logic.

#[cfg(any(test, feature = "test-util"))]
use std::sync::{Arc, Barrier};
use std::time::Duration;

// Only the test-only `TestConfig` names the batch bound; production
// construction uses the worker's default.
#[cfg(any(test, feature = "test-util"))]
use crate::handlers::batching::BatchConfig;

/// Default bounded channel capacity for `FemtoFileHandler`.
pub const DEFAULT_CHANNEL_CAPACITY: usize = 1024;

/// Determines how `FemtoFileHandler` reacts when its queue is full.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OverflowPolicy {
    /// Drop new records, preserving existing ones.
    Drop,
    /// Block the caller until space becomes available.
    Block,
    /// Block up to the specified duration before giving up.
    Timeout(Duration),
}

/// Configuration options for constructing a [`FemtoFileHandler`].
#[derive(Clone, Copy)]
pub struct HandlerConfig {
    /// Bounded queue size for records waiting to be written.
    pub capacity: usize,
    /// How often the worker thread flushes the writer.
    pub flush_interval: usize,
    /// Policy to apply when the queue is full.
    pub overflow_policy: OverflowPolicy,
}

impl Default for HandlerConfig {
    fn default() -> Self {
        Self {
            capacity: DEFAULT_CHANNEL_CAPACITY,
            flush_interval: 1,
            overflow_policy: OverflowPolicy::Drop,
        }
    }
}

/// Configuration for `with_writer_for_test` when constructing handlers in tests.
///
/// Only unit tests and builds that opt in to `test-util` can name this type, so
/// it stays out of the default Rust API and production wheels.
#[cfg(any(test, feature = "test-util"))]
pub struct TestConfig<W, F> {
    /// Destination for the formatted records, typically an in-memory buffer in tests.
    pub writer: W,
    /// Formatter that renders each record before it is written.
    pub formatter: F,
    /// Bounded queue size for records waiting to be written.
    pub capacity: usize,
    /// Number of writes between automatic flushes; zero disables periodic flushing.
    pub flush_interval: usize,
    /// Policy applied when the queue is full.
    pub overflow_policy: OverflowPolicy,
    /// Maximum commands one worker drain collects before dispatching them.
    ///
    /// This is the internal throughput bound, distinct from the queue
    /// `capacity`; zero is impossible because [`BatchConfig`] rejects it.
    pub batch: BatchConfig,
    /// Optional barrier the worker waits on before processing, so tests control startup order.
    pub start_barrier: Option<Arc<Barrier>>,
    /// Optional hook the worker calls once before its first receive.
    pub before_receive: Option<Arc<dyn Fn() + Send + Sync>>,
}

#[cfg(any(test, feature = "test-util"))]
impl<W, F> TestConfig<W, F> {
    /// Create a configuration with the default queue capacity, a flush after every write, the
    /// drop policy and no start barrier.
    pub const fn new(writer: W, formatter: F) -> Self {
        Self {
            writer,
            formatter,
            capacity: DEFAULT_CHANNEL_CAPACITY,
            flush_interval: 1,
            overflow_policy: OverflowPolicy::Drop,
            batch: BatchConfig::DEFAULT,
            start_barrier: None,
            before_receive: None,
        }
    }
}
