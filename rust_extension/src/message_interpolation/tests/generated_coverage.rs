//! Generated-run coverage witnesses for the message-boundary accounting.
//!
//! Each test runs a fixed-seed proptest, records the classes its generated
//! cases reached, and asserts the union covers the required set. The
//! deterministic RNG makes the coverage claim reproducible, and no per-class
//! counts are recorded.

use std::collections::HashSet;
use std::sync::Mutex;

use crate::message_interpolation::accounting::{
    OutputAccumulator, TRUNCATION_MARKER, TRUNCATION_SUFFIX_BYTES,
};
use crate::message_interpolation::tests::accounting::{SequenceClass, classify};
use crate::message_interpolation::tests::properties::{
    Operation, chunk_strategy, operation_strategy, sequence_strategy,
};

/// The fixed seed and case count every coverage run uses.
fn runner() -> proptest::test_runner::TestRunner {
    use proptest::test_runner::{RngAlgorithm, TestRng, TestRunner};

    TestRunner::new_with_rng(
        proptest::test_runner::Config {
            cases: 256,
            ..proptest::test_runner::Config::default()
        },
        TestRng::deterministic_rng(RngAlgorithm::ChaCha),
    )
}

/// A fixed-seed generated run reaches every accounting class.
///
/// Proptest cannot report class coverage on its own, so each generated case
/// contributes the class it reached and the test asserts the union covers all
/// six.
#[test]
fn generated_sequences_exercise_every_class() {
    let seen = Mutex::new(HashSet::new());
    runner()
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

/// A fixed-seed generated run covers both accumulator outcomes.
///
/// The trim/release/suffix class is witnessed by generated chunk sequences:
/// each case records whether its accumulator truncated, and the union must
/// cover complete and truncated output. A truncation that starts while the
/// retained charge already exceeds the content capacity must release bytes;
/// such a case must end with the marker and a charge equal to the emitted
/// length, and the run must reach at least one of them.
#[test]
fn generated_accumulator_cases_cover_complete_and_truncated() {
    let seen = Mutex::new(HashSet::new());
    let released = Mutex::new(false);
    runner()
        .run(&sequence_strategy(), |(limit, chunks)| {
            let capacity = limit.saturating_sub(TRUNCATION_SUFFIX_BYTES);
            let mut accumulator = OutputAccumulator::with_limit(limit);
            for chunk in &chunks {
                let charged_before = accumulator.charged();
                let was_truncated = accumulator.is_truncated();
                accumulator
                    .push_chunk(chunk)
                    .expect("no arithmetic failure");
                let released_bytes =
                    !was_truncated && accumulator.is_truncated() && charged_before > capacity;
                if released_bytes {
                    assert!(
                        accumulator.text().ends_with(TRUNCATION_MARKER),
                        "a release-path truncation must end with the marker"
                    );
                    let emitted =
                        u64::try_from(accumulator.text().len()).expect("emitted length fits u64");
                    assert_eq!(
                        accumulator.charged(),
                        emitted,
                        "the final charge must equal the emitted length"
                    );
                    *released.lock().expect("release path lock") = true;
                }
            }
            seen.lock()
                .expect("coverage set lock")
                .insert(accumulator.is_truncated());
            Ok(())
        })
        .expect("every generated accumulator case must pass");
    let seen = seen.into_inner().expect("coverage set lock");
    assert_eq!(
        seen,
        HashSet::from([false, true]),
        "generated cases must cover complete and truncated output"
    );
    assert!(
        *released.lock().expect("release path lock"),
        "generated cases must reach the release path"
    );
}

/// A fixed-seed generated run exercises every UTF-8 scalar width.
///
/// Each generated chunk contributes the widths of its scalars, and the union
/// must cover one-, two-, three-, and four-byte scalars.
#[test]
fn generated_chunks_exercise_every_utf8_width() {
    let seen = Mutex::new(HashSet::new());
    runner()
        .run(
            &proptest::collection::vec(chunk_strategy(), 0..8),
            |chunks| {
                let mut widths = seen.lock().expect("width set lock");
                for chunk in &chunks {
                    for scalar in chunk.chars() {
                        widths.insert(scalar.len_utf8());
                    }
                }
                Ok(())
            },
        )
        .expect("every generated chunk case must pass");
    let seen = seen.into_inner().expect("width set lock");
    assert_eq!(
        seen,
        HashSet::from([1, 2, 3, 4]),
        "generated chunks must exercise every UTF-8 scalar width"
    );
}
