//! Shared helpers for the rate-limited warner's conservation scenarios.
//!
//! The scenarios run recorder and taker threads against one warner and check
//! the ledger the generated property test checks. This module owns the thread
//! ledgers, barriers, snapshots and assertions; the scenarios themselves live in
//! `rate_limited_warner_conservation_scenarios_tests`.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Barrier};
use std::thread;

use super::{RateLimitedWarner, SATURATED_DROP_COUNT};

/// What one recorder thread observed.
struct RecorderOutcome {
    /// Drops the thread recorded.
    records: usize,
    /// Whether an increment met a counter already at the saturation boundary.
    truncated: bool,
}

/// What one taker thread did with the counts it took.
pub(super) struct TakerLedger {
    /// Counts this thread reported instead of restoring.
    reported: u128,
    /// A count taken but not yet reported or restored.
    in_flight: Option<u64>,
    /// Whether this thread held a count across the synchronised hold barrier.
    pub(super) held: bool,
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

/// Barriers that coordinate one conservation scenario.
#[derive(Clone)]
pub(super) struct ScenarioBarriers {
    /// Released by every worker before recording or taking begins.
    start: Arc<Barrier>,
    /// Recorders arrive after recording; takers wait before taking.
    recorded: Option<Arc<Barrier>>,
    /// Takers and the main thread arrive while counts are held.
    held: Option<Arc<Barrier>>,
    /// Takers and the main thread arrive after the held ledger is checked.
    released: Option<Arc<Barrier>>,
    /// Sum of the counts held by takers at the hold barrier.
    held_total: Option<Arc<AtomicU64>>,
}

/// Build the barriers for a scenario, optionally separating recording and
/// taking and holding the first take across a barrier.
pub(super) fn scenario_barriers(hold_counts: bool) -> ScenarioBarriers {
    ScenarioBarriers {
        start: Arc::new(Barrier::new(RECORDERS + TAKERS)),
        recorded: hold_counts.then(|| Arc::new(Barrier::new(RECORDERS + TAKERS))),
        held: hold_counts.then(|| Arc::new(Barrier::new(TAKERS + 1))),
        released: hold_counts.then(|| Arc::new(Barrier::new(TAKERS + 1))),
        held_total: hold_counts.then(|| Arc::new(AtomicU64::new(0))),
    }
}

/// Number of recorder threads in the conservation tests.
pub(super) const RECORDERS: usize = 4;

/// Drops each recorder thread records.
pub(super) const RECORDS_PER_RECORDER: usize = 250;

/// Number of taker threads in the conservation tests.
const TAKERS: usize = 4;

/// Takes each taker thread performs.
const TAKES_PER_TAKER: usize = 250;

/// Record a fixed number of drops after the shared start barrier.
fn record_after_barrier(
    warner: Arc<RateLimitedWarner>,
    barriers: ScenarioBarriers,
    records: usize,
) -> RecorderOutcome {
    barriers.start.wait();
    let mut truncated = false;
    for _ in 0..records {
        if warner.dropped.load(Ordering::Relaxed) == SATURATED_DROP_COUNT {
            truncated = true;
        }
        warner.record_drop();
    }
    if let Some(recorded) = barriers.recorded {
        recorded.wait();
    }
    RecorderOutcome { records, truncated }
}

/// Take counts after the shared start barrier, leaving the final take in flight.
fn take_after_barrier(
    index: usize,
    warner: Arc<RateLimitedWarner>,
    barriers: ScenarioBarriers,
    takes: usize,
) -> TakerLedger {
    barriers.start.wait();
    if let Some(recorded) = barriers.recorded {
        recorded.wait();
    }
    let mut ledger = TakerLedger {
        reported: 0,
        in_flight: None,
        held: false,
    };
    if let (Some(held), Some(released), Some(held_total)) =
        (barriers.held, barriers.released, barriers.held_total)
    {
        ledger.in_flight = warner.take_pending();
        ledger.held = ledger.in_flight.is_some();
        if let Some(count) = ledger.in_flight {
            held_total.fetch_add(count, Ordering::Relaxed);
        }
        held.wait();
        released.wait();
    }
    for round in 0..takes {
        ledger.step(round + index, &warner);
    }
    ledger
}

/// A ledger captured while the takers were still holding their counts.
pub(super) struct MidSnapshot {
    /// Production up to the hold barrier.
    produced: u128,
    /// Sum of the counts held by takers at the barrier.
    held: u128,
    /// Counts still pending in the warner at the barrier.
    pending: u128,
}

impl MidSnapshot {
    /// Capture the ledger without asserting, so a failing assertion cannot
    /// strand threads waiting at the release barrier.
    fn capture(produced: u128, held_total: &AtomicU64, warner: &RateLimitedWarner) -> Self {
        Self {
            produced,
            held: u128::from(held_total.load(Ordering::Relaxed)),
            pending: u128::from(warner.dropped.load(Ordering::Relaxed))
                + u128::from(warner.retry_drops.load(Ordering::Relaxed)),
        }
    }

    /// Check an exact-range snapshot: every drop is held or still pending.
    pub(super) fn assert_exact(&self) {
        let observed = self.held + self.pending;
        assert_eq!(
            observed, self.produced,
            "with no saturated update or merge the held ledger must balance exactly",
        );
    }

    /// Check a saturated snapshot: the total stays a nonzero lower bound.
    pub(super) fn assert_lower_bound(&self) {
        let observed = self.held + self.pending;
        assert!(
            observed <= self.produced,
            concat!(
                "the in-flight ledger must never exceed production: ",
                "observed {}, produced {}"
            ),
            observed,
            self.produced,
        );
        assert!(
            observed >= u128::from(SATURATED_DROP_COUNT),
            concat!(
                "the forced saturation must remain at least the boundary while counts are held: ",
                "observed {}, produced {}"
            ),
            observed,
            self.produced,
        );
    }
}

/// Run the recorder and taker threads and join their ledgers.
///
/// When `produced` is supplied the main thread joins the hold barrier, captures
/// the ledger while the takers still hold their counts, and releases them
/// before returning. The caller checks the captured snapshot after the threads
/// have been released, so a failing assertion cannot strand a scoped thread.
pub(super) fn run_threads(
    warner: &Arc<RateLimitedWarner>,
    barriers: &ScenarioBarriers,
    produced: Option<u128>,
) -> (usize, bool, Vec<TakerLedger>, Option<MidSnapshot>) {
    thread::scope(|scope| {
        let recorder_handles: Vec<_> = (0..RECORDERS)
            .map(|_| {
                let warner = Arc::clone(warner);
                let barriers = barriers.clone();
                scope.spawn(move || record_after_barrier(warner, barriers, RECORDS_PER_RECORDER))
            })
            .collect();
        let taker_handles: Vec<_> = (0..TAKERS)
            .map(|index| {
                let warner = Arc::clone(warner);
                let barriers = barriers.clone();
                scope.spawn(move || take_after_barrier(index, warner, barriers, TAKES_PER_TAKER))
            })
            .collect();
        let snapshot = if let (Some(produced), Some(held), Some(released), Some(held_total)) = (
            produced,
            barriers.held.as_ref(),
            barriers.released.as_ref(),
            barriers.held_total.as_ref(),
        ) {
            held.wait();
            let snapshot = MidSnapshot::capture(produced, held_total, warner);
            released.wait();
            Some(snapshot)
        } else {
            None
        };
        let outcomes: Vec<RecorderOutcome> = recorder_handles
            .into_iter()
            .map(|handle| handle.join().expect("recorder should not panic"))
            .collect();
        let recorded: usize = outcomes.iter().map(|outcome| outcome.records).sum();
        let truncated = outcomes.iter().any(|outcome| outcome.truncated);
        let ledgers: Vec<TakerLedger> = taker_handles
            .into_iter()
            .map(|handle| handle.join().expect("taker should not panic"))
            .collect();
        (recorded, truncated, ledgers, snapshot)
    })
}

/// Whether a run must balance exactly or only as a lower bound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LedgerExpectation {
    /// No counter or merge saturated, so the ledger must balance exactly.
    Exact,
    /// A counter or merge saturated, so the observed total is a lower bound.
    LowerBound,
}

/// Check the quiescent ledger against what the threads produced.
pub(super) fn assert_ledger(
    produced: u128,
    ledgers: &[TakerLedger],
    warner: &RateLimitedWarner,
    expectation: LedgerExpectation,
) {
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
    match expectation {
        LedgerExpectation::Exact => assert_eq!(
            observed, produced,
            "with no saturated update or merge every drop must be pending, in flight, or reported exactly once",
        ),
        LedgerExpectation::LowerBound => assert!(
            observed >= u128::from(SATURATED_DROP_COUNT),
            concat!(
                "after saturation the observed total must stay at least the boundary: ",
                "observed {}, produced {}"
            ),
            observed,
            produced,
        ),
    }
    assert_ne!(observed, 0, "the ledger must never wrap to zero");
}
