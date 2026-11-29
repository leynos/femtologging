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
//! line per interval rather than one per event.

use std::io::Write;
use std::sync::LazyLock;

#[cfg(test)]
use std::sync::atomic::{AtomicU64, Ordering};

use crate::rate_limited_warner::{DEFAULT_WARN_INTERVAL, RateLimitedWarner};

use super::capture_budget::{
    MAX_CONTEXT_KEYS, MAX_KEY_BYTES, MAX_SPAN_DEPTH, MAX_TOTAL_BYTES, MAX_TRACING_MESSAGE_BYTES,
    MAX_VALUE_BYTES,
};

/// Process-wide warner shared by every tracing capture site.
static CAPTURE_LOSS_WARNER: LazyLock<RateLimitedWarner> =
    LazyLock::new(|| RateLimitedWarner::new(DEFAULT_WARN_INTERVAL));

/// Number of capture-loss reports recorded in this process, for tests.
#[cfg(test)]
static CAPTURE_LOSS_CALLS: AtomicU64 = AtomicU64::new(0);

/// Return how many capture-loss reports have been recorded in this process.
///
/// A test uses the delta around one bridged event to prove that event field
/// capture and span merging are counted as separate captures.
#[cfg(test)]
pub(crate) fn capture_loss_calls_for_test() -> u64 {
    CAPTURE_LOSS_CALLS.load(Ordering::Relaxed)
}

/// Describe the tracing capture policy and the losses it caused in one line.
///
/// The message contains only fixed policy text and a count, never a user value,
/// field name or target. It is therefore bounded regardless of what the
/// application logged, and cannot forge a record boundary in stderr.
pub(crate) fn capture_loss_message(count: u64) -> String {
    format!(
        "femtologging: tracing capture limit reached; {count} tracing captures \
         (event, span creation, span update or event merge) that truncated or omitted \
         data since the last warning; limits are {MAX_CONTEXT_KEYS} keys, \
         {MAX_KEY_BYTES}-byte keys, {MAX_VALUE_BYTES}-byte values, \
         {MAX_TOTAL_BYTES}-byte payloads, {MAX_SPAN_DEPTH} spans and \
         {MAX_TRACING_MESSAGE_BYTES}-byte messages"
    )
}

/// Record one capture that lost data and warn when the interval allows.
///
/// The write is deliberately fallible and its result discarded: standard error
/// may be closed or full, and a logging path must not panic because it could
/// not print its own diagnostic. A failed write is not retried.
pub(crate) fn record_capture_loss() {
    #[cfg(test)]
    CAPTURE_LOSS_CALLS.fetch_add(1, Ordering::Relaxed);
    CAPTURE_LOSS_WARNER.record_drop();
    CAPTURE_LOSS_WARNER.warn_if_due(|count| {
        let message = capture_loss_message(count);
        let _ = writeln!(std::io::stderr(), "{message}");
    });
}

#[cfg(test)]
#[path = "diagnostics_tests.rs"]
mod tests;
