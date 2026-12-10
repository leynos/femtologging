//! Concurrency tests for rate-limited warning emission.
//!
//! The interval reservation is atomic: concurrent callers elect exactly one
//! owner for an expired interval, so a burst of drops cannot emit more than one
//! warning inside that interval. The conservation tests record, take and
//! restore from separate threads, then check the same ledger the generated
//! property test checks. One zero-seed scenario lets recording, taking and
//! restoration interleave and must balance exactly. A second holds a count
//! across a barrier so the same exact ledger is checked mid-flight. A third
//! forces recording to saturate before any taker runs, so a synchronised
//! in-flight phase is exercised under saturation instead of only after it.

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

/// What one recorder thread observed.
struct RecorderOutcome {
    /// Drops the thread recorded.
    records: usize,
    /// Whether an increment met a counter already at the saturation boundary.
    truncated: bool,
}

/// What one taker thread did with the counts it took.
struct TakerLedger {
    /// Counts this thread reported instead of restoring.
    reported: u128,
    /// A count taken but not yet reported or restored.
    in_flight: Option<u64>,
    /// Whether this thread held a count across the synchronised hold barrier.
    held: bool,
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
struct ScenarioBarriers {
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
fn scenario_barriers(hold_counts: bool) -> ScenarioBarriers {
    ScenarioBarriers {
        start: Arc::new(Barrier::new(RECORDERS + TAKERS)),
        recorded: hold_counts.then(|| Arc::new(Barrier::new(RECORDERS + TAKERS))),
        held: hold_counts.then(|| Arc::new(Barrier::new(TAKERS + 1))),
        released: hold_counts.then(|| Arc::new(Barrier::new(TAKERS + 1))),
        held_total: hold_counts.then(|| Arc::new(AtomicU64::new(0))),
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
struct MidSnapshot {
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
    fn assert_exact(&self) {
        let observed = self.held + self.pending;
        assert_eq!(
            observed, self.produced,
            "with no saturated update or merge the held ledger must balance exactly",
        );
    }

    /// Check a saturated snapshot: the total stays a nonzero lower bound.
    fn assert_lower_bound(&self) {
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
fn run_threads(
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
enum LedgerExpectation {
    /// No counter or merge saturated, so the ledger must balance exactly.
    Exact,
    /// A counter or merge saturated, so the observed total is a lower bound.
    LowerBound,
}

/// Check the quiescent ledger against what the threads produced.
fn assert_ledger(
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

/// Run recorder and taker threads against one warner, then check the ledger.
///
/// Recorders add a fixed number of drops each; takers repeatedly take a count
/// and resolve the previous one. Each taker leaves its final take in flight, so
/// the joined ledger includes a held count as well as reported and pending
/// counts. An exact expectation also proves that no update or merge saturated.
/// With `hold_counts` the first take is held across a barrier so the ledger is
/// also checked mid-flight; without it recording, taking and restoration
/// interleave freely.
fn assert_conservation_at_quiescence(
    dropped_seed: u64,
    retry_seed: u64,
    expectation: LedgerExpectation,
    hold_counts: bool,
) {
    let clock = Arc::new(FakeClock::default());
    let warner = Arc::new(RateLimitedWarner::with_clock(
        Duration::from_secs(1),
        clock as Arc<dyn Clock>,
    ));
    warner.dropped.store(dropped_seed, Ordering::Relaxed);
    warner.retry_drops.store(retry_seed, Ordering::Relaxed);
    let expected_records = RECORDERS * RECORDS_PER_RECORDER;
    let produced = u128::from(dropped_seed) + u128::from(retry_seed) + expected_records as u128;
    let barriers = scenario_barriers(hold_counts);

    let snapshot_produced = hold_counts.then_some(produced);
    let (recorded, truncated, ledgers, snapshot) =
        run_threads(&warner, &barriers, snapshot_produced);

    assert_eq!(recorded, expected_records);
    assert!(
        expectation != LedgerExpectation::Exact || !truncated,
        "an exact ledger must not have saturated",
    );
    if let Some(snapshot) = snapshot {
        match expectation {
            LedgerExpectation::Exact => snapshot.assert_exact(),
            LedgerExpectation::LowerBound => snapshot.assert_lower_bound(),
        }
    }
    assert_ledger(produced, &ledgers, &warner, expectation);
}

/// Recording, taking and restoring interleave and conserve every drop.
#[test]
fn concurrent_recording_and_taking_conserve_every_drop() {
    assert_conservation_at_quiescence(0, 0, LedgerExpectation::Exact, false);
}

/// A held count is checked mid-flight as well as after quiescence.
#[test]
fn concurrent_held_counts_conserve_every_drop() {
    assert_conservation_at_quiescence(0, 0, LedgerExpectation::Exact, true);
}

/// Recording saturates before any taker runs, and takers hold counts meanwhile.
///
/// The recorders cross a start barrier, fill the near-maximum counter, and then
/// release the takers. Each taker attempts a take and waits at the hold barrier;
/// exactly one captures the saturated count, and the ledger is checked there
/// while that count is in flight. The run therefore exercises a synchronised
/// in-flight phase under a guaranteed saturation.
#[test]
fn concurrent_recording_saturates_before_taking() {
    let seed = SATURATED_DROP_COUNT - 1;
    let recorded_expected = RECORDERS * RECORDS_PER_RECORDER;
    let produced = u128::from(seed) + recorded_expected as u128;
    let clock = Arc::new(FakeClock::default());
    let warner = Arc::new(RateLimitedWarner::with_clock(
        Duration::from_secs(1),
        clock as Arc<dyn Clock>,
    ));
    warner.dropped.store(seed, Ordering::Relaxed);
    let barriers = scenario_barriers(true);

    let (recorded, truncated, ledgers, snapshot) = run_threads(&warner, &barriers, Some(produced));

    assert_eq!(recorded, recorded_expected);
    assert!(truncated, "recording must saturate before the takers run");
    assert_eq!(
        ledgers.iter().filter(|ledger| ledger.held).count(),
        1,
        "exactly one taker must capture the saturated count across the hold barrier",
    );
    snapshot
        .expect("the held scenario must capture a ledger")
        .assert_lower_bound();
    assert_ledger(produced, &ledgers, &warner, LedgerExpectation::LowerBound);
}
