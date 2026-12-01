//! Rate-limited diagnostics for tracing payloads the bridge had to bound.
//!
//! The `tracing` bridge captures caller-controlled fields on the producer
//! thread before the bounded logger queue can apply back-pressure. When that
//! capture shortens a value, omits a field, or drops a span beyond the depth
//! limit, the record is still delivered but the loss would otherwise be
//! invisible. This module reports it on standard error, outside the logger,
//! because the bridge is part of the logging system and a warning routed
//! through it could recurse.
//!
//! The count unit is a *capture*: one event, one span creation, one span
//! update, or one event's span merge that truncated or omitted data. This is
//! deliberately different from [`crate::FemtoLogger::get_context_dropped`],
//! which counts whole records that final structured-context admission rejected.
//! A tracing capture loss never rejects its record; it only bounds it.
//!
//! Warnings are rate limited through the same [`RateLimitedWarner`] used by the
//! `log` bridge, so a stream of oversized events produces one bounded stderr
//! line per interval rather than one per event. The producer only updates
//! atomics and tries a non-blocking send into a bounded sink; a dedicated
//! writer thread performs the blocking stderr write. A stalled diagnostic
//! stream therefore cannot block an application thread, and a full sink drops
//! that interval's warning instead of delaying the logging path.

use std::io::Write;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use crate::rate_limited_warner::{
    Clock, DEFAULT_WARN_INTERVAL, RateLimitedWarner, SystemClock, render_drop_count,
};

use super::capture_budget::{
    MAX_CONTEXT_KEYS, MAX_KEY_BYTES, MAX_SPAN_DEPTH, MAX_TOTAL_BYTES, MAX_TRACING_MESSAGE_BYTES,
    MAX_VALUE_BYTES,
};

/// A rate-limited reporter for tracing capture losses.
///
/// The rate limiter and its clock are injected so a test can drive the
/// interval through a fake clock and observe the enqueued counts through the
/// sink receiver. The process reporter writes those counts to standard error
/// from a dedicated writer thread.
pub(crate) struct CaptureReporter {
    /// Rate limiter deciding when a warning is due.
    warner: RateLimitedWarner,
    /// Bounded, non-blocking queue of due warning counts.
    sink: SyncSender<u64>,
}

impl CaptureReporter {
    /// Build the process reporter, writing warnings to standard error.
    pub(crate) fn stderr() -> Self {
        let (reporter, receiver) =
            Self::with_sink(DEFAULT_WARN_INTERVAL, Arc::new(SystemClock::new()), 1);
        let _ = std::thread::Builder::new()
            .name("femtologging-tracing-diagnostics".to_owned())
            .spawn(move || {
                for count in receiver {
                    let message = capture_loss_message(count);
                    let _ = writeln!(std::io::stderr(), "{message}");
                }
            });
        reporter
    }

    /// Build a reporter with an injected interval, clock and sink capacity.
    ///
    /// Returns the receiver for the bounded sink so a test can inspect the
    /// counts that would be written. Production uses a capacity of one; a test
    /// that expects several counts can give the sink room to hold them.
    fn with_sink(
        interval: Duration,
        clock: Arc<dyn Clock>,
        capacity: usize,
    ) -> (Self, Receiver<u64>) {
        let (sink, receiver) = sync_channel(capacity);
        (
            Self {
                warner: RateLimitedWarner::with_clock(interval, clock),
                sink,
            },
            receiver,
        )
    }

    /// Record one capture loss and enqueue a due warning count.
    ///
    /// The enqueue never blocks: a full sink drops this interval's warning
    /// rather than delaying the logging path behind a stalled writer.
    pub(crate) fn record_loss(&self) {
        self.warner.record_drop();
        self.warner.warn_if_due(|count| {
            let _ = self.sink.try_send(count);
        });
    }
}

/// Process-wide reporter used by the tracing layer.
static DEFAULT_REPORTER: LazyLock<CaptureReporter> = LazyLock::new(CaptureReporter::stderr);

/// Borrow the process-wide capture-loss reporter.
pub(crate) fn default_reporter() -> &'static CaptureReporter {
    &DEFAULT_REPORTER
}

/// Describe the tracing capture policy and the losses it caused in one line.
///
/// The message contains only fixed policy text and a count, never a user value,
/// field name or target. It is therefore bounded regardless of what the
/// application logged, and cannot forge a record boundary in stderr.
pub(crate) fn capture_loss_message(count: u64) -> String {
    format!(
        concat!(
            "femtologging: tracing capture limit reached; {} tracing captures ",
            "(event, span creation, span update or event merge) that truncated or omitted ",
            "data since the last warning; limits are {} keys, ",
            "{}-byte keys, {}-byte values, ",
            "{}-byte payloads, {} spans and ",
            "{}-byte messages"
        ),
        render_drop_count(count),
        MAX_CONTEXT_KEYS,
        MAX_KEY_BYTES,
        MAX_VALUE_BYTES,
        MAX_TOTAL_BYTES,
        MAX_SPAN_DEPTH,
        MAX_TRACING_MESSAGE_BYTES,
    )
}

/// Record one capture that lost data and warn when the interval allows.
pub(crate) fn record_capture_loss() {
    default_reporter().record_loss();
}

#[cfg(test)]
#[path = "diagnostics_tests.rs"]
mod tests;
