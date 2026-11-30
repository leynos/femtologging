//! Test-only hook that parks a dispatch caller while it holds a shard guard.
//!
//! The fork regression needs a fork to happen while another thread has
//! finished the shard's lock-free load and still holds the returned guard.
//! Python cannot observe that point, so
//! [`super::worker::DispatchState::handles`] calls [`park_after_shard_load`]
//! once the guard has been returned. The hook is compiled only for `python` +
//! `test-util` builds; production builds contain no call at all. A fork
//! *inside* the load or store operation is not forced by this hook; ADR-0007
//! audits that case rather than claiming this hook covers it.
//!
//! The parked thread detaches the interpreter before waiting, so the parent's
//! main thread can call `fork` while the guard is held. The child disarms the
//! hook before its own lookup; a child that cannot progress through the
//! inherited publication state fails its alarm rather than hanging the test.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, PoisonError};

use pyo3::prelude::*;

/// Whether the next shard load should park before copying the reference.
static ARMED: AtomicBool = AtomicBool::new(false);
/// Whether a caller has parked after the shard load.
static ENTERED: AtomicBool = AtomicBool::new(false);
/// Whether the parked caller may leave the shard load.
static RELEASED: Mutex<bool> = Mutex::new(false);
/// Wakes the parked caller when the test releases it.
static RELEASE_SIGNAL: Condvar = Condvar::new();

/// Arm the hook for the next shard load.
#[pyfunction]
pub(crate) fn arm_fork_guard_for_test() {
    *RELEASED.lock().unwrap_or_else(PoisonError::into_inner) = false;
    ENTERED.store(false, Ordering::Release);
    ARMED.store(true, Ordering::Release);
}

/// Report whether a caller has parked after the shard load.
#[pyfunction]
pub(crate) fn fork_guard_entered_for_test() -> bool {
    ENTERED.load(Ordering::Acquire)
}

/// Release a parked caller.
#[pyfunction]
pub(crate) fn release_fork_guard_for_test() {
    release();
}

/// Disarm the hook in a fork child without touching the release mutex.
///
/// The child inherits whichever mutex state the parent held at `fork`, so its
/// lookup must not depend on acquiring it. The parked caller has already
/// swapped `ARMED` to false; clearing it again keeps a later child lookup from
/// parking. The parent, not the child, releases the parked caller.
#[pyfunction]
pub(crate) fn disarm_fork_guard_for_test() {
    ARMED.store(false, Ordering::Release);
}

/// Set the release flag and wake the parked caller.
fn release() {
    *RELEASED.lock().unwrap_or_else(PoisonError::into_inner) = true;
    RELEASE_SIGNAL.notify_all();
}

/// Park the calling dispatch thread after its shard guard is taken.
///
/// The first load after [`arm_fork_guard_for_test`] parks; later loads pass
/// through. The interpreter is detached while parked so the test's main
/// thread can fork.
pub(crate) fn park_after_shard_load() {
    if !ARMED.swap(false, Ordering::AcqRel) {
        return;
    }
    ENTERED.store(true, Ordering::Release);
    let wait = || {
        let mut released = RELEASED.lock().unwrap_or_else(PoisonError::into_inner);
        while !*released {
            released = RELEASE_SIGNAL
                .wait(released)
                .unwrap_or_else(PoisonError::into_inner);
        }
    };
    if Python::try_attach(|py| py.detach(wait)).is_none() {
        wait();
    }
}
