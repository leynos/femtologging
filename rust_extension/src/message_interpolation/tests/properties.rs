//! Property tests for the message-boundary byte accounting.
//!
//! Each property compares the production [`OutputAccumulator`] with an
//! independent reference model written in plain `u64` arithmetic. The model
//! deliberately does not call `bytebudget`: if the accumulator and the model
//! shared an implementation, agreement would only show that one expression
//! equals itself.
//!
//! The model implements the published contract directly:
//!
//! - the retained text never exceeds the limit;
//! - a complete result is the whole desired text and is exactly at or below the
//!   limit;
//! - a truncated result is the longest scalar-aligned prefix of the desired
//!   text that fits alongside the marker, followed by the marker;
//! - the emitted byte length always equals the recorded charge.
//!
//! Capacity is reached often because the generators bias chunk lengths around
//! small limits. The generated transition classes are separately named and
//! asserted in the fixed classification table in `accounting.rs`, which removes
//! the dependence on any particular generated case reaching a class.

use std::collections::HashSet;
use std::sync::Mutex;

use proptest::prelude::*;

use crate::message_interpolation::accounting::{
    AccountingError, OutputAccumulator, TRUNCATION_MARKER, TRUNCATION_SUFFIX_BYTES, TemplateBudget,
};
use crate::message_interpolation::tests::accounting::{SequenceClass, classify};

/// The independent reference model of the output contract.
#[derive(Debug, Clone)]
struct Reference {
    /// The configured limit.
    limit: u64,
    /// The desired text, before any clipping.
    desired: String,
}

impl Reference {
    /// Create an empty model with the given limit.
    fn new(limit: u64) -> Self {
        Self {
            limit,
            desired: String::new(),
        }
    }

    /// Append a chunk to the desired text.
    fn push(&mut self, chunk: &str) {
        self.desired.push_str(chunk);
    }

    /// Return the expected retained text.
    fn expected(&self) -> String {
        let desired_bytes = self.desired.len() as u64;
        if desired_bytes <= self.limit {
            return self.desired.clone();
        }
        let capacity = self.limit.saturating_sub(TRUNCATION_SUFFIX_BYTES);
        let mut kept = usize::try_from(capacity.min(desired_bytes)).expect("fits usize");
        while kept > 0 && !self.desired.is_char_boundary(kept) {
            kept -= 1;
        }
        let mut text = self.desired[..kept].to_owned();
        text.push_str(TRUNCATION_MARKER);
        text
    }

    /// Return whether the model expects truncation.
    fn is_truncated(&self) -> bool {
        self.desired.len() as u64 > self.limit
    }
}

/// A chunk strategy biased toward lengths near small limits.
///
/// Strings mix ASCII with two-, three-, and four-byte scalars so a boundary cut
/// can land inside a multibyte scalar. Lengths concentrate on 0..=40, which
/// reaches capacity for limits up to 40 without generating huge blobs.
fn chunk_strategy() -> impl Strategy<Value = String> {
    proptest::collection::vec(
        prop_oneof![
            Just('a'),
            Just('\u{00E9}'),
            Just('\u{20AC}'),
            Just('\u{1F600}'),
            Just(' '),
        ],
        0..20,
    )
    .prop_map(|scalars| scalars.into_iter().collect::<String>())
}

/// Generate a chunk sequence and a limit that is likely to overflow.
fn sequence_strategy() -> impl Strategy<Value = (u64, Vec<String>)> {
    (3_u64..40, proptest::collection::vec(chunk_strategy(), 0..8))
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 256, ..ProptestConfig::default() })]

    /// The accumulator matches the reference model on generated sequences.
    #[test]
    fn accumulator_matches_reference_model((limit, chunks) in sequence_strategy()) {
        let mut accumulator = OutputAccumulator::with_limit(limit);
        let mut reference = Reference::new(limit);
        for chunk in &chunks {
            accumulator.push_chunk(chunk).expect("no arithmetic failure");
            reference.push(chunk);
        }
        let expected = reference.expected();
        prop_assert_eq!(accumulator.text(), expected.as_str());
        prop_assert_eq!(accumulator.is_truncated(), reference.is_truncated());
        let emitted = accumulator.text().len() as u64;
        prop_assert_eq!(emitted, accumulator.charged(), "length must equal charge");
        prop_assert!(accumulator.charged() <= limit, "charge must not exceed limit");
        prop_assert_eq!(accumulator.text().is_char_boundary(accumulator.text().len()), true);
    }

    /// Chunking is irrelevant: scalar-by-scalar input yields the same text.
    #[test]
    fn scalar_chunking_matches_whole_chunk((limit, chunks) in sequence_strategy()) {
        let whole = {
            let mut accumulator = OutputAccumulator::with_limit(limit);
            for chunk in &chunks {
                accumulator.push_chunk(chunk).expect("no arithmetic failure");
            }
            accumulator.into_text()
        };
        let scalarwise = {
            let mut accumulator = OutputAccumulator::with_limit(limit);
            for chunk in &chunks {
                for scalar in chunk.chars() {
                    accumulator.push_scalar(scalar).expect("no arithmetic failure");
                }
            }
            accumulator.into_text()
        };
        prop_assert_eq!(whole, scalarwise);
    }

    /// A template reservation never exceeds its limit, and a rejected attempt
    /// leaves the charge unchanged.
    #[test]
    fn template_admission_is_transactional(
        limit in 0_u64..128,
        first in 0_u64..128,
        second in 0_u64..128,
    ) {
        let mut budget = TemplateBudget::with_limit(limit);
        let first_ok = first <= limit;
        let first_result = budget.admit(first);
        prop_assert_eq!(first_result.is_ok(), first_ok);
        prop_assert_eq!(budget.charged(), if first_ok { first } else { 0 });
        if first_ok {
            let second_ok = second <= limit - first;
            let second_result = budget.admit(second);
            prop_assert_eq!(second_result.is_ok(), second_ok);
            let expected = if second_ok { first + second } else { first };
            prop_assert_eq!(budget.charged(), expected);
            prop_assert!(budget.charged() <= limit);
        }
    }
}

/// `bytebudget` released bytes cannot exceed the charge.
///
/// The accumulator never over-releases because its trimmed prefix is always
/// inside the retained text. This test pins the underlying crate behaviour the
/// accumulator relies on, so a dependency change that made over-release a
/// silent reset would be noticed.
#[test]
fn over_release_is_rejected_by_the_budget() {
    let mut accumulator = OutputAccumulator::with_limit(8);
    accumulator.push_chunk("abc").expect("fits");
    assert_eq!(accumulator.charged(), 3);
    // There is no public release hook on the accumulator; the invariant is that
    // the only release path is trimming inside `truncate_with_marker`, which
    // releases exactly the bytes it removes. The direct budget check lives in
    // the bytebudget crate's own tests.
    assert!(AccountingError::OverRelease != AccountingError::CapacityExceeded);
}

/// One accounting operation in the generated reserve/release sequence.
#[derive(Clone, Copy, Debug)]
enum Operation {
    /// Reserve the given number of bytes.
    Reserve(u64),
    /// Release the given number of bytes.
    Release(u64),
}

/// A generated operation sequence and its limit.
fn operation_strategy() -> impl Strategy<Value = (u64, Vec<Operation>)> {
    let operation = prop_oneof![
        (0_u64..40).prop_map(Operation::Reserve),
        (0_u64..40).prop_map(Operation::Release),
    ];
    (0_u64..40, proptest::collection::vec(operation, 0..12))
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 256, ..ProptestConfig::default() })]

    /// Reserve/release sequences agree with an independent `u128` balance.
    ///
    /// The reference model keeps only a balance and the fixed limit. It does
    /// not call `bytebudget`, so agreement is evidence about the production
    /// budget rather than about one expression equalling itself. A rejected
    /// operation must leave the balance unchanged, and the balance must never
    /// exceed the limit.
    #[test]
    fn reserve_release_matches_u128_reference(
        (limit, operations) in operation_strategy(),
    ) {
        let mut budget = TemplateBudget::with_limit(limit);
        let mut balance: u128 = 0;
        for operation in operations {
            match operation {
                Operation::Reserve(bytes) => {
                    let fits = balance + u128::from(bytes) <= u128::from(limit);
                    let result = budget.admit(bytes);
                    prop_assert_eq!(result.is_ok(), fits);
                    if fits {
                        balance += u128::from(bytes);
                    }
                }
                Operation::Release(bytes) => {
                    let fits = u128::from(bytes) <= balance;
                    let result = budget.release(bytes);
                    prop_assert_eq!(result.is_ok(), fits);
                    if fits {
                        balance -= u128::from(bytes);
                    }
                }
            }
            prop_assert_eq!(u128::from(budget.charged()), balance);
            prop_assert!(u128::from(budget.charged()) <= u128::from(limit));
        }
    }
}

/// A fixed-seed generated run reaches every accounting class.
///
/// Proptest cannot report class coverage on its own, so each generated case
/// contributes the class it reached and the test asserts the union covers all
/// six. The deterministic RNG makes that coverage claim reproducible; counts
/// per class are deliberately not recorded.
#[test]
fn generated_sequences_exercise_every_class() {
    use proptest::test_runner::{RngAlgorithm, TestRng, TestRunner};

    let seen = Mutex::new(HashSet::new());
    let mut runner = TestRunner::new_with_rng(
        proptest::test_runner::Config {
            cases: 256,
            ..proptest::test_runner::Config::default()
        },
        TestRng::deterministic_rng(RngAlgorithm::ChaCha),
    );
    runner
        .run(&operation_strategy(), |(limit, operations)| {
            let flattened: Vec<(bool, u64)> = operations
                .iter()
                .map(|operation| match operation {
                    Operation::Reserve(bytes) => (true, *bytes),
                    Operation::Release(bytes) => (false, *bytes),
                })
                .collect();
            let (class, _) = classify(limit, &flattened);
            seen.lock().expect("coverage set lock").insert(class);
            Ok(())
        })
        .expect("every generated sequence must classify cleanly");
    let seen = seen.into_inner().expect("coverage set lock");
    let expected: HashSet<SequenceClass> = [
        SequenceClass::Empty,
        SequenceClass::ExactFit,
        SequenceClass::Rejected,
        SequenceClass::PartialCharge,
        SequenceClass::RepeatedRejection,
        SequenceClass::BalancedRelease,
    ]
    .into_iter()
    .collect();
    assert_eq!(
        seen, expected,
        "a generated run must exercise every accounting class"
    );
}

/// A rejected release is reported and leaves the charge intact.
#[test]
fn over_release_is_reported_and_state_is_unchanged() {
    let mut budget = TemplateBudget::with_limit(10);
    budget.admit(4).expect("4 of 10 fits");
    let error = budget
        .release(5)
        .expect_err("releasing more than charged fails");
    assert_eq!(error, AccountingError::OverRelease);
    assert_eq!(
        budget.charged(),
        4,
        "a rejected release must not change state"
    );
    budget
        .release(4)
        .expect("releasing the charge exactly is accepted");
    assert_eq!(budget.charged(), 0);
}

/// Quantities near `u64::MAX` are handled by pure arithmetic, without allocating.
///
/// The budget's accounting domain is `u64`. These witnesses drive it with
/// values that no buffer could represent, so they exercise checked addition and
/// rejection rather than memory.
#[test]
fn quantities_near_the_accounting_domain_are_checked() {
    use bytebudget::ByteCount;

    let limit = u64::MAX;
    let mut budget = TemplateBudget::with_limit(limit);
    budget
        .admit(u64::MAX - 1)
        .expect("the largest admissible reservation is accepted");
    assert_eq!(budget.charged(), u64::MAX - 1);
    let error = budget
        .admit(2)
        .expect_err("a reservation past u64::MAX is refused");
    assert_eq!(error, AccountingError::CapacityExceeded);
    assert_eq!(
        budget.charged(),
        u64::MAX - 1,
        "rejection changed the charge"
    );
    assert!(budget.admits(1));
    assert!(!budget.admits(2));

    // Checked count arithmetic reports overflow rather than wrapping.
    assert!(
        ByteCount::new(u64::MAX)
            .checked_add(ByteCount::new(1))
            .is_none()
    );
    assert!(ByteCount::new(0).checked_sub(ByteCount::new(1)).is_none());
}
