//! Tests for the tracing capture-loss diagnostic.
//!
//! The warner itself is covered by the shared [`RateLimitedWarner`] tests with a
//! fake clock. What is specific to this bridge is the message: it must state
//! the count unit, advertise every documented limit, stay on one bounded line,
//! and never echo caller-controlled data.

use super::capture_loss_message;
use crate::tracing_compat::capture_budget::{
    MAX_CONTEXT_KEYS, MAX_KEY_BYTES, MAX_SPAN_DEPTH, MAX_TOTAL_BYTES, MAX_TRACING_MESSAGE_BYTES,
    MAX_VALUE_BYTES,
};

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
fn the_count_is_the_only_variable_part() {
    let smallest = capture_loss_message(1);
    let largest = capture_loss_message(u64::MAX);
    assert!(
        largest.len() - smallest.len() <= 20,
        "only the decimal count may grow, got {} and {} bytes",
        smallest.len(),
        largest.len()
    );
}
