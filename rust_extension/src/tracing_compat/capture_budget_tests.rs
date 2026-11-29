//! Tests for the tracing capture budget.
//!
//! The budget is the decision point between "retain a bounded copy" and "omit
//! the field", so these cases pin the key-count, key-length and aggregate-byte
//! boundaries, replacement accounting, and the deliberate absence of a
//! reserved-name check (final logger admission owns that rule).

use super::{
    CaptureBudget, MAX_CONTEXT_KEYS, MAX_KEY_BYTES, MAX_TOTAL_BYTES, MAX_VALUE_BYTES,
    ReplacementAdmission,
};

#[test]
fn a_fresh_budget_offers_the_full_value_cap() {
    let mut budget = CaptureBudget::new();
    assert_eq!(
        budget.format_room("payload", None),
        Some(MAX_VALUE_BYTES),
        "a fresh budget must allow a full-size value"
    );
}

#[test]
fn a_key_over_the_length_limit_is_omitted() {
    let mut budget = CaptureBudget::new();
    let key = "k".repeat(MAX_KEY_BYTES + 1);
    assert_eq!(budget.format_room(&key, None), None);
}

#[test]
fn a_key_at_the_length_limit_is_admitted() {
    let mut budget = CaptureBudget::new();
    let key = "k".repeat(MAX_KEY_BYTES);
    assert!(budget.format_room(&key, None).is_some());
}

#[test]
fn a_new_key_beyond_the_key_count_is_omitted() {
    let mut budget = CaptureBudget::new();
    for index in 0..MAX_CONTEXT_KEYS {
        let key = format!("k{index}");
        let cap = budget
            .format_room(&key, None)
            .expect("the budget must admit keys up to its count limit");
        assert_eq!(cap, MAX_VALUE_BYTES);
        budget.admit(&key, 1, None);
    }

    assert_eq!(
        budget.format_room("overflow", None),
        None,
        "a new key past the count limit must be omitted"
    );
    assert!(
        budget.format_room("k0", Some(1)).is_some(),
        "replacing an existing key must not consume another slot"
    );
}

#[test]
fn the_aggregate_cap_truncates_then_omits() {
    let mut budget = CaptureBudget::new();
    let mut retained = 0;
    for index in 0..15 {
        let key = format!("k{index}");
        let cap = budget.format_room(&key, None).expect("value must fit");
        assert_eq!(cap, MAX_VALUE_BYTES);
        budget.admit(&key, cap, None);
        retained += key.len() + cap;
    }

    let remaining = MAX_TOTAL_BYTES - retained;
    let cap = budget
        .format_room("new", None)
        .expect("a partial value must still fit");
    assert_eq!(cap, remaining - "new".len());
    budget.admit("new", cap, None);

    assert_eq!(
        budget.format_room("tail", None),
        None,
        "an exhausted aggregate must omit the next field"
    );
    assert_eq!(budget.loss().omitted_fields, 1);
}

#[test]
fn replacing_a_value_frees_its_bytes() {
    let mut budget = CaptureBudget::new();
    let cap = budget.format_room("key", None).expect("value must fit");
    assert_eq!(cap, MAX_VALUE_BYTES);
    budget.admit("key", 1_000, None);

    let replacement_cap = budget
        .format_room("key", Some(1_000))
        .expect("a replacement must fit");
    assert_eq!(replacement_cap, MAX_VALUE_BYTES);
    budget.admit("key", 10, Some(1_000));

    assert_eq!(
        budget.total_bytes(),
        "key".len() + 10,
        "replacement must retain only the new value"
    );
}

#[test]
fn the_budget_does_not_apply_the_reserved_name_rule() {
    let mut budget = CaptureBudget::new();
    for reserved in ["message", "name", "logger", "key_values"] {
        assert!(
            budget.format_room(reserved, None).is_some(),
            "reserved-name rejection belongs to final logger admission, not capture"
        );
    }
}

#[test]
fn a_capture_with_no_loss_reports_none() {
    let mut budget = CaptureBudget::new();
    let cap = budget.format_room("key", None).expect("value must fit");
    budget.admit("key", cap, None);
    assert!(!budget.loss().is_loss());
}

#[test]
fn a_full_budget_still_accepts_a_short_replacement() {
    let mut budget = CaptureBudget::seeded(MAX_CONTEXT_KEYS, MAX_TOTAL_BYTES);
    assert_eq!(
        budget.admit_replacement("a", 1, Some(1)),
        ReplacementAdmission::Fits,
        "a one-byte replacement fits after freeing its own byte"
    );
    assert!(!budget.loss().is_loss());
}

#[test]
fn a_replacement_that_needs_truncation_is_capped() {
    let mut budget = CaptureBudget::seeded(1, MAX_TOTAL_BYTES - 2);
    // Freeing the one-byte previous value leaves room for three bytes.
    assert_eq!(
        budget.admit_replacement("a", 4, Some(1)),
        ReplacementAdmission::Capped(3)
    );
}

#[test]
fn a_replacement_without_marker_room_is_omitted() {
    let mut budget = CaptureBudget::seeded(1, MAX_TOTAL_BYTES - 1);
    // Freeing the one-byte previous value leaves two bytes: too few for the
    // three-byte marker, and the candidate does not fit in full.
    assert_eq!(
        budget.admit_replacement("a", 3, Some(1)),
        ReplacementAdmission::Omitted
    );
    assert_eq!(budget.loss().omitted_fields, 1);
}

#[test]
fn a_new_key_at_the_count_limit_is_omitted_by_admission() {
    let mut budget = CaptureBudget::seeded(MAX_CONTEXT_KEYS, 0);
    assert_eq!(
        budget.admit_replacement("new", 1, None),
        ReplacementAdmission::Omitted
    );
}

#[test]
fn an_over_long_key_is_omitted_by_admission() {
    let mut budget = CaptureBudget::seeded(0, 0);
    let key = "k".repeat(MAX_KEY_BYTES + 1);
    assert_eq!(
        budget.admit_replacement(&key, 1, None),
        ReplacementAdmission::Omitted
    );
}

#[test]
fn format_room_exposes_short_rooms_below_the_marker_width() {
    let mut budget = CaptureBudget::seeded(1, MAX_TOTAL_BYTES);
    assert_eq!(budget.format_room("a", Some(1)), Some(1));
    assert_eq!(budget.format_room("a", Some(0)), Some(0));
    assert_eq!(budget.format_room("a", Some(2)), Some(2));
    assert!(!budget.loss().is_loss());
}
