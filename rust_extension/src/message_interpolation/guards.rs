//! Caller-thread re-entry guards for message conversion.
//!
//! Python conversion can call arbitrary user code, and that code can log
//! again. Without a guard, a `__str__` that logs would recurse until the stack
//! gave out. Two caller-thread guards stop that:
//!
//! - the **conversion guard** is active while a message is being converted. A
//!   nested call that would need conversion is counted and dropped before any
//!   record is built, filter runs, or dispatch happens.
//! - the **sentinel-dispatch guard** is active while the fixed failure sentinel
//!   travels through filters and dispatch. A filter that logs another failing
//!   message therefore cannot start a second conversion either.
//!
//! Both guards are thread-local, not logger state: two loggers on one thread
//! share them, and a logger used from two threads does not. Each guard resets on
//! every exit, including unwinding, which the [`ConversionGuard`] and
//! [`SentinelGuard`] drop implementations guarantee. The direct no-argument
//! string path bypasses both, because it calls no conversion hook.

use std::cell::Cell;

thread_local! {
    /// Whether message conversion is running on this thread.
    static CONVERSION_ACTIVE: Cell<bool> = const { Cell::new(false) };
    /// Whether a failure sentinel is being dispatched on this thread.
    static SENTINEL_DISPATCH_ACTIVE: Cell<bool> = const { Cell::new(false) };
}

/// Return whether a conversion or sentinel dispatch is active on this thread.
///
/// A call that needs conversion while this is true is a recursive attempt and
/// must be counted and dropped before record construction.
pub(crate) fn is_message_boundary_busy() -> bool {
    CONVERSION_ACTIVE.with(Cell::get) || SENTINEL_DISPATCH_ACTIVE.with(Cell::get)
}

/// An active conversion guard.
///
/// The value is held across the whole conversion, including cleanup of the
/// Python temporaries it created, because reference decrements can run
/// finalizers that log. Dropping it clears the flag, so every exit path — early
/// return, `?`, or unwinding — restores the thread's previous state as long as
/// the guard is not nested.
#[derive(Debug)]
pub(crate) struct ConversionGuard {
    /// Whether this guard was the one that set the flag.
    ///
    /// A caller never nests conversion guards, because the recursion check
    /// refuses a second conversion first. The field records that reasoning so a
    /// future nesting cannot silently clear an outer guard.
    owned: bool,
}

impl ConversionGuard {
    /// Enter the conversion guard, or report that a guard is already active.
    ///
    /// Returns `None` when conversion is already running on this thread; the
    /// caller then applies the count-once, drop-before-record policy rather
    /// than converting again.
    pub(crate) fn try_enter() -> Option<Self> {
        if is_message_boundary_busy() {
            return None;
        }
        CONVERSION_ACTIVE.with(|flag| flag.set(true));
        Some(Self { owned: true })
    }
}

impl Drop for ConversionGuard {
    fn drop(&mut self) {
        if self.owned {
            CONVERSION_ACTIVE.with(|flag| flag.set(false));
        }
    }
}

/// An active sentinel-dispatch guard.
///
/// Held across the synchronous filter and dispatch pipeline for a record whose
/// message is the failure sentinel, including the cleanup that follows it. A
/// nested call that needs conversion while this guard is active is counted and
/// dropped, so a sentinel filter cannot start another failing interpolation.
#[derive(Debug)]
pub(crate) struct SentinelGuard {
    /// Whether this guard set the flag and must clear it.
    owned: bool,
}

impl SentinelGuard {
    /// Enter the sentinel guard when no message-boundary work is already active.
    ///
    /// Returns `None` when either guard is already active on this thread. The
    /// caller then keeps the ordinary containment policy without nesting a
    /// second guard.
    pub(crate) fn try_enter() -> Option<Self> {
        if is_message_boundary_busy() {
            return None;
        }
        SENTINEL_DISPATCH_ACTIVE.with(|flag| flag.set(true));
        Some(Self { owned: true })
    }
}

impl Drop for SentinelGuard {
    fn drop(&mut self) {
        if self.owned {
            SENTINEL_DISPATCH_ACTIVE.with(|flag| flag.set(false));
        }
    }
}
