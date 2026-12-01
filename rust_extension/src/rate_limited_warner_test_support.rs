//! Shared test doubles for the rate-limited warner's child test modules.
//!
//! One clock is shared rather than copied because the interval, boundary and
//! ledger tests all drive the same seam. A second copy would drift from the
//! fixture the ordinary tests use for no benefit.

use std::sync::atomic::{AtomicU64, Ordering};

use super::Clock;

/// Atomic clock fixture that lets warning intervals advance deterministically.
pub(super) struct FakeClock {
    /// Current fake time in milliseconds.
    now: AtomicU64,
}

impl Default for FakeClock {
    fn default() -> Self {
        Self {
            now: AtomicU64::new(0),
        }
    }
}

impl Clock for FakeClock {
    fn now_millis(&self) -> u64 {
        self.now.load(Ordering::Relaxed)
    }
}

impl FakeClock {
    /// Move the fake time forward by `ms` milliseconds.
    pub(super) fn advance(&self, ms: u64) {
        self.now.fetch_add(ms, Ordering::Relaxed);
    }
}
