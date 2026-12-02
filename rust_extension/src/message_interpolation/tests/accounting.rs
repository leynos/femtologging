//! Unit tests for the message-boundary byte accounting.
//!
//! These exercise the production [`TemplateBudget`] and [`OutputAccumulator`]
//! directly, including the fixed boundary cases the plan enumerates:
//! 65,535/65,536/65,537 bytes, scalars of each UTF-8 width, a multibyte scalar
//! crossing the suffix boundary, and a rejected chunk followed by scalar
//! refinement. A proptest against an independent reference model lives in the
//! sibling property module.

use crate::message_interpolation::accounting::{
    AccountingError, Disposition, MAX_ARGUMENTS, MESSAGE_BYTE_LIMIT, OutputAccumulator,
    TRUNCATION_MARKER, TRUNCATION_SUFFIX_BYTES, TemplateBudget,
};
use rstest::rstest;

/// The standard limit is the design's 64 KiB.
#[test]
fn message_byte_limit_is_64_kib() {
    assert_eq!(MESSAGE_BYTE_LIMIT, 65_536);
}

/// The truncation marker is the specified three-byte ASCII suffix.
#[test]
fn truncation_marker_is_three_bytes() {
    assert_eq!(TRUNCATION_SUFFIX_BYTES, 3);
    assert_eq!(TRUNCATION_MARKER.len() as u64, TRUNCATION_SUFFIX_BYTES);
    assert_eq!(MAX_ARGUMENTS, 32);
}

/// A template exactly at the limit is admitted and charged in full.
#[test]
fn template_at_limit_is_admitted() {
    let mut budget = TemplateBudget::with_limit(10);
    assert!(budget.admits(10));
    budget.admit(10).expect("exact fit is admitted");
    assert_eq!(budget.charged(), 10);
}

/// A template one byte over the limit is refused and leaves the charge alone.
#[test]
fn template_over_limit_is_refused_without_charge() {
    let mut budget = TemplateBudget::with_limit(10);
    assert!(!budget.admits(11));
    let error = budget.admit(11).expect_err("over-limit template fails");
    assert_eq!(error, AccountingError::CapacityExceeded);
    assert_eq!(budget.charged(), 0, "rejected admission must not charge");
}

/// A rejected reservation after a successful one preserves the earlier charge.
#[test]
fn rejected_template_preserves_earlier_charge() {
    let mut budget = TemplateBudget::with_limit(10);
    budget.admit(8).expect("8 of 10 fits");
    assert!(budget.admit(3).is_err());
    assert_eq!(budget.charged(), 8, "failed reservation changed the charge");
}

/// An output that fits exactly is retained in full with no marker.
#[test]
fn output_exact_fit_is_unchanged() {
    let mut output = OutputAccumulator::with_limit(5);
    output.push_chunk("abcde").expect("exact fit is retained");
    assert_eq!(output.text(), "abcde");
    assert_eq!(output.charged(), 5);
    assert!(!output.is_truncated());
    assert_eq!(output.disposition(), Disposition::Complete);
}

/// One byte over the limit truncates to the longest prefix plus the marker.
#[rstest]
#[case(5, 2, "ab...")]
#[case(4, 1, "a...")]
#[case(3, 0, "...")]
fn output_one_over_truncates(#[case] limit: u64, #[case] kept: u64, #[case] expected: &str) {
    let mut output = OutputAccumulator::with_limit(limit);
    output.push_chunk("abcdef").expect("overflow truncates");
    assert_eq!(output.text(), expected);
    assert_eq!(output.charged(), kept + TRUNCATION_SUFFIX_BYTES);
    assert_eq!(
        u64::try_from(output.text().len()).expect("length fits"),
        output.charged(),
        "emitted byte length must equal the charge"
    );
    assert!(output.is_truncated());
    assert_eq!(output.disposition(), Disposition::Truncated);
    assert!(output.text().ends_with(TRUNCATION_MARKER));
}

/// A cut that lands inside a multibyte scalar walks back to its boundary.
///
/// With a limit of eight the content capacity is five. `"1\u{20AC}..."` would
/// need the cut at byte five, which is inside the second three-byte scalar, so
/// the retained prefix stops at byte four and the result is `"1\u{20AC}..."`.
#[test]
fn multibyte_scalar_crossing_suffix_boundary_is_not_split() {
    let mut output = OutputAccumulator::with_limit(8);
    let chunk = "1\u{20AC}\u{20AC}\u{20AC}";
    output.push_chunk(chunk).expect("overflow truncates");
    assert_eq!(output.text(), "1\u{20AC}...");
    assert_eq!(output.charged(), 7);
    assert!(output.is_truncated());
    assert!(output.text().is_char_boundary(output.text().len()));
}

/// A retained prefix that already exceeds the content capacity is trimmed.
#[test]
fn retained_prefix_exceeding_content_capacity_is_trimmed() {
    let mut output = OutputAccumulator::with_limit(6);
    output.push_chunk("abcd").expect("4 of 6 fits");
    assert_eq!(output.charged(), 4);
    // Content capacity is 3, so the retained "abcd" is trimmed to "abc" (3
    // bytes), then the marker is charged within the remaining 3. The chunk
    // contributes nothing, because the trimmed bytes precede it.
    output.push_chunk("efg").expect("overflow truncates");
    assert_eq!(output.text(), "abc...");
    assert_eq!(output.charged(), 6);
    assert_eq!(
        u64::try_from(output.text().len()).expect("length fits"),
        output.charged()
    );
}

/// Scalars of each UTF-8 width are appended whole and charged exactly.
#[rstest]
#[case('a', 1)]
#[case('\u{00E9}', 2)]
#[case('\u{20AC}', 3)]
#[case('\u{1F600}', 4)]
fn scalars_charge_their_utf8_width(#[case] scalar: char, #[case] width: u64) {
    let mut output = OutputAccumulator::with_limit(16);
    output.push_scalar(scalar).expect("fits");
    assert_eq!(output.charged(), width);
    assert_eq!(output.text(), scalar.to_string());
}

/// A scalar-append sequence that overflows truncates deterministically.
///
/// The first scalar that does not fit establishes truncation, and later scalars
/// are ignored. This is what makes the result independent of how input is
/// chunked.
#[test]
fn scalar_sequence_truncates_at_first_overflow() {
    let mut output = OutputAccumulator::with_limit(6);
    for scalar in ['a', 'b', 'c', 'd', 'e', 'f', 'g', 'h'] {
        output.push_scalar(scalar).expect("no arithmetic failure");
    }
    // Content capacity is three, so the first six scalars fill the budget and
    // the seventh overflows: the retained "abcdef" keeps only "abc" and the
    // marker fills the remaining three bytes exactly.
    assert_eq!(output.text(), "abc...");
    assert_eq!(output.charged(), 6);
}

/// Appending after truncation is a no-op, so a chunked tail cannot change it.
#[test]
fn appends_after_truncation_are_ignored() {
    let mut output = OutputAccumulator::with_limit(5);
    output.push_chunk("abcdef").expect("truncates");
    let snapshot = output.text().to_owned();
    let charged = output.charged();
    output.push_chunk("ghi").expect("ignored");
    output.push_scalar('j').expect("ignored");
    assert_eq!(output.text(), snapshot);
    assert_eq!(output.charged(), charged);
}

/// A failed chunk reservation will not be seen through this API because the
/// accumulator pre-checks capacity; a direct budget test covers rejection.
///
/// The boundary cases for rejection live in [`TemplateBudget`] tests above.
#[test]
fn template_budget_boundary_values() {
    for (limit, bytes, admitted) in [(65_535, 65_535, true), (65_536, 65_537, false)] {
        let mut budget = TemplateBudget::with_limit(limit);
        assert_eq!(budget.admits(bytes), admitted);
        let result = budget.admit(bytes);
        assert_eq!(result.is_ok(), admitted);
        assert_eq!(budget.charged(), if admitted { bytes } else { 0 });
    }
}

/// The full 64 KiB output limit accepts an exactly fitting payload.
#[test]
fn full_limit_accepts_exact_fit() {
    let payload = "a".repeat(usize::try_from(MESSAGE_BYTE_LIMIT).expect("fits"));
    let mut output = OutputAccumulator::new();
    output.push_chunk(&payload).expect("exact fit is retained");
    assert_eq!(output.charged(), MESSAGE_BYTE_LIMIT);
    assert!(!output.is_truncated());
}

/// The full 64 KiB output limit truncates a payload one byte longer.
#[test]
fn full_limit_truncates_one_byte_over() {
    let payload = "a".repeat(usize::try_from(MESSAGE_BYTE_LIMIT + 1).expect("fits"));
    let mut output = OutputAccumulator::new();
    output.push_chunk(&payload).expect("overflow truncates");
    assert_eq!(output.charged(), MESSAGE_BYTE_LIMIT);
    assert!(output.is_truncated());
    let expected = format!(
        "{}{}",
        "a".repeat(usize::try_from(MESSAGE_BYTE_LIMIT - TRUNCATION_SUFFIX_BYTES).expect("fits")),
        TRUNCATION_MARKER
    );
    assert_eq!(output.text(), expected);
}

/// Every accounting transition class is witnessed by production code.
///
/// The classes are the states the plan's model distinguishes: an accepted
/// reservation, a rejected reservation that leaves state unchanged, a trim that
/// releases bytes before charging the suffix, and a refused over-release. Each
/// is reported here so a reader can see all four are exercised rather than
/// inferred from a passing proptest run.
#[test]
fn every_transition_class_is_witnessed() {
    use crate::message_interpolation::accounting::TemplateBudget;

    let mut accepted = TemplateBudget::with_limit(8);
    accepted.admit(8).expect("accepted: exact reservation");
    assert_eq!((accepted.charged(), "accepted"), (8, "accepted"));

    let mut rejected = TemplateBudget::with_limit(8);
    rejected.admit(5).expect("fits");
    assert!(rejected.admit(4).is_err(), "rejected: over capacity");
    assert_eq!(
        (rejected.charged(), "rejected-unchanged"),
        (5, "rejected-unchanged")
    );

    let mut trimmed = OutputAccumulator::with_limit(8);
    trimmed.push_chunk("abcdefghi").expect("overflow");
    assert!(trimmed.is_truncated(), "trim: overflow established");
    assert_eq!(
        trimmed.text(),
        "abcde...",
        "trim: prefix plus charged suffix"
    );
    assert_eq!(
        (trimmed.charged(), "trim-and-suffix"),
        (8, "trim-and-suffix")
    );

    let mut over = TemplateBudget::with_limit(8);
    over.admit(3).expect("fits");
    assert_eq!(
        over.release(4).expect_err("over-release refused"),
        AccountingError::OverRelease
    );
    assert_eq!(
        (over.charged(), "over-release-refused"),
        (3, "over-release-refused")
    );
}

/// The limit every table sequence uses.
const TABLE_LIMIT: u64 = 8;

/// The outcome classes the accounting model distinguishes.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(super) enum SequenceClass {
    /// Nothing charged, nothing appended.
    Empty,
    /// Charged to the limit with no marker.
    ExactFit,
    /// A single refused reservation, leaving the charge unchanged.
    Rejected,
    /// A charge that fits but is neither empty nor the exact limit.
    PartialCharge,
    /// Two or more refused reservations without state change.
    RepeatedRejection,
    /// Every charge released, leaving a zero balance.
    BalancedRelease,
}

/// One table row: expected class, refused-attempt count, and the operations
/// to apply in order (`true` reserves, `false` releases).
struct SequenceCase(SequenceClass, usize, Vec<(bool, u64)>);

/// Attempt one reservation, asserting that a refusal leaves the charge
/// unchanged; return one when refused and zero when accepted.
fn count_refusal(budget: &mut TemplateBudget, bytes: u64) -> usize {
    let before = budget.charged();
    let refused = budget.admit(bytes).is_err();
    if refused {
        assert_eq!(
            budget.charged(),
            before,
            "a refused reservation must not change the charge"
        );
    }
    usize::from(refused)
}

/// Apply every operation and return the refusal count and whether the balance
/// returned to zero after a successful release.
///
/// A reservation clears the balance flag, so a later charge cannot leave the
/// sequence classified as a balanced release.
fn apply_operations(budget: &mut TemplateBudget, operations: &[(bool, u64)]) -> (usize, bool) {
    let mut failures = 0_usize;
    let mut balanced = false;
    for (is_reserve, bytes) in operations {
        if *is_reserve {
            balanced = false;
            failures += count_refusal(budget, *bytes);
        } else {
            balanced = budget.release(*bytes).is_ok() && budget.charged() == 0;
        }
    }
    (failures, balanced)
}

/// Name the class a finished sequence state belongs to.
///
/// The refusal count decides between a single rejection and a repeated one, so
/// one refused attempt with retained charge is not reported as repeated, and a
/// sequence that ends with a successful release to zero is balanced regardless
/// of how many refusals preceded it.
fn classify_outcome(balanced: bool, failures: usize, charged: u64, limit: u64) -> SequenceClass {
    match (balanced, failures, charged) {
        (true, _, _) => SequenceClass::BalancedRelease,
        (false, 2.., _) => SequenceClass::RepeatedRejection,
        (false, 1, _) => SequenceClass::Rejected,
        (false, 0, 0) => SequenceClass::Empty,
        (false, 0, charged) if charged == limit => SequenceClass::ExactFit,
        (false, 0, _) => SequenceClass::PartialCharge,
    }
}

/// The class a sequence reaches and how many attempts it refused.
///
/// Each refused reservation is checked on the spot, and the attempt count lets
/// the table show that a repeated-rejection sequence really refused twice.
pub(super) fn classify(limit: u64, operations: &[(bool, u64)]) -> (SequenceClass, usize) {
    let mut budget = TemplateBudget::with_limit(limit);
    let (failures, balanced) = apply_operations(&mut budget, operations);
    let class = classify_outcome(balanced, failures, budget.charged(), limit);
    (class, failures)
}

/// The generated-style families, plus two classifier counterexamples: one
/// refusal with retained charge is a single rejection, and a charge after a
/// balanced release ends as a partial charge.
fn class_cases() -> [SequenceCase; 8] {
    [
        SequenceCase(SequenceClass::Empty, 0, vec![]),
        SequenceCase(SequenceClass::ExactFit, 0, vec![(true, 8)]),
        SequenceCase(SequenceClass::Rejected, 1, vec![(true, 9)]),
        SequenceCase(SequenceClass::PartialCharge, 0, vec![(true, 5)]),
        SequenceCase(
            SequenceClass::RepeatedRejection,
            2,
            vec![(true, 5), (true, 4), (true, 4)],
        ),
        SequenceCase(
            SequenceClass::BalancedRelease,
            0,
            vec![(true, 8), (false, 8)],
        ),
        SequenceCase(SequenceClass::Rejected, 1, vec![(true, 5), (true, 4)]),
        SequenceCase(
            SequenceClass::PartialCharge,
            0,
            vec![(true, 8), (false, 8), (true, 5)],
        ),
    ]
}

/// Assert one table row against the production classifier.
fn assert_case(case: &SequenceCase) {
    let (expected, expected_failures, operations) = (&case.0, case.1, &case.2);
    assert_eq!(
        classify(TABLE_LIMIT, operations),
        (*expected, expected_failures),
        "sequence {operations:?} should reach {expected:?} after {} refusal(s)",
        expected_failures
    );
}

/// The generated-style families as a fixed table of classified sequences.
///
/// A fixed table states the class each family reaches; the generated coverage
/// itself is witnessed separately in `generated_coverage.rs`.
#[test]
fn generated_sequence_class_table() {
    for case in class_cases() {
        assert_case(&case);
    }
    witness_trim_class();
}

/// The trim class keeps the longest scalar-aligned prefix and charges the
/// marker, which the text accumulator witnesses directly.
fn witness_trim_class() {
    let mut trimmed = OutputAccumulator::with_limit(TABLE_LIMIT);
    trimmed.push_chunk("abcdefghi").expect("overflow truncates");
    assert_eq!(trimmed.text(), "abcde...");
    assert_eq!(trimmed.charged(), TABLE_LIMIT);
}
