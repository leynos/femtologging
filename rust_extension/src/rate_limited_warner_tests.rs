//! Tests for rate-limited warning emission.
//!
//! A [`FakeClock`](super::test_support::FakeClock) fixture drives
//! `RateLimitedWarner` deterministically. The `rstest` cases check
//! `record_drop` accumulation, interval suppression, the `take_due` and
//! `restore_drops` retry path, `take_pending` for explicit flushes, and
//! `flush`. The saturation boundary lives in `rate_limited_warner_saturation_tests`,
//! the generated conservation ledger in `rate_limited_warner_ledger_tests`, and
//! the restore-on-failed-enqueue case with the flush transport it exercises, in
//! `handler_tests.rs`.

use super::test_support::FakeClock;
use super::*;
use rstest::*;

#[fixture]
fn clock() -> Arc<FakeClock> {
    Arc::new(FakeClock::default())
}

#[fixture]
fn warner() -> (RateLimitedWarner, Arc<FakeClock>) {
    let clock = Arc::new(FakeClock::default());
    (
        RateLimitedWarner::with_clock(Duration::from_secs(1), clock.clone() as Arc<dyn Clock>),
        clock,
    )
}

#[fixture]
fn warnings() -> Vec<u64> {
    Vec::new()
}

#[rstest]
#[case(1)]
#[case(3)]
fn accumulates_drops_and_emits_warning(
    warner: (RateLimitedWarner, Arc<FakeClock>),
    mut warnings: Vec<u64>,
    #[case] drop_count: u64,
) {
    let (warner, _clock) = warner;
    for _ in 0..drop_count {
        warner.record_drop();
    }
    warner.warn_if_due(|c| warnings.push(c));
    assert_eq!(warnings, vec![drop_count]);
}

#[rstest]
fn rate_limits_subsequent_warnings(
    mut warnings: Vec<u64>,
    warner: (RateLimitedWarner, Arc<FakeClock>),
) {
    let (warner, clock) = warner;
    warner.record_drop();
    warner.warn_if_due(|c| warnings.push(c));
    // Suppressed by the interval, but not forgotten: the count stays
    // pending and is reported with the next warning.
    warner.record_drop();
    warner.warn_if_due(|c| warnings.push(c));
    assert_eq!(warnings, vec![1]);
    clock.advance(1000);
    warner.record_drop();
    warner.warn_if_due(|c| warnings.push(c));
    assert_eq!(
        warnings,
        vec![1, 2],
        "the record suppressed with the interval must be counted by the \
         warning that follows it, not discarded"
    );
}

/// A warning a handler could not enqueue is retried, not lost.
#[rstest]
fn restores_a_warning_that_could_not_be_enqueued(
    warner: (RateLimitedWarner, Arc<FakeClock>),
    mut warnings: Vec<u64>,
) {
    let (warner, _clock) = warner;
    warner.record_drop();
    let due = warner
        .take_due()
        .expect("the first drop should be due for a warning");
    assert_eq!(due, 1);

    // The handler failed to enqueue its flush, so the count returns to the
    // pending state and the next attempt reports it even though the
    // interval has not advanced.
    warner.restore_drops(due);
    warner.warn_if_due(|count| warnings.push(count));
    assert_eq!(warnings, vec![1]);
}

/// Repeated failed enqueues accumulate until one succeeds.
#[rstest]
fn accumulates_warnings_restored_by_repeated_failures(
    warner: (RateLimitedWarner, Arc<FakeClock>),
    mut warnings: Vec<u64>,
) {
    let (warner, _clock) = warner;
    for _ in 0..2 {
        warner.record_drop();
    }
    let first = warner.take_due().expect("the first warning should be due");
    warner.restore_drops(first);
    let second = warner
        .take_due()
        .expect("the restored warning should be retried");
    warner.restore_drops(second);

    warner.warn_if_due(|count| warnings.push(count));
    assert_eq!(
        warnings,
        vec![2],
        "both failed attempts must be reported exactly once"
    );
}

#[rstest]
fn flush_emits_pending_warning(
    warner: (RateLimitedWarner, Arc<FakeClock>),
    mut warnings: Vec<u64>,
) {
    let (warner, _) = warner;
    warner.record_drop();
    warner.flush(|c| warnings.push(c));
    assert_eq!(warnings, vec![1]);
}

/// A count restored after a failed enqueue is reported by the next flush.
#[rstest]
fn flush_reports_restored_counts(
    warner: (RateLimitedWarner, Arc<FakeClock>),
    mut warnings: Vec<u64>,
) {
    let (warner, _) = warner;
    warner.record_drop();
    let due = warner.take_due().expect("the first drop should be due");
    warner.restore_drops(due);
    warner.flush(|count| warnings.push(count));
    assert_eq!(warnings, vec![1]);
}

/// A flush restarts the interval rather than only draining the drops.
#[rstest]
fn flush_restarts_the_warning_interval(
    warner: (RateLimitedWarner, Arc<FakeClock>),
    mut warnings: Vec<u64>,
) {
    let (warner, clock) = warner;
    warner.record_drop();
    warner.flush(|c| warnings.push(c));
    assert_eq!(warnings, vec![1]);

    clock.advance(500);
    warner.record_drop();
    warner.warn_if_due(|count| warnings.push(count));
    assert_eq!(
        warnings,
        vec![1],
        "a flush restarts the interval, so a warning half an interval \
         later must be suppressed"
    );

    clock.advance(500);
    warner.record_drop();
    warner.warn_if_due(|count| warnings.push(count));
    assert_eq!(
        warnings,
        vec![1, 2],
        "the record suppressed after the flush must be counted by the \
         next warning"
    );
}

#[rstest]
fn no_warning_when_no_drops(warner: (RateLimitedWarner, Arc<FakeClock>), mut warnings: Vec<u64>) {
    let (warner, _) = warner;
    warner.warn_if_due(|c| warnings.push(c));
    assert!(warnings.is_empty());
}

#[rstest]
fn flush_with_no_drops_does_nothing(
    warner: (RateLimitedWarner, Arc<FakeClock>),
    mut warnings: Vec<u64>,
) {
    let (warner, _) = warner;
    warner.flush(|c| warnings.push(c));
    assert!(warnings.is_empty());
}

/// An explicit flush reports a drop recorded inside the warning interval.
///
/// The interval limits how often ordinary warnings are emitted; it must not
/// withhold a count from a caller who asked for the pending figure. A flush
/// that took the interval-gated `take_due` path instead would return success
/// without reporting this drop, and the suppressed warning that followed
/// would leave it unreported until the interval elapsed.
#[rstest]
fn flush_reports_a_drop_recorded_inside_the_interval(
    warner: (RateLimitedWarner, Arc<FakeClock>),
    mut warnings: Vec<u64>,
) {
    let (warner, clock) = warner;
    warner.record_drop();
    warner.warn_if_due(|count| warnings.push(count));
    assert_eq!(warnings, vec![1]);

    clock.advance(500);
    warner.record_drop();
    warner.flush(|count| warnings.push(count));
    assert_eq!(
        warnings,
        vec![1, 1],
        "a flush must report the drop recorded inside the interval"
    );
}

/// `take_pending` reports restored and freshly recorded counts together.
#[rstest]
fn take_pending_combines_restored_and_pending_counts(warner: (RateLimitedWarner, Arc<FakeClock>)) {
    let (warner, clock) = warner;
    warner.record_drop();
    let due = warner.take_due().expect("the first drop should be due");
    warner.restore_drops(due);

    clock.advance(100);
    warner.record_drop();
    assert_eq!(
        warner.take_pending(),
        Some(2),
        "a flush reports the restored count and the new drop as one figure"
    );
    assert_eq!(warner.take_pending(), None, "the take is destructive");
}

// The generated conservation ledger lives in its own child module so this file
// stays within the repository's 400-line limit.
