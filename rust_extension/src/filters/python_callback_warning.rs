//! Rate-limited, recursion-resistant warnings for callback failures.
//!
//! A scope guard releases the re-entrancy flag when the reporting attempt
//! returns or unwinds, so a failing callback cannot leave later warnings
//! suppressed. An abort runs no destructors and therefore releases nothing.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::rate_limited_warner::RateLimitedWarner;

/// Shared warning state so cloned filters do not emit duplicate failure notices.
#[derive(Clone)]
pub(super) struct CallbackFailureWarner(Arc<CallbackFailureWarningState>);

/// Coordinates rate limiting and re-entrancy protection for callback warnings.
struct CallbackFailureWarningState {
    /// Counts callback failures and decides when a warning is due.
    rate_limiter: RateLimitedWarner,
    /// Prevents a warning callback from recursively reporting another warning.
    ///
    /// The guard resets it when the reporting attempt returns or unwinds; an
    /// abort leaves it set because destructors do not run.
    warning_active: AtomicBool,
}

impl CallbackFailureWarner {
    /// Record a failure and emit its summary only when rate limiting allows it.
    ///
    /// The recursion guard is acquired before the destructive take, not inside
    /// its callback. A failure whose warning is refused because another warning
    /// is already active therefore takes nothing: the count stays pending for
    /// the next permitted report instead of being taken and dropped.
    pub(super) fn report(&self, mut warning: impl FnMut(u64)) {
        self.0.rate_limiter.record_drop();
        if self
            .0
            .warning_active
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        // `Always` cleanup runs on return and unwind alike, so the flag is
        // released however the reporting attempt ends, short of an abort.
        let _reset = scopeguard::guard(&self.0.warning_active, |active| {
            active.store(false, Ordering::Release);
        });
        self.0.rate_limiter.warn_if_due(&mut warning);
    }
}

impl Default for CallbackFailureWarner {
    fn default() -> Self {
        Self(Arc::new(CallbackFailureWarningState {
            rate_limiter: RateLimitedWarner::default(),
            warning_active: AtomicBool::new(false),
        }))
    }
}

impl fmt::Debug for CallbackFailureWarner {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("CallbackFailureWarner")
    }
}

#[cfg(test)]
#[path = "python_callback_warning_tests.rs"]
mod tests;
