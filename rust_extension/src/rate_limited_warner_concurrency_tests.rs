//! Concurrency tests for rate-limited warning emission.
//!
//! The interval reservation is atomic: concurrent callers elect exactly one
//! owner for an expired interval, so a burst of drops cannot emit more than one
//! warning inside that interval. The conservation tests record, take and
//! restore from separate threads, then check the same ledger the generated
//! property test checks. They run from zero and from a near-maximum seed; the
//! second case proves the observed total stays a lower bound at saturation
//! instead of wrapping to zero.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::Duration;

use super::test_support::FakeClock;
use super::{Clock, RateLimitedWarner, SATURATED_DROP_COUNT};

/// A clock fixed at zero; the reservation test only needs the initial sentinel
/// to look expired, not the time to advance.
struct FixedClock(AtomicU64);

impl Clock for FixedClock {
    fn now_millis(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

/// What one taker thread did with the counts it took.
struct TakerLedger {
    /// Counts this thread reported instead of restoring.
    reported: u128,
    /// A count taken but not yet reported or restored.
    in_flight: Option<u64>,
}

impl TakerLedger {
    /// Resolve the count this thread still holds, then take the next one.
    ///
    /// Even rounds restore the held count and take a due warning; odd rounds
    /// report it and take every pending count. Each destructive take is
    /// therefore resolved exactly once before the next begins, except the last,
    /// which stays in flight for the caller's ledger.
    fn step(&mut self, round: usize, warner: &RateLimitedWarner) {
        if let Some(count) = self.in_flight.take() {
            if round.is_multiple_of(2) {
                warner.restore_drops(count);
            } else {
                self.reported += u128::from(count);
            }
        }
        self.in_flight = if round.is_multiple_of(2) {
            warner.take_due()
        } else {
            warner.take_pending()
        };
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

/// Number of recorder threads in the conservation tests.
const RECORDERS: usize = 4;

/// Drops each recorder thread records.
const RECORDS_PER_RECORDER: usize = 250;

/// Number of taker threads in the conservation tests.
const TAKERS: usize = 4;

/// Takes each taker thread performs.
const TAKES_PER_TAKER: usize = 250;

/// Record a fixed number of drops after the shared start barrier.
fn record_after_barrier(
    warner: Arc<RateLimitedWarner>,
    start: Arc<Barrier>,
    records: usize,
) -> usize {
    start.wait();
    for _ in 0..records {
        warner.record_drop();
    }
    records
}

/// Take counts after the shared start barrier, leaving the final take in flight.
fn take_after_barrier(
    index: usize,
    warner: Arc<RateLimitedWarner>,
    start: Arc<Barrier>,
    takes: usize,
) -> TakerLedger {
    start.wait();
    let mut ledger = TakerLedger {
        reported: 0,
        in_flight: None,
    };
    for round in 0..takes {
        ledger.step(round + index, &warner);
    }
    ledger
}

/// Run the recorder and taker threads and join their ledgers.
fn run_threads(
    warner: &Arc<RateLimitedWarner>,
    barrier: &Arc<Barrier>,
) -> (usize, Vec<TakerLedger>) {
    thread::scope(|scope| {
        let recorder_handles: Vec<_> = (0..RECORDERS)
            .map(|_| {
                let warner = Arc::clone(warner);
                let start = Arc::clone(barrier);
                scope.spawn(move || record_after_barrier(warner, start, RECORDS_PER_RECORDER))
            })
            .collect();
        let taker_handles: Vec<_> = (0..TAKERS)
            .map(|index| {
                let warner = Arc::clone(warner);
                let start = Arc::clone(barrier);
                scope.spawn(move || take_after_barrier(index, warner, start, TAKES_PER_TAKER))
            })
            .collect();
        let recorded: usize = recorder_handles
            .into_iter()
            .map(|handle| handle.join().expect("recorder should not panic"))
            .sum();
        let ledgers: Vec<TakerLedger> = taker_handles
            .into_iter()
            .map(|handle| handle.join().expect("taker should not panic"))
            .collect();
        (recorded, ledgers)
    })
}

/// Check the quiescent ledger against what the threads produced.
fn assert_ledger(produced: u128, ledgers: &[TakerLedger], warner: &RateLimitedWarner) {
    let reported: u128 = ledgers.iter().map(|ledger| ledger.reported).sum();
    let in_flight: u128 = ledgers
        .iter()
        .filter_map(|ledger| ledger.in_flight)
        .map(u128::from)
        .sum();
    let pending = u128::from(warner.dropped.load(Ordering::Relaxed))
        + u128::from(warner.retry_drops.load(Ordering::Relaxed));
    let observed = reported + in_flight + pending;

    assert!(
        observed <= produced,
        concat!(
            "threads must never account for more than was produced: ",
            "observed {}, produced {}"
        ),
        observed,
        produced,
    );
    if produced < u128::from(SATURATED_DROP_COUNT) {
        assert_eq!(
            observed, produced,
            "below saturation every drop must be pending, in flight, or reported exactly once",
        );
    } else {
        assert!(
            observed >= u128::from(SATURATED_DROP_COUNT),
            concat!(
                "beyond saturation the observed total must stay at least the boundary: ",
                "observed {}, produced {}"
            ),
            observed,
            produced,
        );
    }
    assert_ne!(observed, 0, "the ledger must never wrap to zero");
}

/// Run recorder and taker threads against one warner, then check the ledger.
///
/// Recorders add a fixed number of drops each; takers repeatedly take a count
/// and resolve the previous one. Each taker leaves its final take in flight, so
/// the joined ledger includes a held count as well as reported and pending
/// counts. Below saturation the observed total must equal what was produced; at
/// or beyond it, the observed total must be a lower bound that never exceeds
/// production or falls to zero.
fn assert_conservation_at_quiescence(dropped_seed: u64, retry_seed: u64) {
    let clock = Arc::new(FakeClock::default());
    let warner = Arc::new(RateLimitedWarner::with_clock(
        Duration::from_secs(1),
        clock as Arc<dyn Clock>,
    ));
    warner.dropped.store(dropped_seed, Ordering::Relaxed);
    warner.retry_drops.store(retry_seed, Ordering::Relaxed);
    let barrier = Arc::new(Barrier::new(RECORDERS + TAKERS));

    let (recorded, ledgers) = run_threads(&warner, &barrier);
    let produced = u128::from(dropped_seed) + u128::from(retry_seed) + recorded as u128;
    assert_ledger(produced, &ledgers, &warner);
}

/// Concurrent recording and taking conserve every drop from a zero seed.
#[test]
fn concurrent_recording_and_taking_conserve_every_drop() {
    assert_conservation_at_quiescence(0, 0);
}

/// Near-maximum seeds keep the observed total a nonzero lower bound.
#[test]
fn concurrent_near_maximum_seeds_keep_a_lower_bound() {
    assert_conservation_at_quiescence(SATURATED_DROP_COUNT - 2, 0);
}
