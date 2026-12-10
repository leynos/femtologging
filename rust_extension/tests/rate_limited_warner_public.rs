//! Public-API behaviour of the rate-limited warning warner.
//!
//! The `test-util` build exports the warner so a behavioural test can drive the
//! same warning cadence an application sees without reaching into the private
//! counters. The suppressed-count path is significant because a warning that
//! the interval withholds must still be reported by the next permitted one.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use _femtologging_rs::rate_limited_warner::{Clock, RateLimitedWarner};

/// A clock the test moves by hand.
struct TestClock(AtomicU64);

impl Clock for TestClock {
    fn now_millis(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

/// Suppressed drops are reported by the next permitted warning.
#[test]
fn suppressed_drops_are_reported_by_the_next_permitted_warning() {
    let clock = Arc::new(TestClock(AtomicU64::new(0)));
    let warner = RateLimitedWarner::with_clock(Duration::from_millis(100), clock.clone());
    let mut warnings = Vec::new();

    warner.record_drop();
    warner.warn_if_due(|count| warnings.push(count));
    assert_eq!(
        warnings,
        vec![1],
        "the first warning should report one drop"
    );

    warner.record_drop();
    warner.warn_if_due(|count| warnings.push(count));
    assert_eq!(
        warnings,
        vec![1],
        "the interval should suppress the second warning",
    );

    clock.0.fetch_add(100, Ordering::Relaxed);
    warner.record_drop();
    warner.warn_if_due(|count| warnings.push(count));
    assert_eq!(
        warnings,
        vec![1, 2],
        "the suppressed drop must appear in the next permitted warning",
    );
}
