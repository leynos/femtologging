//! Snapshot tests for bounded materialization output and counters.
//!
//! Each snapshot records the retained text, its charge, and its disposition for
//! a short injected limit, so the marker and the byte counts stay visible in
//! the review diff. A 64 KiB blob would hide both; the limit is small on
//! purpose and the arithmetic is asserted directly alongside the snapshot.

use insta::assert_snapshot;

use crate::message_interpolation::accounting::{
    OutputAccumulator, TRUNCATION_MARKER, TRUNCATION_SUFFIX_BYTES,
};

/// Render one accumulator state as the snapshot's stable text.
fn describe(accumulator: &OutputAccumulator) -> String {
    format!(
        "text={:?}\ncharge={}\ndisposition={:?}\ntruncated={}",
        accumulator.text(),
        accumulator.charged(),
        accumulator.disposition(),
        accumulator.is_truncated(),
    )
}

/// An exactly fitting result keeps every byte and gains no marker.
#[test]
fn exact_fit_snapshot() {
    let mut accumulator = OutputAccumulator::with_limit(8);
    accumulator.push_chunk("abcdefgh").expect("exact fit");
    assert_eq!(accumulator.charged(), 8);
    assert!(!accumulator.text().ends_with(TRUNCATION_MARKER));
    assert_snapshot!("exact_fit", describe(&accumulator));
}

/// One byte over the limit keeps the longest prefix plus the marker.
#[test]
fn one_byte_over_snapshot() {
    let mut accumulator = OutputAccumulator::with_limit(8);
    accumulator.push_chunk("abcdefghi").expect("overflow");
    assert_eq!(accumulator.text(), "abcde...");
    assert_eq!(
        accumulator.charged(),
        5 + TRUNCATION_SUFFIX_BYTES,
        "charge must cover the retained prefix and the marker"
    );
    assert_snapshot!("one_byte_over", describe(&accumulator));
}

/// A multibyte scalar at the cut keeps the result on a scalar boundary.
#[test]
fn multibyte_cut_snapshot() {
    let mut accumulator = OutputAccumulator::with_limit(8);
    // Four three-byte scalars: the content capacity is five, so the cut falls
    // inside the second scalar and walks back to one scalar (three bytes).
    accumulator.push_chunk("€€€€").expect("overflow");
    assert_eq!(accumulator.text(), "€...");
    assert_eq!(accumulator.charged(), 6);
    assert!(
        accumulator
            .text()
            .is_char_boundary(accumulator.text().len())
    );
    assert_snapshot!("multibyte_cut", describe(&accumulator));
}

/// A template exactly at its limit is admitted and charged in full.
#[test]
fn template_admitted_snapshot() {
    use crate::message_interpolation::accounting::TemplateBudget;

    let mut budget = TemplateBudget::with_limit(6);
    budget.admit(6).expect("exact fit is admitted");
    let described = format!("charge={}", budget.charged());
    assert_eq!(budget.charged(), 6);
    assert_snapshot!("template_admitted", described);
}
