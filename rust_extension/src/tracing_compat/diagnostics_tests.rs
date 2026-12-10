//! Tests for the tracing capture-loss diagnostic.
//!
//! The warner itself is covered by the shared [`RateLimitedWarner`] tests with a
//! fake clock. What is specific to this bridge is the message and the injected
//! reporter: the message must state the count unit, advertise every documented
//! limit, stay on one bounded line, and never echo caller-controlled data; the
//! reporter must rate-limit through its injected clock and sink and report each
//! affected stage as its own capture.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use crate::rate_limited_warner::Clock;
use crate::tracing_compat::capture_budget::{
    CaptureLoss, MAX_CONTEXT_KEYS, MAX_KEY_BYTES, MAX_SPAN_DEPTH, MAX_TOTAL_BYTES,
    MAX_TRACING_MESSAGE_BYTES, MAX_VALUE_BYTES,
};
use crate::tracing_compat::{EventCaptureLosses, report_event_losses};

use super::{CaptureReporter, capture_loss_message};

/// A clock a test can advance deterministically.
struct TestClock(AtomicU64);

impl TestClock {
    /// Start the clock at `now` milliseconds.
    fn new(now: u64) -> Self {
        Self(AtomicU64::new(now))
    }

    /// Advance the clock by `millis` milliseconds.
    fn advance(&self, millis: u64) {
        self.0.fetch_add(millis, Ordering::Relaxed);
    }
}

impl Clock for TestClock {
    fn now_millis(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

#[test]
fn the_message_names_the_capture_count_unit() {
    let message = capture_loss_message(7);
    assert!(
        message.contains("7 tracing captures"),
        "the message must report the affected count: {message}"
    );
    assert!(
        message.contains("event, span creation, span update or event merge"),
        "the message must define what one capture is: {message}"
    );
    assert!(
        message.contains("truncated or omitted data"),
        "the message must describe the loss: {message}"
    );
}

#[test]
fn the_message_advertises_every_capture_limit() {
    let message = capture_loss_message(1);
    for fragment in [
        format!("{MAX_CONTEXT_KEYS} keys"),
        format!("{MAX_KEY_BYTES}-byte keys"),
        format!("{MAX_VALUE_BYTES}-byte values"),
        format!("{MAX_TOTAL_BYTES}-byte payloads"),
        format!("{MAX_SPAN_DEPTH} spans"),
        format!("{MAX_TRACING_MESSAGE_BYTES}-byte messages"),
    ] {
        assert!(
            message.contains(&fragment),
            "the message must advertise {fragment:?}: {message}"
        );
    }
}

#[test]
fn the_message_is_a_single_bounded_line() {
    let message = capture_loss_message(u64::MAX);
    assert!(
        !message.contains('\n'),
        "the diagnostic must not forge a record boundary: {message:?}"
    );
    assert!(
        message.len() < 1_024,
        "the fixed diagnostic text must stay small, got {} bytes",
        message.len()
    );
}

#[test]
fn a_saturated_count_is_rendered_as_a_lower_bound() {
    let message = capture_loss_message(u64::MAX);
    assert!(
        message.contains("at least 18446744073709551615 tracing captures"),
        "a saturated count must render as a lower bound: {message}"
    );

    let below = capture_loss_message(u64::MAX - 1);
    assert!(
        below.contains("; 18446744073709551614 tracing captures"),
        "a count one below saturation must stay exact: {below}"
    );
    assert!(
        !below.contains("at least"),
        "a count below saturation must not gain the lower-bound qualifier: {below}"
    );
}

#[test]
fn the_count_is_the_only_variable_part() {
    let smallest = capture_loss_message(1);
    let largest = capture_loss_message(u64::MAX);
    // The saturated value adds the fixed `at least ` qualifier (9 bytes) on top
    // of the 19 extra decimal digits.
    assert!(
        largest.len() - smallest.len() <= 30,
        "only the rendered count may grow, got {} and {} bytes",
        smallest.len(),
        largest.len()
    );
}

#[test]
fn the_reporter_rate_limits_through_the_injected_sink() {
    let clock = Arc::new(TestClock::new(0));
    let (reporter, receiver) =
        CaptureReporter::with_sink(Duration::from_millis(100), clock.clone(), 1);

    reporter.record_loss();
    assert_eq!(receiver.try_recv(), Ok(1), "the first warning is immediate");
    reporter.record_loss();
    assert!(
        receiver.try_recv().is_err(),
        "drops inside the interval stay pending"
    );
    clock.advance(100);
    reporter.record_loss();
    assert_eq!(
        receiver.try_recv(),
        Ok(2),
        "the pending drop is reported with the next warning"
    );
    assert!(receiver.try_recv().is_err());
}

#[test]
fn a_full_sink_drops_the_warning_without_blocking() {
    let clock = Arc::new(TestClock::new(0));
    let (reporter, receiver) = CaptureReporter::with_sink(Duration::ZERO, clock, 1);

    reporter.record_loss();
    // The sink now holds one warning. A second enqueue must return rather than
    // blocking the producer; the full sink drops it.
    reporter.record_loss();

    let counts: Vec<u64> = receiver.try_iter().collect();
    assert_eq!(
        counts,
        [1],
        "a full sink must drop the newer warning instead of blocking"
    );
}

#[test]
fn event_field_and_span_merge_losses_are_reported_separately() {
    let clock = Arc::new(TestClock::new(0));
    let (reporter, receiver) = CaptureReporter::with_sink(Duration::ZERO, clock, 4);
    let loss = CaptureLoss {
        truncated_values: 1,
        ..CaptureLoss::default()
    };

    report_event_losses(
        &reporter,
        EventCaptureLosses {
            fields: loss,
            spans: loss,
        },
    );

    let counts: Vec<u64> = receiver.try_iter().collect();
    assert_eq!(
        counts,
        [1, 1],
        "event field capture and span merging are separate captures"
    );
}
