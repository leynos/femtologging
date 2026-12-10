//! Drop-count ownership tests for the shared handler flush transport.
//!
//! These tests exercise the saturated end of the count range: a refused enqueue
//! must restore exactly once, an accepted marker owns its count, and an
//! acknowledgement timeout must not restore a count the worker already has.
//! They live apart from `handler_tests.rs` so both files stay within the
//! repository's size limit.

use std::thread;
use std::time::{Duration, Instant};

use crate::handler::{
    FlushCap, PendingDrops, QueueFlushFailure, flush_handler_until, report_drops_then_acknowledge,
};
use crate::rate_limited_warner::RateLimitedWarner;
use crate::sync::{Receiver, Sender, bounded};

/// A flush marker carrying the taken count and the worker's acknowledgement.
type FlushMarker = (Option<u64>, Sender<()>);

/// Attempt one flush against a full queue with no admission budget.
///
/// Returns the count the marker would have carried. The refusal must restore
/// that count, so the caller can inspect the resulting warner state.
fn refused_flush(warner: &RateLimitedWarner, tx: &Sender<()>) -> u64 {
    let start = Instant::now();
    let deadline = start;
    let mut now = || start;
    let mut cap = FlushCap::new(deadline, Duration::ZERO, &mut now);
    let mut transported = None;
    let outcome: Option<Result<(), QueueFlushFailure>> = flush_handler_until(
        PendingDrops::new(
            || warner.take_pending(),
            |count| warner.restore_drops(count),
        ),
        &mut cap,
        || Some(tx.clone()),
        |tx, pending_drops, budget| {
            transported = pending_drops;
            tx.send_timeout((), budget).ok()?;
            Some(|_: Duration| Some(()))
        },
    );
    assert_eq!(
        outcome,
        Some(Err(QueueFlushFailure::Enqueue)),
        "a full queue must refuse the flush command",
    );
    transported.expect("a refused flush must carry its pending drops")
}

/// Attempt one flush against a queue with room and a live acknowledgement.
///
/// The marker travels through the bounded queue to a worker thread, which calls
/// `report_drops_then_acknowledge` and returns the count its report received.
fn accepted_flush(
    warner: &RateLimitedWarner,
    tx: &Sender<FlushMarker>,
    rx: Receiver<FlushMarker>,
) -> u64 {
    let (reported_tx, reported_rx) = bounded::<u64>(1);
    let worker = thread::spawn(move || {
        let (pending_drops, acknowledge) = rx
            .recv()
            .expect("the worker should receive the flush marker");
        report_drops_then_acknowledge(
            pending_drops,
            |count| {
                let _ = reported_tx.send(count);
            },
            || {
                let _ = acknowledge.send(());
            },
        );
    });

    let start = Instant::now();
    let deadline = start + Duration::from_millis(50);
    let mut now = || start;
    let mut cap = FlushCap::new(deadline, Duration::from_millis(50), &mut now);
    let outcome: Option<Result<(), QueueFlushFailure>> = flush_handler_until(
        PendingDrops::new(
            || warner.take_pending(),
            |count| warner.restore_drops(count),
        ),
        &mut cap,
        || Some(tx.clone()),
        |tx, pending_drops, budget| {
            let (ack_tx, ack_rx) = bounded::<()>(1);
            tx.send_timeout((pending_drops, ack_tx), budget).ok()?;
            // The worker is already running and always answers, so wait for it
            // rather than making ownership depend on a 50 ms scheduling window.
            Some(move |_: Duration| ack_rx.recv().ok())
        },
    );
    assert_eq!(outcome, Some(Ok(())));
    worker.join().expect("the worker should not panic");
    reported_rx
        .recv()
        .expect("the worker report callback must receive the accepted count")
}

/// Repeated refused flushes keep a near-maximum count nonzero and monotonic.
///
/// The queue is full and a live receiver never drains it, so every attempt is
/// refused before the marker enters the queue and every count must be restored.
/// Records are interleaved with the refusals, so the restored count and the
/// fresh drops merge at the saturation boundary instead of wrapping to zero.
#[test]
fn repeated_refused_flushes_preserve_a_saturated_count() {
    let warner = RateLimitedWarner::new(Duration::from_secs(5));
    warner.restore_drops(u64::MAX - 1);
    warner.record_drop();

    let (tx, _rx) = bounded::<()>(1);
    tx.try_send(())
        .expect("the queue should accept its one item");
    let mut observed = Vec::new();
    for _ in 0..4 {
        observed.push(refused_flush(&warner, &tx));
        warner.record_drop();
    }

    assert!(
        observed.windows(2).all(|pair| pair[1] >= pair[0]),
        "the restored count must never fall: {observed:?}",
    );
    assert!(
        observed.iter().all(|&count| count > 0),
        "a refused retry must never wrap to zero: {observed:?}",
    );
    assert_eq!(
        observed.last().copied(),
        Some(u64::MAX),
        "the merged count must reach the saturation boundary: {observed:?}",
    );
}

/// Repeated refusals do not duplicate counts below saturation.
///
/// Starting from a small count keeps duplication visible: a second restore
/// would make the sequence jump instead of rising by one per new record.
#[test]
fn repeated_refused_flushes_do_not_duplicate_counts() {
    let warner = RateLimitedWarner::new(Duration::from_secs(5));
    for _ in 0..3 {
        warner.record_drop();
    }

    let (tx, _rx) = bounded::<()>(1);
    tx.try_send(())
        .expect("the queue should accept its one item");
    let mut observed = Vec::new();
    for _ in 0..4 {
        observed.push(refused_flush(&warner, &tx));
        warner.record_drop();
    }

    assert_eq!(
        observed,
        vec![3, 4, 5, 6],
        "each refusal must restore its count exactly once",
    );
    assert_eq!(
        warner.take_pending(),
        Some(7),
        "the record after the last refusal must remain pending with the restored count",
    );
}

/// An accepted marker carries its count to the worker report; a later drop is
/// not a duplicate.
///
/// Acceptance transfers the count through the marker to
/// `report_drops_then_acknowledge`, so nothing may be restored afterwards and a
/// later drop starts a fresh count rather than duplicating the accepted one.
#[test]
fn an_accepted_flush_does_not_duplicate_a_saturated_count() {
    let warner = RateLimitedWarner::new(Duration::from_secs(5));
    warner.restore_drops(u64::MAX - 1);
    warner.record_drop();

    let (refuse_tx, _refuse_rx) = bounded::<()>(1);
    refuse_tx
        .try_send(())
        .expect("the queue should accept its one item");
    assert_eq!(
        refused_flush(&warner, &refuse_tx),
        u64::MAX,
        "the refused flush must carry the saturated count",
    );

    let (marker_tx, marker_rx) = bounded::<FlushMarker>(1);
    assert_eq!(
        accepted_flush(&warner, &marker_tx, marker_rx),
        u64::MAX,
        "the worker report callback must receive the saturated u64 lower bound unchanged",
    );
    assert_eq!(
        warner.take_pending(),
        None,
        "an accepted marker owns its count; nothing may be restored after acceptance",
    );
    warner.record_drop();
    assert_eq!(
        warner.take_pending(),
        Some(1),
        "a drop recorded after acceptance must be counted once, not duplicated",
    );
}

/// An acknowledgement timeout must not restore a count whose marker was accepted.
///
/// The queue admits the marker, so the count has already moved to the worker.
/// The worker then fails to answer before the deadline; restoring the count here
/// would report the same drops twice.
#[test]
fn acknowledgement_timeout_does_not_restore_an_accepted_count() {
    let warner = RateLimitedWarner::new(Duration::from_secs(5));
    warner.record_drop();

    let (tx, _rx) = bounded::<()>(1);
    let start = Instant::now();
    let deadline = start;
    let mut now = || start;
    let mut cap = FlushCap::new(deadline, Duration::ZERO, &mut now);
    let outcome: Option<Result<(), QueueFlushFailure>> = flush_handler_until(
        PendingDrops::new(
            || warner.take_pending(),
            |count| warner.restore_drops(count),
        ),
        &mut cap,
        || Some(tx.clone()),
        |tx, pending_drops, _budget| {
            assert_eq!(
                pending_drops,
                Some(1),
                "the marker must carry the taken count",
            );
            tx.try_send(()).ok()?;
            Some(|_: Duration| None)
        },
    );

    assert_eq!(
        outcome,
        Some(Err(QueueFlushFailure::Acknowledgement)),
        "an accepted marker that is never answered reports an acknowledgement timeout",
    );
    assert_eq!(
        warner.take_pending(),
        None,
        "the accepted marker owns the count, so a timeout must not restore it",
    );
}
