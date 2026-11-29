//! Bridge regression tests for capture boundary contracts.
//!
//! Covers the cases the original-issue assessment identified: reserved names
//! must still reach final admission even after the budget is exhausted, short
//! formatted values must be retained when they fit without a truncation
//! marker, and event field capture and span merging are counted as separate
//! captures.

use std::fmt;

use rstest::rstest;
use serial_test::serial;

use super::capture_budget::MAX_VALUE_BYTES;
use super::test_support::{context_dropped, only_record, run_bridged_event_test};

/// A `Debug` value that writes a fixed text.
struct FixedDebug<'a>(&'a str);

impl fmt::Debug for FixedDebug<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.0)
    }
}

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
fn event_capture_and_span_merge_losses_are_counted_separately() {
    let logger_name = "tracing.limits.counts";
    let value = "x".repeat(MAX_VALUE_BYTES);
    let before = super::diagnostics::capture_loss_calls_for_test();
    let records = run_bridged_event_test(logger_name, || {
        let span = tracing::info_span!(
            target: "tracing.limits.counts",
            "outer",
            stored = value.as_str()
        );
        let _guard = span.enter();
        tracing::info!(
            target: "tracing.limits.counts",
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
            "counted event"
        );
    })
    .expect("counted event should succeed");

    let delta = super::diagnostics::capture_loss_calls_for_test() - before;
    assert_eq!(
        delta, 2,
        "event field capture and span merging are separate captures"
    );
    assert_eq!(records.len(), 1);
}
