//! Regression and property tests for dispatch state across a fork rebind.
//!
//! After a fork a child must replace the pool it inherited, which means
//! rebinding `FemtoLogger::dispatch` exactly once even when two callers race.
//! `a_flush_reuses_state_published_before_its_reservation` holds a
//! `PidReservation` claimed first, simulates a caller that observed a stale
//! process id, and checks `dispatch_state_reserved_until` returns the shard
//! the winner published rather than rebinding a second time.
//!
//! A generated sequence then publishes shards and reads them back in order,
//! asserting that every reader observes the shard the last publication stored
//! and that a read in the owning process never claims a rebind reservation.

use std::sync::OnceLock;
use std::sync::atomic::Ordering;
use std::time::Duration;

use proptest::prelude::*;

use super::{DispatchState, FemtoLogger, PidReservation, Shard};
use crate::logger::flush_clock::FlushDeadline;

/// Shards every generated dispatch-state sequence publishes.
///
/// A case needs two distinct shards to observe a change, but starting a worker
/// per case would leave hundreds of threads alive for the rest of the test
/// binary. These two are started once, leaked for the binary's lifetime, and
/// shared by every case. Each `DispatchState` takes its own budget from the
/// shard, so cases do not share accounting.
fn dispatch_shards() -> [&'static Shard; 2] {
    static SHARDS: OnceLock<[&'static Shard; 2]> = OnceLock::new();
    *SHARDS.get_or_init(|| {
        [
            Box::leak(Box::new(
                Shard::start(0, 4).expect("first property shard should start"),
            )),
            Box::leak(Box::new(
                Shard::start(1, 4).expect("second property shard should start"),
            )),
        ]
    })
}

#[test]
fn a_flush_reuses_state_published_before_its_reservation() {
    let shard = Box::leak(Box::new(
        Shard::start(0, 4).expect("isolated dispatch shard should start"),
    ));
    let logger = FemtoLogger::assembled_for_test("fork-flush-race".to_owned(), shard);
    let process_id = std::process::id();
    let stale_process_id = process_id.wrapping_add(1);
    logger
        .dispatch
        .process_id
        .store(stale_process_id, Ordering::Release);

    // This read represents the stale observation made by the caller that is
    // delayed before it can claim the reservation.
    assert_eq!(
        logger.dispatch.process_id.load(Ordering::Acquire),
        stale_process_id
    );
    let winning_reservation =
        PidReservation::try_reserve(&logger.dispatch.starting_process, process_id)
            .expect("the first caller should claim the reservation");
    logger
        .dispatch
        .process_id
        .store(process_id, Ordering::Release);
    drop(winning_reservation);

    let delayed_reservation =
        PidReservation::try_reserve(&logger.dispatch.starting_process, process_id)
            .expect("the delayed caller should claim the released reservation");
    let shard_before = **logger.dispatch.shard.load();
    let deadline = FlushDeadline::system(Duration::from_secs(1));

    let handles = logger
        .dispatch_state_reserved_until(process_id, &deadline)
        .expect("a published dispatch state should remain available")
        .expect("the deadline should remain available");

    assert!(
        std::ptr::eq(handles.0, shard_before),
        "the delayed caller must reuse the published shard instead of rebinding again"
    );
    drop(delayed_reservation);
}

proptest! {
    #[test]
    fn every_reader_observes_the_last_published_shard(
        publish_second in prop::collection::vec(any::<bool>(), 1..32),
        published_process in any::<u32>(),
    ) {
        let [first, second] = dispatch_shards();
        let state = DispatchState::new(first);
        for choose_second in publish_second {
            let chosen = if choose_second { second } else { first };
            state.publish(chosen, published_process);
            let (observed, _) = state.handles();
            prop_assert!(
                std::ptr::eq(observed, chosen),
                "a reader must observe the shard the last publication stored"
            );
            prop_assert_eq!(
                state.process_id.load(Ordering::Acquire),
                published_process,
                "publication must record the publishing process"
            );
        }
    }

    #[test]
    fn a_read_in_the_owning_process_never_rebinds(reads in 1usize..64) {
        let shard = dispatch_shards()[0];
        let logger = FemtoLogger::assembled_for_test("repeat-dispatch".to_owned(), shard);
        // Plant a reservation owned by another process. An owning-process read
        // returns before the rebind path, so the word must stay untouched; an
        // implementation that entered that path would clear or replace it.
        let foreign_owner = std::process::id().wrapping_add(1).max(1);
        logger
            .dispatch
            .starting_process
            .store(foreign_owner, Ordering::Release);
        for _ in 0..reads {
            let (observed, _) = logger
                .dispatch_state()
                .expect("a read in the owning process should resolve");
            prop_assert!(
                std::ptr::eq(observed, shard),
                "a reader in the owning process must keep the published shard"
            );
            prop_assert_eq!(
                logger.dispatch.starting_process.load(Ordering::Acquire),
                foreign_owner,
                "a read in the owning process must not enter the rebind path"
            );
        }
    }
}
