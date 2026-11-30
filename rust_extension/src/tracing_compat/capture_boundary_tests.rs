//! Bridge regression tests for capture boundary contracts.
//!
//! Covers the cases the original-issue assessment identified: reserved names
//! must still reach final admission even after the budget is exhausted, short
//! formatted values must be retained when they fit without a truncation
//! marker, and error `Display` fields and messages are bounded by their caps.

use std::fmt;

use rstest::rstest;
use serial_test::serial;

use super::bounded_text::TRUNCATION_MARKER;
use super::capture_budget::{MAX_TRACING_MESSAGE_BYTES, MAX_VALUE_BYTES};
use super::test_support::{context_dropped, only_record, run_bridged_event_test};

/// A `Debug` value that writes a fixed text.
struct FixedDebug<'a>(&'a str);

impl fmt::Debug for FixedDebug<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.0)
    }
}

/// An error whose `Display` output has a test-controlled length.
#[derive(Debug)]
struct LongError(String);

impl fmt::Display for LongError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for LongError {}

#[rstest]
#[serial]
fn a_reserved_field_is_never_omitted_by_the_capture_budget() {
    let logger_name = "tracing.limits.reserved";
    let value = "x".repeat(MAX_VALUE_BYTES);
    let records = run_bridged_event_test(logger_name, || {
        tracing::info!(
            target: "tracing.limits.reserved",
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
            name = "reserved",
            "reserved event"
        );
    })
    .expect("reserved-key event should be captured");

    assert!(
        records.is_empty(),
        "a reserved field must still be rejected by final admission"
    );
    assert_eq!(
        context_dropped(logger_name),
        1,
        "the reserved-key rejection must still be counted as a dropped context record"
    );
}

#[rstest]
#[case(905, "", true)]
#[case(905, "Z", true)]
#[case(905, "ZZ", true)]
#[case(905, "ZZZ", false)]
#[case(906, "Z", true)]
#[case(906, "ZZ", false)]
#[case(907, "", true)]
#[case(907, "Z", false)]
#[serial]
fn a_short_debug_value_fits_without_marker_room(
    #[case] filler_len: usize,
    #[case] text: &str,
    #[case] should_be_retained: bool,
) {
    let logger_name = "tracing.limits.short-format";
    let value = "x".repeat(MAX_VALUE_BYTES);
    let filler = "y".repeat(filler_len);
    let records = run_bridged_event_test(logger_name, || {
        tracing::info!(
            target: "tracing.limits.short-format",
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
            field15 = filler.as_str(),
            short = ?FixedDebug(text),
            "short formatted value"
        );
    })
    .expect("short formatted value event should succeed");

    let key_values = &only_record(&records).metadata().key_values;
    match key_values.get("short") {
        Some(value) => {
            assert!(
                should_be_retained,
                "a value that does not fit must be omitted, got {value:?}"
            );
            assert_eq!(value, text);
        }
        None => assert!(
            !should_be_retained,
            "a complete value of {text:?} bytes must be retained"
        ),
    }
}

#[rstest]
#[serial]
fn an_error_display_field_is_bounded_and_delivered() {
    let logger_name = "tracing.limits.error-field";
    let error = LongError("e".repeat(5_000));
    let records = run_bridged_event_test(logger_name, || {
        tracing::info!(
            target: "tracing.limits.error-field",
            failure = &error as &(dyn std::error::Error + 'static),
            "error field"
        );
    })
    .expect("error field event should succeed");

    let value = only_record(&records)
        .metadata()
        .key_values
        .get("failure")
        .expect("the error field should be retained in bounded form");
    assert_eq!(value.len(), MAX_VALUE_BYTES);
    assert!(value.ends_with(TRUNCATION_MARKER));
}

#[rstest]
#[serial]
fn an_error_display_message_is_bounded() {
    let logger_name = "tracing.limits.error-message";
    let error = LongError("m".repeat(20_000));
    let records = run_bridged_event_test(logger_name, || {
        tracing::info!(
            target: "tracing.limits.error-message",
            message = &error as &(dyn std::error::Error + 'static)
        );
    })
    .expect("error message event should succeed");

    let message = only_record(&records).message();
    assert_eq!(message.len(), MAX_TRACING_MESSAGE_BYTES);
    assert!(message.ends_with(TRUNCATION_MARKER));
}
