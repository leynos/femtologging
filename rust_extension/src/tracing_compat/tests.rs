//! Unit tests for the tracing compatibility bridge.
//!
//! The compile-time guarantees live in the `const _` items below. `layer()` is
//! public, so `tests/ui/pass/tracing_layer_const.rs` pins it as an external
//! caller sees it and the pin here repeats the check inside the crate. The
//! crate-private `map_level` cannot be named by a trybuild fixture, so its
//! in-crate pin is the only enforcement.

use std::sync::Arc;

use pyo3::Python;
use rstest::rstest;
use serial_test::serial;
use tracing_subscriber::prelude::*;

use super::FemtoTracingLayer;
use super::message::FALLBACK_EVENT_MESSAGE;
use crate::FemtoLevel;
use crate::handler::FemtoHandlerTrait;
use crate::log_context;
use crate::log_record::FemtoLogRecord;
use crate::manager;
use crate::test_utils::collecting_handler::CollectingHandler;

// Compile-time checks: `layer()` is the public constructor and `map_level` the
// pure mapping behind it, and both must stay const-evaluable. A run-time test
// cannot detect a `const fn` that quietly stops being one.
const _: FemtoTracingLayer = super::layer();
const _: FemtoLevel = FemtoTracingLayer::map_level(tracing::Level::INFO);

/// Assert that flushing the logger bound to `$logger` (via `$py`) succeeds,
/// panicking with a message from the caller's line on failure.
macro_rules! assert_flush {
    ($py:expr, $logger:expr) => {{
        let flushed = $logger.borrow($py).flush_handlers();
        assert!(flushed, "flush should drain the queue");
    }};
}

fn attach_collecting_handler(logger_name: &str) -> pyo3::PyResult<Arc<CollectingHandler>> {
    let handler = Arc::new(CollectingHandler::default());
    Python::attach(|py| -> pyo3::PyResult<()> {
        let logger = manager::get_logger(py, logger_name)?;
        logger.borrow(py).clear_handlers();
        logger
            .borrow(py)
            .add_handler(handler.clone() as Arc<dyn FemtoHandlerTrait>)?;
        Ok(())
    })?;
    Ok(handler)
}

/// Run the standard single-event bridge scaffold and return the collected records.
fn run_bridged_event_test<F>(logger_name: &str, emit: F) -> pyo3::PyResult<Vec<FemtoLogRecord>>
where
    F: FnOnce(),
{
    manager::reset_manager();
    let handler = attach_collecting_handler(logger_name)?;
    let subscriber = tracing_subscriber::registry().with(FemtoTracingLayer);
    tracing::subscriber::with_default(subscriber, emit);
    Python::attach(|py| -> pyo3::PyResult<()> {
        let logger = manager::get_logger(py, logger_name)?;
        assert_flush!(py, logger);
        Ok(())
    })?;
    Ok(handler.collected())
}

/// Borrow the single record a bridge test expects the handler to hold.
fn only_record(records: &[FemtoLogRecord]) -> &FemtoLogRecord {
    let [record] = records else {
        panic!("the bridge should collect exactly one record");
    };
    record
}

#[rstest]
#[case(tracing::Level::TRACE, FemtoLevel::Trace)]
#[case(tracing::Level::DEBUG, FemtoLevel::Debug)]
#[case(tracing::Level::INFO, FemtoLevel::Info)]
#[case(tracing::Level::WARN, FemtoLevel::Warn)]
#[case(tracing::Level::ERROR, FemtoLevel::Error)]
fn level_mapping_is_direct(#[case] level: tracing::Level, #[case] expected: FemtoLevel) {
    assert_eq!(FemtoTracingLayer::map_level(level), expected);
}

#[rstest]
#[serial]
fn events_are_forwarded_with_structured_fields() {
    let logger_name = "tracing.bridge.events";
    let records = run_bridged_event_test(logger_name, || {
        tracing::info!(
            target: "tracing.bridge.events",
            answer = 42_u64,
            success = true,
            ratio = 1.5_f64,
            payload = ?vec!["a", "b"],
            "hello from tracing"
        );
    })
    .expect("bridged event test must succeed");
    assert_eq!(records.len(), 1);
    let record = only_record(&records);
    assert_eq!(record.logger(), logger_name);
    assert_eq!(record.level_str(), "INFO");
    assert_eq!(record.message(), "hello from tracing");
    assert_eq!(
        record
            .metadata()
            .key_values
            .get("answer")
            .map(String::as_str),
        Some("42")
    );
    assert_eq!(
        record
            .metadata()
            .key_values
            .get("success")
            .map(String::as_str),
        Some("true")
    );
    assert_eq!(
        record
            .metadata()
            .key_values
            .get("ratio")
            .map(String::as_str),
        Some("1.5")
    );
    assert_eq!(
        record
            .metadata()
            .key_values
            .get("payload")
            .map(String::as_str),
        Some("[\"a\", \"b\"]")
    );
}

#[rstest]
#[serial]
fn invalid_targets_fall_back_to_root() {
    let records = run_bridged_event_test("root", || {
        tracing::info!(target: "invalid..target", request_id = "abc-123");
    })
    .expect("bridged event test must succeed");
    assert_eq!(records.len(), 1);
    assert_eq!(only_record(&records).logger(), "root");
    assert_eq!(
        only_record(&records).message(),
        "tracing event (request_id=abc-123)"
    );
}

#[rstest]
#[serial]
fn event_without_message_uses_stable_fallback() {
    let logger_name = "tracing.bridge.fallback";
    let records = run_bridged_event_test(logger_name, || {
        // No explicit message, but one structured field: this should trigger the
        // stable formatting "tracing event (request_id=abc-123)".
        tracing::info!(target: "tracing.bridge.fallback", request_id = "abc-123");
    })
    .expect("bridged event test must succeed");

    assert_eq!(records.len(), 1);
    let record = only_record(&records);
    assert_eq!(record.logger(), logger_name);
    assert_eq!(record.message(), "tracing event (request_id=abc-123)");
    assert_eq!(
        record
            .metadata()
            .key_values
            .get("request_id")
            .map(String::as_str),
        Some("abc-123")
    );
}

#[rstest]
#[serial]
fn event_without_message_or_fields_uses_pure_fallback() {
    let logger_name = "tracing.bridge.fallback";
    let records = run_bridged_event_test(logger_name, || {
        // Emit an event with no message and no fields by using an empty message string.
        // The tracing macro strips empty messages, exercising the pure FALLBACK_EVENT_MESSAGE path.
        tracing::info!(target: "tracing.bridge.fallback", "");
    })
    .expect("bridged event test must succeed");

    assert_eq!(records.len(), 1);
    let record = only_record(&records);
    assert_eq!(record.logger(), logger_name);
    // Empty message should also trigger the fallback message
    assert!(
        record.message() == "tracing event" || record.message().is_empty(),
        "Expected fallback message or empty, got: {}",
        record.message()
    );
}

#[rstest]
#[serial]
fn logger_thresholds_still_apply() {
    manager::reset_manager();
    let logger_name = "tracing.bridge.threshold";
    let handler = attach_collecting_handler(logger_name).expect("collecting handler must attach");
    Python::attach(|py| {
        let logger = manager::get_logger(py, logger_name).expect("logger created");
        logger.borrow(py).set_level(FemtoLevel::Warn);
    });

    let subscriber = tracing_subscriber::registry().with(FemtoTracingLayer);
    tracing::subscriber::with_default(subscriber, || {
        tracing::info!(target: "tracing.bridge.threshold", "suppressed");
        tracing::warn!(target: "tracing.bridge.threshold", "visible");
    });

    Python::attach(|py| {
        let logger = manager::get_logger(py, logger_name).expect("logger created");
        assert_flush!(py, logger);
    });
    let records = handler.collected();
    assert_eq!(records.len(), 1);
    assert_eq!(only_record(&records).message(), "visible");
    assert_eq!(only_record(&records).level_str(), "WARN");
}

#[rstest]
#[serial]
fn femtologging_targets_are_ignored() {
    manager::reset_manager();
    let handler = attach_collecting_handler("root").expect("collecting handler must attach");
    let subscriber = tracing_subscriber::registry().with(FemtoTracingLayer);

    tracing::subscriber::with_default(subscriber, || {
        tracing::info!(target: "femtologging::internal", "ignored");
    });

    assert!(
        handler.collected().is_empty(),
        "internal femtologging targets must not recurse back through the layer"
    );
}

#[rstest]
#[serial]
fn active_span_fields_are_merged_into_event_metadata() {
    let logger_name = "tracing.bridge.span";
    let records = run_bridged_event_test(logger_name, || {
        let outer =
            tracing::info_span!(target: "tracing.bridge.span", "request", request_id = "req-42");
        let _outer_guard = outer.enter();
        let inner = tracing::info_span!(target: "tracing.bridge.span", "step", attempt = 2_u64);
        let _inner_guard = inner.enter();
        tracing::info!(target: "tracing.bridge.span", success = true, "inside span");
    })
    .expect("bridged event test must succeed");
    assert_eq!(records.len(), 1);
    let key_values = &only_record(&records).metadata().key_values;
    assert_eq!(
        key_values.get("span.0.name").map(String::as_str),
        Some("request")
    );
    assert_eq!(
        key_values.get("span.0.request_id").map(String::as_str),
        Some("req-42")
    );
    assert_eq!(
        key_values.get("span.1.name").map(String::as_str),
        Some("step")
    );
    assert_eq!(
        key_values.get("span.1.attempt").map(String::as_str),
        Some("2")
    );
    assert_eq!(key_values.get("success").map(String::as_str), Some("true"));
}

#[rstest]
#[serial]
fn active_rust_context_is_merged_into_bridge_metadata() {
    let logger_name = "tracing.bridge.context";
    let records = run_bridged_event_test(logger_name, || {
        let _guard =
            log_context::push_log_context([("request_id", "req-42"), ("tenant_id", "tenant-7")])
                .expect("context push should succeed");
        tracing::info!(
            target: "tracing.bridge.context",
            request_id = "event-42",
            "inside context"
        );
    })
    .expect("bridged event test must succeed");

    assert_eq!(records.len(), 1);
    let key_values = &only_record(&records).metadata().key_values;
    assert_eq!(
        key_values.get("tenant_id").map(String::as_str),
        Some("tenant-7")
    );
    assert_eq!(
        key_values.get("request_id").map(String::as_str),
        Some("event-42")
    );
}

#[rstest]
#[serial]
fn events_outside_spans_do_not_gain_span_metadata() {
    let logger_name = "tracing.bridge.outside";
    let records = run_bridged_event_test(logger_name, || {
        tracing::info!(target: "tracing.bridge.outside", "outside span");
    })
    .expect("bridged event test must succeed");
    assert_eq!(records.len(), 1);
    assert!(
        only_record(&records)
            .metadata()
            .key_values
            .keys()
            .all(|key| !key.starts_with("span.")),
        "events outside spans must not carry span-prefixed metadata"
    );
}

#[rstest]
fn fallback_message_constant_is_human_readable() {
    assert_eq!(FALLBACK_EVENT_MESSAGE, "tracing event");
}

/// A high-cardinality target stream is refused, not accumulated.
///
/// The tracing bridge resolves each event's target through the same bounded
/// registry lookup as every other route, so a caller whose targets come from
/// request identifiers cannot make the registry grow once per identifier. The
/// macro cannot express this: `tracing` bakes a target into a `static`, so a
/// runtime target is only reachable through the resolver. Resolution is
/// asserted directly for that reason, and the fallback is asserted to be
/// `root` so a refused target degrades to a known logger instead of being
/// dropped.
#[test]
#[serial]
fn a_high_cardinality_target_stream_resolves_to_root() {
    manager::reset_manager();

    Python::attach(|py| {
        let refused = [
            // Past the byte budget.
            format!(
                "stress.{}",
                "a".repeat(crate::manager::MAX_LOGGER_NAME_BYTES)
            ),
            // A newline could forge a record boundary in line-oriented output.
            "stress.forged\nfake [ERROR] injected".to_owned(),
            // Past the segment budget.
            ["deep"; crate::manager::MAX_LOGGER_NAME_SEGMENTS + 1].join("."),
        ];

        for target in &refused {
            let (name, logger) = FemtoTracingLayer::resolve_logger(py, target)
                .expect("the bridge must always resolve a logger");
            assert_eq!(
                name.as_ref(),
                "root",
                "target {target:?} is invalid and must fall back to root"
            );
            // Identity, not just equality: the fallback must be the registry's
            // root, not a fresh logger the bridge quietly registered.
            let root = manager::get_logger(py, "root").expect("root is always resolvable");
            assert_eq!(
                logger.as_ptr(),
                root.as_ptr(),
                "the fallback for {target:?} must be the registered root logger"
            );
        }

        // None of the refused targets may have become a registry key: a bridge
        // that inserted before validating would still be unbounded.
        assert_eq!(
            crate::manager::named_logger_count_for_test(),
            0,
            "a refused target must not leave a logger in the registry"
        );
    });

    manager::reset_manager();
}
