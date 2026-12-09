//! Tests for the caller-thread message-boundary guards.
//!
//! These prove the two properties the guards exist for: a second conversion
//! cannot start while one is active, and each guard clears on every exit path,
//! including unwinding. They are single-threaded because the guards are
//! thread-local; the caller-thread re-entry behaviour across two loggers is a
//! Python subprocess scenario, not a native test.

use crate::message_interpolation::guards::{
    ConversionGuard, SentinelGuard, is_message_boundary_busy,
};

/// A fresh thread starts with no message-boundary work active.
#[test]
fn fresh_thread_is_not_busy() {
    assert!(!is_message_boundary_busy());
}

/// A conversion guard reports busy for as long as it is held.
#[test]
fn conversion_guard_reports_busy_while_held() {
    let guard = ConversionGuard::try_enter().expect("first conversion is admitted");
    assert!(is_message_boundary_busy());
    drop(guard);
    assert!(!is_message_boundary_busy());
}

/// A second conversion cannot start while the first is active.
#[test]
fn second_conversion_guard_is_refused() {
    let _guard = ConversionGuard::try_enter().expect("first conversion is admitted");
    assert!(ConversionGuard::try_enter().is_none());
}

/// A sentinel guard refuses a conversion while it is active.
#[test]
fn sentinel_guard_refuses_conversion() {
    let _sentinel = SentinelGuard::try_enter().expect("first sentinel dispatch is admitted");
    assert!(ConversionGuard::try_enter().is_none());
}

/// A conversion guard refuses a nested sentinel dispatch while it is active.
#[test]
fn conversion_guard_refuses_sentinel_dispatch() {
    let _conversion = ConversionGuard::try_enter().expect("first conversion is admitted");
    assert!(SentinelGuard::try_enter().is_none());
}

/// Dropping a guard during unwinding still clears it.
#[test]
fn guard_resets_during_unwinding() {
    let result = std::panic::catch_unwind(|| {
        let _guard = ConversionGuard::try_enter().expect("conversion admitted");
        panic!("simulated conversion panic");
    });
    assert!(result.is_err(), "the panic must propagate");
    assert!(
        !is_message_boundary_busy(),
        "the conversion guard must clear during unwinding"
    );
}

/// A later conversion is admitted once an earlier one exits.
#[test]
fn conversion_can_restart_after_exit() {
    {
        let _guard = ConversionGuard::try_enter().expect("first conversion is admitted");
    }
    let guard = ConversionGuard::try_enter().expect("conversion is admitted again");
    drop(guard);
    assert!(!is_message_boundary_busy());
}
