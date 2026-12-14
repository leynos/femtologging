//! Configuration consumed by the stream handler lifecycle.
//!
//! `StreamHandlerBuilder` constructs these values before passing them to
//! [`FemtoStreamHandler`](super::FemtoStreamHandler) for runtime use.

use std::time::Duration;

#[cfg(feature = "test-util")]
use std::sync::Arc;

use crate::handlers::batching::BatchConfig;
use crate::monotonic_clock::{SharedClock, system_clock};
use crate::rate_limited_warner::{DEFAULT_WARN_INTERVAL, RateLimitedWarner};

/// Default queue capacity used when a stream builder does not provide one.
pub const DEFAULT_CHANNEL_CAPACITY: usize = 1024;

/// Configuration for constructing a [`FemtoStreamHandler`](super::FemtoStreamHandler).
pub struct HandlerConfig {
    /// Bounded queue size, in commands, between callers and the worker. Records arriving
    /// while the queue is full are dropped.
    pub capacity: usize,
    /// Deadline shared by `flush`'s enqueue and acknowledgement waits, and the bound
    /// `close` waits for the worker's completion signal.
    pub flush_timeout: Duration,
    /// Rate limiter that throttles warnings about dropped records.
    pub warner: RateLimitedWarner,
    /// Clock the flush deadline is measured against, injected separately from
    /// the warner so a test can script the deadline without also changing when
    /// drop warnings are due.
    pub clock: SharedClock,
    /// Maximum commands one drain collects before the worker submits them.
    ///
    /// This is an internal throughput bound, not a user-facing queue size: the
    /// queue capacity above still governs backpressure and overflow.
    pub batch: BatchConfig,
    /// Optional hook the worker calls once before its first receive.
    ///
    /// Benchmarks use this to hold the consumer until the queued burst is
    /// ready, so no measured arm pays receive work the other does not. The
    /// single call keeps the hook's cost out of the per-receive loop, which
    /// matters most for capacity one because it receives far more often.
    /// Production construction leaves it unset.
    #[cfg(any(test, feature = "test-util"))]
    pub before_receive: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl Default for HandlerConfig {
    fn default() -> Self {
        Self {
            capacity: DEFAULT_CHANNEL_CAPACITY,
            flush_timeout: Duration::from_secs(1),
            warner: RateLimitedWarner::new(DEFAULT_WARN_INTERVAL),
            clock: system_clock(),
            batch: BatchConfig::default(),
            #[cfg(any(test, feature = "test-util"))]
            before_receive: None,
        }
    }
}

impl HandlerConfig {
    /// Set the worker queue capacity, in commands.
    pub fn with_capacity(mut self, capacity: usize) -> Self {
        self.capacity = capacity;
        self
    }

    /// Set the deadline shared by `flush`'s enqueue and acknowledgement waits.
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.flush_timeout = timeout;
        self
    }

    /// Replace the clock the flush deadline is measured against.
    ///
    /// The injected clock is the same seam [`FlushContext::with_clock`] takes,
    /// so a test can script a handler's deadline and the barrier's context from
    /// one source.
    ///
    /// [`FlushContext::with_clock`]: crate::handler::FlushContext::with_clock
    ///
    /// # Examples
    ///
    /// ```ignore
    /// let config = HandlerConfig::default().with_clock(scripted_clock());
    /// ```
    pub fn with_clock(mut self, clock: SharedClock) -> Self {
        self.clock = clock;
        self
    }

    /// Set the maximum commands one worker drain collects.
    ///
    /// This is the internal throughput bound used by the batching benchmarks
    /// and tests; the public queue `capacity` and overflow policy are unchanged.
    /// Available with the `test-util` feature.
    #[cfg(feature = "test-util")]
    pub fn with_batch(mut self, batch: BatchConfig) -> Self {
        self.batch = batch;
        self
    }

    /// Set a hook the worker calls once before its first receive.
    ///
    /// Available with the `test-util` feature; production construction never
    /// sets it.
    #[cfg(feature = "test-util")]
    pub fn with_before_receive(mut self, hook: Option<Arc<dyn Fn() + Send + Sync>>) -> Self {
        self.before_receive = hook;
        self
    }

    /// Replace the rate limiter used for drop warnings. Available with the `test-util` feature.
    #[cfg(feature = "test-util")]
    pub fn with_warner(mut self, warner: RateLimitedWarner) -> Self {
        self.warner = warner;
        self
    }
}
