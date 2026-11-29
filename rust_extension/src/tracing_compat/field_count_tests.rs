//! Bridge regression test for the capture key-count boundary.
//!
//! The capture budget admits at most 64 distinct keys. This event declares 65
//! and asserts that the final field is omitted while the record is still
//! delivered, so the key-count limit is enforced through the real bridge.

use rstest::rstest;
use serial_test::serial;

use super::test_support::{only_record, run_bridged_event_test};

#[rstest]
#[serial]
fn a_sixty_fifth_field_is_omitted() {
    let logger_name = "tracing.limits.keys";
    let records = run_bridged_event_test(logger_name, || {
        tracing::info!(
            target: "tracing.limits.keys",
            field00 = "a",
            field01 = "a",
            field02 = "a",
            field03 = "a",
            field04 = "a",
            field05 = "a",
            field06 = "a",
            field07 = "a",
            field08 = "a",
            field09 = "a",
            field10 = "a",
            field11 = "a",
            field12 = "a",
            field13 = "a",
            field14 = "a",
            field15 = "a",
            field16 = "a",
            field17 = "a",
            field18 = "a",
            field19 = "a",
            field20 = "a",
            field21 = "a",
            field22 = "a",
            field23 = "a",
            field24 = "a",
            field25 = "a",
            field26 = "a",
            field27 = "a",
            field28 = "a",
            field29 = "a",
            field30 = "a",
            field31 = "a",
            field32 = "a",
            field33 = "a",
            field34 = "a",
            field35 = "a",
            field36 = "a",
            field37 = "a",
            field38 = "a",
            field39 = "a",
            field40 = "a",
            field41 = "a",
            field42 = "a",
            field43 = "a",
            field44 = "a",
            field45 = "a",
            field46 = "a",
            field47 = "a",
            field48 = "a",
            field49 = "a",
            field50 = "a",
            field51 = "a",
            field52 = "a",
            field53 = "a",
            field54 = "a",
            field55 = "a",
            field56 = "a",
            field57 = "a",
            field58 = "a",
            field59 = "a",
            field60 = "a",
            field61 = "a",
            field62 = "a",
            field63 = "a",
            field64 = "a",
            "many fields"
        );
    })
    .expect("sixty-five-field event should succeed");

    let key_values = &only_record(&records).metadata().key_values;
    assert_eq!(key_values.len(), 64, "the capture budget admits 64 keys");
    assert!(key_values.contains_key("field00"));
    assert!(
        !key_values.contains_key("field64"),
        "the sixty-fifth field must be omitted"
    );
}
