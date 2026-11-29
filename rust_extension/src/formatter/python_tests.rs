//! Unit tests for the Python formatter's payload conversion.
//!
//! `record_to_dict` and `exception_payload_to_py` in the parent `python` module
//! hand a Python callable a mapping. Python dicts preserve insertion order and
//! a caller may iterate them, so the key order is part of the payload contract
//! rather than an implementation detail. These tests pin that order after the
//! exception conversion was split into helpers, so an extraction that reorders
//! the writes fails here instead of reaching a caller. The record-conversion
//! helpers are covered beside it, including the pre-epoch timestamp floor.

use std::collections::BTreeMap;
use std::time::{Duration, UNIX_EPOCH};

use pyo3::{
    prelude::*,
    types::{PyDict, PyList},
};

use super::{exception_payload_to_py, key_values_to_dict, unix_seconds};
use crate::exception_schema::{ExceptionPayload, PayloadTruncation, StackFrame};
use crate::log_record::RecordMetadata;

/// Build a payload that carries every optional field the conversion can emit.
fn full_payload() -> ExceptionPayload {
    let mut payload = ExceptionPayload::new("ExceptionGroup", "two errors");
    payload.module = Some("myapp.errors".to_owned());
    payload.args_repr = vec!["'a'".to_owned()];
    payload.notes = vec!["check the input".to_owned()];
    payload.frames.push(StackFrame::new("app.py", 7, "run"));
    payload.cause = Some(Box::new(ExceptionPayload::new("KeyError", "cause")));
    payload.context = Some(Box::new(ExceptionPayload::new("OSError", "context")));
    payload.suppress_context = true;
    payload.exceptions = vec![ExceptionPayload::new("ValueError", "first")];
    payload
}

#[test]
fn the_exception_payload_keeps_its_historical_key_order() {
    Python::attach(|py| {
        let dict = exception_payload_to_py(py, &full_payload()).expect("the payload must convert");
        let keys: Vec<String> = dict
            .bind(py)
            .cast::<PyDict>()
            .expect("the payload converts to a dict")
            .keys()
            .iter()
            .map(|key| key.extract::<String>().expect("keys are strings"))
            .collect();
        assert_eq!(
            keys,
            vec![
                "schema_version",
                "type_name",
                "message",
                "module",
                "args_repr",
                "notes",
                "frames",
                "cause",
                "context",
                "suppress_context",
                "exceptions",
            ],
            "splitting the conversion must not reorder the payload keys"
        );
    });
}

#[test]
fn unix_seconds_treats_pre_epoch_times_as_zero() {
    let metadata = RecordMetadata {
        timestamp: UNIX_EPOCH - Duration::from_secs(1),
        ..RecordMetadata::default()
    };
    assert_eq!(unix_seconds(&metadata), 0.0);
}

#[test]
fn key_values_to_dict_copies_structured_values() {
    Python::attach(|py| {
        let metadata = RecordMetadata {
            key_values: BTreeMap::from([("request_id".to_owned(), "abc".to_owned())]),
            ..RecordMetadata::default()
        };
        let dict = key_values_to_dict(py, &metadata.key_values).expect("build key-value dict");
        let request_id: String = dict
            .get_item("request_id")
            .expect("lookup")
            .expect("present")
            .extract()
            .expect("string value");
        assert_eq!(request_id, "abc");
    });
}

/// Convert `payload` and return its Python dict.
fn converted<'py>(py: Python<'py>, payload: &ExceptionPayload) -> Bound<'py, PyDict> {
    exception_payload_to_py(py, payload)
        .expect("the payload must convert")
        .bind(py)
        .cast::<PyDict>()
        .expect("the payload converts to a dict")
        .clone()
}

/// Return the string keys of `dict`, in insertion order.
fn keys_of(dict: &Bound<'_, PyDict>) -> Vec<String> {
    dict.keys()
        .iter()
        .map(|key| key.extract::<String>().expect("keys are strings"))
        .collect()
}

/// Return the nested dict stored under `key`.
fn child<'py>(dict: &Bound<'py, PyDict>, key: &str) -> Bound<'py, PyDict> {
    dict.get_item(key)
        .expect("lookup should not fail")
        .expect("key should be present")
        .cast::<PyDict>()
        .expect("value should be a dict")
        .clone()
}

#[test]
fn the_truncation_marker_follows_every_optional_field() {
    Python::attach(|py| {
        let mut payload = full_payload();
        payload.truncation = Some(PayloadTruncation {
            message_truncated: true,
            ..Default::default()
        });

        let dict = converted(py, &payload);

        assert_eq!(
            keys_of(&dict).last().map(String::as_str),
            Some("truncation"),
            "the marker must be written after the fields it describes"
        );
    });
}

#[test]
fn the_truncation_marker_keeps_its_field_order() {
    Python::attach(|py| {
        let mut payload = full_payload();
        payload.truncation = Some(PayloadTruncation {
            message_truncated: true,
            args_omitted: 1,
            args_truncated: true,
            notes_omitted: 1,
            notes_truncated: true,
            frames_omitted: 1,
            frames_omitted_is_lower_bound: true,
            cause_omitted: true,
            context_omitted: true,
            exceptions_omitted: 1,
            exceptions_omitted_is_lower_bound: true,
            members_truncated: true,
            failed_elements: 1,
            budget_exhausted: true,
        });

        let dict = converted(py, &payload);
        let marker = child(&dict, "truncation");

        assert_eq!(
            keys_of(&marker),
            vec![
                "message_truncated",
                "args_omitted",
                "args_truncated",
                "notes_omitted",
                "notes_truncated",
                "frames_omitted",
                "frames_omitted_is_lower_bound",
                "cause_omitted",
                "context_omitted",
                "exceptions_omitted",
                "exceptions_omitted_is_lower_bound",
                "members_truncated",
                "failed_elements",
                "budget_exhausted",
            ],
            "the marker fields keep one fixed order"
        );
    });
}

#[test]
fn an_empty_truncation_marker_is_omitted() {
    Python::attach(|py| {
        let mut payload = full_payload();
        payload.truncation = Some(PayloadTruncation::default());

        let dict = converted(py, &payload);

        assert!(
            dict.get_item("truncation")
                .expect("lookup should not fail")
                .is_none(),
            "an all-default marker adds no information"
        );
    });
}

#[test]
fn nested_payloads_convert_their_own_markers() {
    Python::attach(|py| {
        let mut payload = full_payload();
        payload.truncation = Some(PayloadTruncation {
            budget_exhausted: true,
            ..Default::default()
        });
        payload.cause = Some(Box::new(
            ExceptionPayload::new("KeyError", "cause").with_truncation(PayloadTruncation {
                cause_omitted: true,
                ..Default::default()
            }),
        ));
        payload.exceptions = vec![
            ExceptionPayload::new("ValueError", "first").with_truncation(PayloadTruncation {
                members_truncated: true,
                ..Default::default()
            }),
        ];

        let dict = converted(py, &payload);

        let root = child(&dict, "truncation");
        assert!(
            root.get_item("budget_exhausted")
                .expect("lookup should not fail")
                .is_some(),
            "the root marker must survive the conversion"
        );
        let cause = child(&dict, "cause");
        let cause_marker = child(&cause, "truncation");
        assert!(
            cause_marker
                .get_item("cause_omitted")
                .expect("lookup should not fail")
                .is_some(),
            "a nested cause must keep its own marker"
        );
        let members = dict
            .get_item("exceptions")
            .expect("lookup should not fail")
            .expect("the group members should be present")
            .cast::<PyList>()
            .expect("the group members are a list")
            .get_item(0)
            .expect("the first member should be present")
            .cast::<PyDict>()
            .expect("a member converts to a dict")
            .clone();
        let member_marker = child(&members, "truncation");
        assert!(
            member_marker
                .get_item("members_truncated")
                .expect("lookup should not fail")
                .is_some(),
            "a group member must keep its own marker"
        );
    });
}
