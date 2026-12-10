//! Generated conservation ledger for rate-limited warning emission.
//!
//! Each generated sequence mixes recording, interval advances, destructive
//! takes, warning callbacks and restores. Optional counter seeds place the
//! warner at or near `u64::MAX`, so the same sequence also exercises the
//! saturation boundary. Totals are `u128`: that is wide enough to tell an
//! exact ledger from a truncated one instead of overflowing alongside the
//! implementation under test.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use proptest::prelude::*;

use super::test_support::FakeClock;
use super::{Clock, RateLimitedWarner, SATURATED_DROP_COUNT};

/// One generated step in a drop-warning retry sequence.
#[derive(Clone, Debug)]
enum WarnerOp {
    /// Record drops, as a full queue or failed delivery would.
    Record(usize),
    /// Advance the shared clock by a number of milliseconds.
    Advance(u64),
    /// Take a due count without invoking a callback.
    TakeDue,
    /// Take every pending count, as an explicit flush does.
    TakePending,
    /// Emit through the ordinary warning path.
    WarnIfDue,
    /// Return the outstanding taken count to the retry state.
    RestoreLast,
}

fn arb_warner_op() -> impl Strategy<Value = WarnerOp> {
    prop_oneof![
        (0usize..=3).prop_map(WarnerOp::Record),
        (0u64..=2_000).prop_map(WarnerOp::Advance),
        Just(WarnerOp::TakeDue),
        Just(WarnerOp::TakePending),
        Just(WarnerOp::WarnIfDue),
        Just(WarnerOp::RestoreLast),
    ]
}

/// A starting value for one counter.
///
/// Zero is the ordinary case; the near-maximum values make the generated
/// sequence cross the saturation boundary without needing billions of
/// recording steps.
fn arb_counter_seed() -> impl Strategy<Value = u64> {
    prop_oneof![
        8 => Just(0),
        1 => Just(u64::MAX),
        1 => Just(u64::MAX - 1),
        1 => Just(u64::MAX - 2),
        1 => 0u64..=4,
    ]
}

proptest! {
    /// Every recorded drop stays pending, in flight, or reported once.
    ///
    /// `take_pending` models a flush handing its count to a worker queue and
    /// `take_due` models an ordinary warning: either way the count leaves the
    /// pending state and is either reported or restored after a failed enqueue.
    /// A count taken again without a restore is accounted as reported, because
    /// production has already transferred it. Repeated restores must not
    /// duplicate the same drop.
    ///
    /// While no counter or merge saturates, the ledger is exact even when
    /// total production exceeds `u64::MAX` across separate exact counts. Once
    /// any counter or `take_pending` merge saturates, the observed total is a
    /// lower bound: never more than was produced, and never below the boundary
    /// once the boundary has been reached.
    #[test]
    fn every_drop_is_pending_in_flight_or_reported_once(
        ops in prop::collection::vec(arb_warner_op(), 0..60),
        dropped_seed in arb_counter_seed(),
        retry_seed in arb_counter_seed(),
    ) {
        let clock = Arc::new(FakeClock::default());
        let warner = RateLimitedWarner::with_clock(
            Duration::from_secs(1),
            clock.clone() as Arc<dyn Clock>,
        );
        warner.dropped.store(dropped_seed, Ordering::Relaxed);
        warner.retry_drops.store(retry_seed, Ordering::Relaxed);

        let mut produced = u128::from(dropped_seed) + u128::from(retry_seed);
        let mut reported = 0_u128;
        let mut in_flight: Option<u64> = None;
        let mut truncated = false;

        for op in ops {
            match op {
                WarnerOp::Record(count) => {
                    for _ in 0..count {
                        if warner.dropped.load(Ordering::Relaxed) == SATURATED_DROP_COUNT {
                            truncated = true;
                        }
                        warner.record_drop();
                    }
                    produced += count as u128;
                }
                WarnerOp::Advance(ms) => clock.advance(ms),
                WarnerOp::TakeDue => {
                    if let Some(previous) = in_flight.take() {
                        reported += u128::from(previous);
                    }
                    in_flight = warner.take_due();
                }
                WarnerOp::TakePending => {
                    if let Some(previous) = in_flight.take() {
                        reported += u128::from(previous);
                    }
                    let merged = u128::from(warner.dropped.load(Ordering::Relaxed))
                        + u128::from(warner.retry_drops.load(Ordering::Relaxed));
                    if merged > u128::from(SATURATED_DROP_COUNT) {
                        truncated = true;
                    }
                    in_flight = warner.take_pending();
                }
                WarnerOp::WarnIfDue => {
                    warner.warn_if_due(|count| reported += u128::from(count));
                }
                WarnerOp::RestoreLast => {
                    if let Some(count) = in_flight.take() {
                        let restored = u128::from(warner.retry_drops.load(Ordering::Relaxed))
                            + u128::from(count);
                        if restored > u128::from(SATURATED_DROP_COUNT) {
                            truncated = true;
                        }
                        warner.restore_drops(count);
                    }
                }
            }

            let pending = u128::from(warner.dropped.load(Ordering::Relaxed))
                + u128::from(warner.retry_drops.load(Ordering::Relaxed));
            let observed = reported + pending + u128::from(in_flight.unwrap_or(0));
            prop_assert!(
                observed <= produced,
                "the warner must never account for more than was produced: \
                 observed {observed}, produced {produced}",
            );
            if truncated {
                prop_assert!(
                    observed >= u128::from(SATURATED_DROP_COUNT),
                    "after saturation the observed total must stay at least the boundary: \
                     observed {observed}, produced {produced}",
                );
            } else {
                prop_assert_eq!(
                    observed,
                    produced,
                    "while no counter or merge saturates, every drop must be pending, in flight, or reported once",
                );
            }
            if produced > 0 {
                prop_assert_ne!(observed, 0, "the ledger must never wrap to zero");
            }
        }
    }
}
