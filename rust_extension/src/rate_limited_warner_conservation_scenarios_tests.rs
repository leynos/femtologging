//! Conservation scenarios for the rate-limited warner.
//!
//! Each scenario records, takes and restores from separate threads and checks
//! the exact or lower-bound ledger. The held and saturated scenarios capture a
//! mid-flight snapshot; the coordinated scenario forces a take and restore to
//! finish before recording resumes.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::Duration;

use super::conservation_tests::{
    LedgerExpectation, RECORDERS, RECORDS_PER_RECORDER, assert_ledger, run_threads,
    scenario_barriers,
};
use crate::rate_limited_warner::test_support::FakeClock;
use crate::rate_limited_warner::{Clock, RateLimitedWarner, SATURATED_DROP_COUNT};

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

/// Barriers that force a take and restore to finish before recording resumes.
#[derive(Clone)]
struct TakeRestoreBarriers {
    /// Released by both workers before recording or taking begins.
    start: Arc<Barrier>,
    /// The recorder arrives after the first five drops; the taker waits here.
    recorded_first: Arc<Barrier>,
    /// The taker arrives after restoring; the recorder waits here.
    restored: Arc<Barrier>,
    /// The recorder arrives after the last twenty drops; the taker waits here.
    finished: Arc<Barrier>,
}

impl TakeRestoreBarriers {
    /// Build the four two-worker barriers for the interleaving scenario.
    fn new() -> Self {
        Self {
            start: Arc::new(Barrier::new(2)),
            recorded_first: Arc::new(Barrier::new(2)),
            restored: Arc::new(Barrier::new(2)),
            finished: Arc::new(Barrier::new(2)),
        }
    }
}

/// Facts captured by the taker for assertion after both threads join.
#[derive(Default)]
struct TakeRestoreLedger {
    /// The count captured before recording resumed; zero means none.
    first_take: AtomicU64,
    /// The retry count observed immediately after the restore.
    retry_after_restore: AtomicU64,
    /// The count reported at quiescence; zero means none.
    final_take: AtomicU64,
}

impl TakeRestoreLedger {
    /// Assert that the take and restore completed before recording resumed.
    fn assert_interleaved(&self) {
        assert_eq!(
            self.first_take.load(Ordering::Relaxed),
            5,
            "the first take must capture the five recorded drops",
        );
        assert_eq!(
            self.retry_after_restore.load(Ordering::Relaxed),
            5,
            "the take must be restored before recording resumes",
        );
        assert_eq!(
            self.final_take.load(Ordering::Relaxed),
            25,
            "the restored five and the later twenty must be reported once",
        );
    }
}

/// Record five drops, wait for the take and restore, then record twenty more.
fn record_then_resume(warner: Arc<RateLimitedWarner>, barriers: TakeRestoreBarriers) {
    barriers.start.wait();
    for _ in 0..5 {
        warner.record_drop();
    }
    barriers.recorded_first.wait();
    barriers.restored.wait();
    for _ in 0..20 {
        warner.record_drop();
    }
    barriers.finished.wait();
}

/// Take and restore the first five drops, then report the merged count.
fn take_restore_then_report(
    warner: Arc<RateLimitedWarner>,
    barriers: TakeRestoreBarriers,
    ledger: &TakeRestoreLedger,
) {
    barriers.start.wait();
    barriers.recorded_first.wait();
    if let Some(count) = warner.take_pending() {
        warner.restore_drops(count);
        ledger.first_take.store(count, Ordering::Relaxed);
    }
    ledger.retry_after_restore.store(
        warner.retry_drops.load(Ordering::Relaxed),
        Ordering::Relaxed,
    );
    barriers.restored.wait();
    barriers.finished.wait();
    if let Some(count) = warner.take_pending() {
        ledger.final_take.store(count, Ordering::Relaxed);
    }
}

/// A take and restore must complete before the recorder adds more drops.
///
/// The recorder records five drops, waits for the taker to take and restore
/// them, then records twenty more. The taker reports the final merged count, so
/// the test proves the first take was restored exactly once and that recording
/// overlapped the take and restore window. All assertions run after the threads
/// join, so a failure cannot strand a worker at a barrier.
#[test]
fn take_and_restore_interleave_with_recording() {
    let clock = Arc::new(FakeClock::default());
    let warner = Arc::new(RateLimitedWarner::with_clock(
        Duration::from_secs(1),
        clock as Arc<dyn Clock>,
    ));
    let barriers = TakeRestoreBarriers::new();
    let ledger = TakeRestoreLedger::default();

    thread::scope(|scope| {
        let recorder = {
            let warner = Arc::clone(&warner);
            let barriers = barriers.clone();
            scope.spawn(move || record_then_resume(warner, barriers))
        };
        let taker = {
            let warner = Arc::clone(&warner);
            let barriers = barriers.clone();
            let ledger = &ledger;
            scope.spawn(move || take_restore_then_report(warner, barriers, ledger))
        };
        recorder.join().expect("recorder should not panic");
        taker.join().expect("taker should not panic");
    });

    ledger.assert_interleaved();
    assert_eq!(
        warner.take_pending(),
        None,
        "the final report must leave nothing pending",
    );
}
