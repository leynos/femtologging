//! Drop-count ownership tests for the shared handler flush transport.
//!
//! These tests exercise the saturated end of the count range: a refused enqueue
//! must restore exactly once, an accepted marker owns its count, and an
//! acknowledgement timeout must not restore a count the worker already has.
//! They live apart from `handler_tests.rs` so both files stay within the
//! repository's size limit.

use std::time::{Duration, Instant};

use crate::handler::{FlushCap, PendingDrops, QueueFlushFailure, flush_handler_until};
use crate::rate_limited_warner::RateLimitedWarner;
use crate::sync::bounded;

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

    let (tx, rx) = bounded::<()>(1);
    tx.try_send(())
        .expect("the queue should accept its one item");
    let mut observed = Vec::new();

    for _ in 0..4 {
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
            |tx, pending_drops, budget| {
                observed.push(pending_drops.expect("a flush with pending drops must carry them"));
                tx.send_timeout((), budget).ok()?;
                Some(|_: Duration| Some(()))
            },
        );
        assert_eq!(
            outcome,
            Some(Err(QueueFlushFailure::Enqueue)),
            "a full queue must refuse every flush command",
        );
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

    // Drain the queue so the next attempt is accepted. Acceptance transfers the
    // count, so nothing may be restored afterwards and a later drop starts a
    // fresh count rather than duplicating the accepted one.
    rx.try_recv()
        .expect("the test queue should hold its one item");
    let start = Instant::now();
    let deadline = start + Duration::from_millis(50);
    let mut now = || start;
    let mut cap = FlushCap::new(deadline, Duration::from_millis(50), &mut now);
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

    assert_eq!(outcome, Some(Ok(())));
    assert_eq!(
        transported,
        Some(u64::MAX),
        "the saturated count must reach the worker callback as a u64 lower bound",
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
