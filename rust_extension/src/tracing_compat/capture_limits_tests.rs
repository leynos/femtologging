//! Regression tests for tracing field, message and payload capture limits.
//!
//! Each case drives the real [`super::FemtoTracingLayer`] through tracing
//! macros and a collecting handler, so the assertions cover the producer-side
//! work as well as the delivered record: a 100 KiB byte slice must not become a
//! 100 KiB `String`, a message-less event must not duplicate its metadata, and
//! none of these cases may push the record past final logger admission.

use rstest::rstest;
use serial_test::serial;

use super::bounded_text::TRUNCATION_MARKER;
use super::capture_budget::{MAX_TOTAL_BYTES, MAX_TRACING_MESSAGE_BYTES, MAX_VALUE_BYTES};
use super::test_support::{context_dropped, only_record, run_bridged_event_test};

#[rstest]
#[serial]
fn a_large_string_field_is_truncated_and_delivered() {
    let logger_name = "tracing.limits.string";
    let large = "x".repeat(5_000);
    let records = run_bridged_event_test(logger_name, || {
        tracing::info!(
            target: "tracing.limits.string",
            payload = large.as_str(),
            "large string"
        );
    })
    .expect("large string event should succeed");

    let record = only_record(&records);
    assert_eq!(record.message(), "large string");
    let payload = record
        .metadata()
        .key_values
        .get("payload")
        .expect("the field should be retained in bounded form");
    assert_eq!(
        payload.len(),
        MAX_VALUE_BYTES,
        "a 5 KB value must be bounded to the value cap"
    );
    assert!(
        payload.ends_with(TRUNCATION_MARKER),
        "a truncated value must be marked: {payload:?}"
    );
}

#[rstest]
#[serial]
fn a_large_byte_slice_uses_bounded_debug_output() {
    let logger_name = "tracing.limits.bytes";
    let bytes = vec![0xAB_u8; 100_000];
    let records = run_bridged_event_test(logger_name, || {
        tracing::info!(
            target: "tracing.limits.bytes",
            payload = bytes.as_slice(),
            "large bytes"
        );
    })
    .expect("large byte event should succeed");

    let record = only_record(&records);
    let payload = record
        .metadata()
        .key_values
        .get("payload")
        .expect("the byte field should be retained in bounded form");
    assert!(
        payload.len() <= MAX_VALUE_BYTES,
        "100 KB of bytes must not expand past the value cap, got {} bytes",
        payload.len()
    );
    assert!(
        payload.starts_with('['),
        "the Debug form should be retained"
    );
    assert!(
        payload.ends_with(TRUNCATION_MARKER),
        "a debug-rendered byte slice must show truncation: {payload:?}"
    );
}

#[rstest]
#[serial]
fn a_large_explicit_message_is_truncated() {
    let logger_name = "tracing.limits.message";
    let large = "m".repeat(20_000);
    let records = run_bridged_event_test(logger_name, || {
        tracing::info!(target: "tracing.limits.message", "{}", large.as_str());
    })
    .expect("large message event should succeed");

    let message = only_record(&records).message();
    assert_eq!(
        message.len(),
        MAX_TRACING_MESSAGE_BYTES,
        "a 20 KB message must be bounded to the message cap"
    );
    assert!(
        message.ends_with(TRUNCATION_MARKER),
        "a truncated message must be marked: {message:?}"
    );
}

#[rstest]
#[serial]
fn a_large_format_args_message_is_truncated_with_its_prefix() {
    let logger_name = "tracing.limits.format";
    let large = "f".repeat(20_000);
    let records = run_bridged_event_test(logger_name, || {
        tracing::info!(target: "tracing.limits.format", "head: {}", large.as_str());
    })
    .expect("format-args message event should succeed");

    let message = only_record(&records).message();
    assert_eq!(message.len(), MAX_TRACING_MESSAGE_BYTES);
    assert!(
        message.starts_with("head: "),
        "the formatted prefix must survive truncation: {message:?}"
    );
    assert!(message.ends_with(TRUNCATION_MARKER));
}

#[rstest]
#[serial]
fn many_large_fields_stop_at_the_aggregate_payload() {
    let logger_name = "tracing.limits.aggregate";
    let value = "x".repeat(MAX_VALUE_BYTES);
    let records = run_bridged_event_test(logger_name, || {
        tracing::info!(
            target: "tracing.limits.aggregate",
            field00 = value.as_str(),
            field01 = value.as_str(),
            field02 = value.as_str(),
            field03 = value.as_str(),
            field04 = value.as_str(),
            field05 = value.as_str(),
            field06 = value.as_str(),
            field07 = value.as_str(),
            field08 = value.as_str(),
            field09 = value.as_str(),
            field10 = value.as_str(),
            field11 = value.as_str(),
            field12 = value.as_str(),
            field13 = value.as_str(),
            field14 = value.as_str(),
            field15 = value.as_str(),
            field16 = value.as_str(),
            field17 = value.as_str(),
            field18 = value.as_str(),
            field19 = value.as_str(),
            "aggregate"
        );
    })
    .expect("aggregate event should succeed");

    let record = only_record(&records);
    let key_values = &record.metadata().key_values;
    // Fifteen full values and one partial value fit the aggregate; the key
    // count limit is not the binding constraint here.
    assert_eq!(
        key_values.len(),
        16,
        "only the fields that fit the aggregate may be retained"
    );
    let total: usize = key_values
        .iter()
        .map(|(key, value)| key.len() + value.len())
        .sum();
    assert_eq!(
        total, MAX_TOTAL_BYTES,
        "the retained payload must stop exactly at the aggregate cap"
    );
    let last = key_values
        .get("field15")
        .expect("the partially fitting field should be retained");
    assert!(
        last.len() < MAX_VALUE_BYTES && last.ends_with(TRUNCATION_MARKER),
        "the boundary field must be truncated, got {} bytes",
        last.len()
    );
    assert!(
        !key_values.contains_key("field16"),
        "fields past the aggregate must be omitted"
    );
    assert_eq!(
        context_dropped(logger_name),
        0,
        "a bounded capture must not be rejected by final admission"
    );
}

#[rstest]
#[serial]
fn a_message_less_event_builds_a_bounded_fallback() {
    let logger_name = "tracing.limits.fallback";
    let value = "y".repeat(MAX_VALUE_BYTES);
    let records = run_bridged_event_test(logger_name, || {
        tracing::info!(
            target: "tracing.limits.fallback",
            field00 = value.as_str(),
            field01 = value.as_str(),
            field02 = value.as_str(),
            field03 = value.as_str(),
            field04 = value.as_str(),
            field05 = value.as_str(),
            field06 = value.as_str(),
            field07 = value.as_str(),
            field08 = value.as_str(),
            field09 = value.as_str(),
            field10 = value.as_str(),
            field11 = value.as_str(),
            field12 = value.as_str(),
            field13 = value.as_str(),
            field14 = value.as_str(),
            field15 = value.as_str(),
            field16 = value.as_str(),
            field17 = value.as_str(),
            field18 = value.as_str(),
            field19 = value.as_str()
        );
    })
    .expect("message-less event should succeed");

    let message = only_record(&records).message();
    assert!(
        message.starts_with("tracing event ("),
        "the fallback prefix must survive: {message:?}"
    );
    assert_eq!(
        message.len(),
        MAX_TRACING_MESSAGE_BYTES,
        "the fallback must not duplicate the payload past the message cap"
    );
    assert!(message.ends_with(TRUNCATION_MARKER));
}
