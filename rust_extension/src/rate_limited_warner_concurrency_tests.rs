//! Concurrency tests for rate-limited warning emission.
//!
//! The interval reservation is atomic: concurrent callers elect exactly one
//! owner for an expired interval, so a burst of drops cannot emit more than one
//! warning inside that interval. The conservation scenarios live in
//! `rate_limited_warner_conservation_tests`, which shares the warner's
//! deterministic clock seam.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::Duration;

use super::{Clock, RateLimitedWarner};

/// A clock fixed at zero; the reservation test only needs the initial sentinel
/// to look expired, not the time to advance.
struct FixedClock(AtomicU64);

impl Clock for FixedClock {
    fn now_millis(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

/// Concurrent callers must elect one owner for the first warning interval.
///
/// Each thread records a drop and then asks for a warning. The interval starts
/// expired, so a correct reservation yields exactly one warning; a plain
/// load-then-store can let two callers both observe the expired interval and
/// emit, especially when drops arrive between their swaps.
#[test]
fn concurrent_callers_emit_at_most_one_warning_per_interval() {
    const THREADS: usize = 8;
    const ROUNDS: usize = 100;

    for round in 0..ROUNDS {
        let warner = Arc::new(RateLimitedWarner::with_clock(
            Duration::from_secs(1),
            Arc::new(FixedClock(AtomicU64::new(0))) as Arc<dyn Clock>,
        ));
        let barrier = Arc::new(Barrier::new(THREADS));
        let handles: Vec<_> = (0..THREADS)
            .map(|_| {
                let warner = Arc::clone(&warner);
                let barrier = Arc::clone(&barrier);
                thread::spawn(move || {
                    barrier.wait();
                    warner.record_drop();
                    warner.take_due()
                })
            })
            .collect();

        let reported: Vec<u64> = handles
            .into_iter()
            .filter_map(|handle| handle.join().expect("thread should not panic"))
            .collect();
        assert_eq!(
            reported.len(),
            1,
            "round {round}: exactly one caller may emit inside an interval, got {reported:?}"
        );
    }
}
