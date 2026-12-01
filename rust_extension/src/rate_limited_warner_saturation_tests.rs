//! Boundary tests for the warner's finite-count contract.
//!
//! Each test seeds the private counters directly with values near `u64::MAX`.
//! That setup is deliberately unit-test-only: production has no setter because
//! no realistic workload reaches the boundary. The tests prove that recording,
//! restoring, merging and repeated take/restore cycles clamp at the boundary
//! and never wrap a nonzero count to zero.

use super::test_support::FakeClock;
use super::*;

/// A warner driven by a fake clock that starts at zero.
fn warner_with_fake_clock() -> RateLimitedWarner {
    RateLimitedWarner::with_clock(
        Duration::from_secs(1),
        Arc::new(FakeClock::default()) as Arc<dyn Clock>,
    )
}

#[test]
fn record_drop_saturates_without_wrapping() {
    let warner = warner_with_fake_clock();
    warner.dropped.store(u64::MAX - 2, Ordering::Relaxed);

    warner.record_drop();
    assert_eq!(warner.pending_drops(), u64::MAX - 1);
    warner.record_drop();
    assert_eq!(warner.pending_drops(), SATURATED_DROP_COUNT);
    warner.record_drop();
    assert_eq!(
        warner.pending_drops(),
        SATURATED_DROP_COUNT,
        "a saturated counter must stay at the boundary rather than wrap to zero",
    );
}

#[test]
fn restore_drops_saturates_without_wrapping() {
    let warner = warner_with_fake_clock();
    warner.retry_drops.store(u64::MAX - 2, Ordering::Relaxed);

    warner.restore_drops(5);
    assert_eq!(
        warner.retry_drops.load(Ordering::Relaxed),
        SATURATED_DROP_COUNT,
    );
    warner.restore_drops(1);
    assert_eq!(
        warner.retry_drops.load(Ordering::Relaxed),
        SATURATED_DROP_COUNT,
        "a saturated retry counter must not wrap to a small count",
    );
}

#[test]
fn restoring_zero_leaves_the_retry_count_untouched() {
    let warner = warner_with_fake_clock();
    warner.retry_drops.store(7, Ordering::Relaxed);

    warner.restore_drops(0);

    assert_eq!(warner.retry_drops.load(Ordering::Relaxed), 7);
}

#[test]
fn take_pending_merges_saturated_counters_at_the_lower_bound() {
    let warner = warner_with_fake_clock();
    warner.dropped.store(u64::MAX - 3, Ordering::Relaxed);
    warner.retry_drops.store(u64::MAX - 5, Ordering::Relaxed);

    assert_eq!(
        warner.take_pending(),
        Some(SATURATED_DROP_COUNT),
        "merging two near-maximum counters must clamp, not wrap",
    );
    assert_eq!(warner.dropped.load(Ordering::Relaxed), 0);
    assert_eq!(warner.retry_drops.load(Ordering::Relaxed), 0);
    assert_eq!(warner.take_pending(), None, "the take is destructive");
}

#[test]
fn take_due_returns_a_saturated_retry_before_fresh_drops() {
    let warner = warner_with_fake_clock();
    warner
        .retry_drops
        .store(SATURATED_DROP_COUNT, Ordering::Relaxed);
    warner.dropped.store(5, Ordering::Relaxed);

    assert_eq!(warner.take_due(), Some(SATURATED_DROP_COUNT));
    assert_eq!(
        warner.dropped.load(Ordering::Relaxed),
        5,
        "the retry path must not drain fresh drops it did not report",
    );
    assert_eq!(
        warner.take_due(),
        None,
        "reporting the retry restarts the interval",
    );
    assert_eq!(warner.take_pending(), Some(5));
}

#[test]
fn repeated_takes_and_restores_stay_nonzero_and_monotonic() {
    let warner = warner_with_fake_clock();
    warner.dropped.store(u64::MAX - 2, Ordering::Relaxed);

    let mut previous = 0;
    for _ in 0..6 {
        warner.record_drop();
        let taken = warner
            .take_pending()
            .expect("a saturated or freshly recorded count should be pending");
        assert!(taken > 0, "a take must never wrap to zero");
        assert!(
            taken >= previous,
            "the reported count must not fall across refused retries",
        );
        previous = taken;
        warner.restore_drops(taken);
    }

    assert_eq!(
        previous, SATURATED_DROP_COUNT,
        "the repeated refused cycle must reach the saturation boundary",
    );
}

#[test]
fn rendered_counts_show_the_saturation_boundary_as_a_lower_bound() {
    assert_eq!(SATURATED_DROP_COUNT, u64::MAX);
    assert_eq!(render_drop_count(0).to_string(), "0");
    assert_eq!(render_drop_count(1).to_string(), "1");
    assert_eq!(
        render_drop_count(u64::MAX - 1).to_string(),
        "18446744073709551614",
    );
    assert_eq!(
        render_drop_count(SATURATED_DROP_COUNT).to_string(),
        "at least 18446744073709551615",
    );
}
