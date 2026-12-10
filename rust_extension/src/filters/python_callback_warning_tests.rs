//! Tests for the callback-warning re-entrancy guard.
//!
//! A zero-interval limiter makes every report eligible to warn, so each case
//! observes the guard without waiting. The tests cover release on normal
//! return and on unwind, and refusal of a report made from inside a warning
//! callback.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use super::{CallbackFailureWarner, CallbackFailureWarningState};
use crate::rate_limited_warner::RateLimitedWarner;

/// Build a warner whose zero interval lets every report reach its callback.
fn immediate_warner() -> CallbackFailureWarner {
    CallbackFailureWarner(Arc::new(CallbackFailureWarningState {
        rate_limiter: RateLimitedWarner::new(Duration::ZERO),
        warning_active: AtomicBool::new(false),
    }))
}

/// A returning callback releases the flag for the next report.
#[test]
fn a_normal_return_releases_the_reentrancy_flag() {
    let warner = immediate_warner();
    let mut warning_counts = Vec::new();

    warner.report(|count| warning_counts.push(count));
    warner.report(|count| warning_counts.push(count));

    assert_eq!(
        warning_counts,
        vec![1, 1],
        "each report must reach its warning callback once the previous one returned"
    );
    assert!(
        !warner.0.warning_active.load(Ordering::Acquire),
        "the guard must reset the flag when the callback returns"
    );
}

/// A report from inside a callback is refused until the outer one returns.
#[test]
fn a_reentrant_report_is_refused_while_the_outer_callback_runs() {
    let warner = immediate_warner();
    let nested = warner.clone();
    let outer_runs = AtomicUsize::new(0);
    let nested_runs = AtomicUsize::new(0);

    warner.report(|_| {
        outer_runs.fetch_add(1, Ordering::Relaxed);
        nested.report(|_| {
            nested_runs.fetch_add(1, Ordering::Relaxed);
        });
    });

    assert_eq!(outer_runs.load(Ordering::Relaxed), 1);
    assert_eq!(
        nested_runs.load(Ordering::Relaxed),
        0,
        "a warning reported from inside a warning callback must be refused"
    );

    warner.report(|_| {
        nested_runs.fetch_add(1, Ordering::Relaxed);
    });
    assert_eq!(
        nested_runs.load(Ordering::Relaxed),
        1,
        "the next report after the outer callback returns must enter"
    );
}

/// Unwinding through a warning callback releases the flag.
#[test]
fn a_caught_panic_releases_the_reentrancy_flag() {
    let warner = immediate_warner();
    let panicking = warner.clone();

    let result = catch_unwind(AssertUnwindSafe(|| {
        panicking.report(|_| panic!("warning callback failed"));
    }));

    assert!(result.is_err(), "the panic must reach the catch");
    assert!(
        !warner.0.warning_active.load(Ordering::Acquire),
        "the guard must reset the flag while unwinding"
    );

    let mut warning_counts = Vec::new();
    warner.report(|count| warning_counts.push(count));
    assert_eq!(
        warning_counts,
        vec![1],
        "a report after the caught panic must reach its warning callback"
    );
}

/// A refused report takes no count, so its failure stays pending.
///
/// The guard is acquired before the destructive take, not inside the warning
/// callback. Holding the flag here models another warning already in progress;
/// the refused failure must remain available to the next permitted report.
#[test]
fn a_refused_report_leaves_its_failure_count_pending() {
    let warner = immediate_warner();
    warner.0.warning_active.store(true, Ordering::Release);
    let mut warning_counts = Vec::new();

    warner.report(|count| warning_counts.push(count));
    assert!(
        warning_counts.is_empty(),
        "a refused report must not invoke its callback"
    );
    assert_eq!(
        warner.0.rate_limiter.pending_drops(),
        1,
        "a refused report must not take the count it just recorded"
    );

    warner.0.warning_active.store(false, Ordering::Release);
    warner.report(|count| warning_counts.push(count));
    assert_eq!(
        warning_counts,
        vec![2],
        "the refused failure must be reported with the next permitted warning"
    );
}
