//! Regression tests for span storage, updates and merge limits.
//!
//! These cases drive the real [`super::FemtoTracingLayer`] through tracing
//! macros and a collecting handler, so they cover producer-side span storage
//! as well as the delivered record: a deeply nested application must keep the
//! root-most context, repeated `record` calls must stay bounded and replace the
//! retained value, and an explicit-root event must not inherit an entered span.

use rstest::rstest;
use serial_test::serial;

use super::bounded_text::TRUNCATION_MARKER;
use super::capture_budget::{
    MAX_CONTEXT_KEYS, MAX_KEY_BYTES, MAX_SPAN_DEPTH, MAX_TOTAL_BYTES, MAX_TRACING_MESSAGE_BYTES,
    MAX_VALUE_BYTES,
};
use super::test_support::{context_dropped, only_record, run_bridged_event_test};

#[rstest]
#[serial]
fn deeply_nested_spans_keep_the_root_most_context() {
    let logger_name = "tracing.limits.depth";
    let records = run_bridged_event_test(logger_name, || {
        fn emit_nested(depth: u64) {
            if depth == 0 {
                tracing::info!(target: "tracing.limits.depth", "deep event");
                return;
            }
            let span = tracing::info_span!(target: "tracing.limits.depth", "span", index = depth);
            let _guard = span.enter();
            emit_nested(depth - 1);
        }
        emit_nested(40);
    })
    .expect("deeply nested event should succeed");

    let key_values = &only_record(&records).metadata().key_values;
    for depth in 0..MAX_SPAN_DEPTH {
        assert_eq!(
            key_values
                .get(&format!("span.{depth}.name"))
                .map(String::as_str),
            Some("span"),
            "the retained spans must be numbered from the real root"
        );
    }
    assert!(
        !key_values.contains_key(&format!("span.{MAX_SPAN_DEPTH}.name")),
        "spans beyond the depth limit must be omitted"
    );
    assert_eq!(
        key_values.get("span.0.index").map(String::as_str),
        Some("40"),
        "span.0 must name the outermost span"
    );
    let deepest_retained = MAX_SPAN_DEPTH - 1;
    assert_eq!(
        key_values
            .get(&format!("span.{deepest_retained}.index"))
            .map(String::as_str),
        Some("25"),
        "the nearest spans are the ones dropped"
    );
    assert_eq!(
        context_dropped(logger_name),
        0,
        "depth-bounded span context must still pass final admission"
    );
}

#[rstest]
#[serial]
fn span_updates_stay_bounded_and_replace_previous_values() {
    let logger_name = "tracing.limits.record";
    let large = "b".repeat(5_000);
    let records = run_bridged_event_test(logger_name, || {
        let bounded = tracing::info_span!(
            target: "tracing.limits.record",
            "bounded",
            payload = tracing::field::Empty
        );
        bounded.record("payload", large.as_str());
        {
            let _guard = bounded.enter();
            tracing::info!(target: "tracing.limits.record", "bounded update");
        }

        let replaced = tracing::info_span!(
            target: "tracing.limits.record",
            "replaced",
            payload = tracing::field::Empty
        );
        replaced.record("payload", large.as_str());
        replaced.record("payload", "final");
        {
            let _guard = replaced.enter();
            tracing::info!(target: "tracing.limits.record", "replaced update");
        }
    })
    .expect("span update events should succeed");

    assert_eq!(records.len(), 2);
    let bounded = records
        .iter()
        .find(|record| record.message() == "bounded update")
        .expect("the first span's event should be collected");
    let bounded_payload = bounded
        .metadata()
        .key_values
        .get("span.0.payload")
        .expect("the recorded span field should be merged");
    assert_eq!(bounded_payload.len(), MAX_VALUE_BYTES);
    assert!(bounded_payload.ends_with(TRUNCATION_MARKER));

    let replaced = records
        .iter()
        .find(|record| record.message() == "replaced update")
        .expect("the second span's event should be collected");
    assert_eq!(
        replaced
            .metadata()
            .key_values
            .get("span.0.payload")
            .map(String::as_str),
        Some("final"),
        "a later span update must replace the retained value"
    );
}

#[rstest]
#[serial]
fn an_explicit_root_event_ignores_the_entered_span() {
    let logger_name = "tracing.limits.root";
    let records = run_bridged_event_test(logger_name, || {
        let span =
            tracing::info_span!(target: "tracing.limits.root", "outer", request_id = "req-1");
        let _guard = span.enter();
        tracing::info!(target: "tracing.limits.root", parent: None, "rooted");
    })
    .expect("explicit-root event should succeed");

    let record = only_record(&records);
    assert_eq!(record.message(), "rooted");
    assert!(
        record
            .metadata()
            .key_values
            .keys()
            .all(|key| !key.starts_with("span.")),
        "an event with an explicit root must not inherit entered span metadata"
    );
}

#[rstest]
#[serial]
fn span_update_accumulation_stops_at_the_aggregate_payload() {
    let logger_name = "tracing.limits.accumulate";
    let value = "z".repeat(1_000);
    let records = run_bridged_event_test(logger_name, || {
        let span = tracing::info_span!(
            target: "tracing.limits.accumulate",
            "accumulated",
            f00 = tracing::field::Empty,
            f01 = tracing::field::Empty,
            f02 = tracing::field::Empty,
            f03 = tracing::field::Empty,
            f04 = tracing::field::Empty,
            f05 = tracing::field::Empty,
            f06 = tracing::field::Empty,
            f07 = tracing::field::Empty,
            f08 = tracing::field::Empty,
            f09 = tracing::field::Empty,
            f10 = tracing::field::Empty,
            f11 = tracing::field::Empty,
            f12 = tracing::field::Empty,
            f13 = tracing::field::Empty,
            f14 = tracing::field::Empty,
            f15 = tracing::field::Empty,
            f16 = tracing::field::Empty
        );
        for name in [
            "f00", "f01", "f02", "f03", "f04", "f05", "f06", "f07", "f08", "f09", "f10", "f11",
            "f12", "f13", "f14", "f15", "f16",
        ] {
            span.record(name, value.as_str());
        }
        let _guard = span.enter();
        tracing::info!(target: "tracing.limits.accumulate", "accumulated event");
    })
    .expect("accumulating span event should succeed");

    let key_values = &only_record(&records).metadata().key_values;
    for index in 0..16 {
        assert_eq!(
            key_values
                .get(&format!("span.0.f{index:02}"))
                .map(String::len),
            Some(1_000),
            "the first sixteen updates must be retained in full"
        );
    }
    let last = key_values
        .get("span.0.f16")
        .expect("the boundary update should be retained in capped form");
    assert!(
        last.len() < 1_000 && last.ends_with(TRUNCATION_MARKER),
        "the boundary update must be truncated, got {} bytes",
        last.len()
    );
    let total: usize = key_values
        .iter()
        .map(|(key, value)| key.len() + value.len())
        .sum();
    assert!(
        total <= MAX_TOTAL_BYTES,
        "span accumulation and merging must stay within the aggregate, got {total} bytes"
    );
}

#[test]
fn the_documented_limits_stay_consistent() {
    // The bridge shares these numbers with structured context; pinning the
    // relationship makes an accidental divergence a test failure rather than a
    // documentation drift.
    assert_eq!(MAX_CONTEXT_KEYS, 64);
    assert_eq!(MAX_KEY_BYTES, 64);
    assert_eq!(MAX_VALUE_BYTES, 1_024);
    assert_eq!(MAX_TOTAL_BYTES, 16 * 1_024);
    assert_eq!(MAX_SPAN_DEPTH, 16);
    assert_eq!(MAX_TRACING_MESSAGE_BYTES, 16 * 1_024);
}
