//! Rate-limited, recursion-resistant warnings for callback failures.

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
        let Some(_guard) = WarningActiveGuard::acquire(&self.0.warning_active) else {
            return;
        };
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

/// Resets the warning re-entrancy flag when the guarded callback returns.
struct WarningActiveGuard<'a>(&'a AtomicBool);

impl WarningActiveGuard<'_> {
    /// Acquire exclusive warning-callback activity, or return `None` if already active.
    fn acquire(active: &AtomicBool) -> Option<WarningActiveGuard<'_>> {
        active
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()
            .map(|_| WarningActiveGuard(active))
    }
}

impl Drop for WarningActiveGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    //! Tests for the callback-failure warning guard's ownership rule.

    use std::time::Duration;

    use crate::rate_limited_warner::RateLimitedWarner;

    use super::*;

    /// A warner with no interval, so every permitted report is due.
    fn warner_without_interval() -> CallbackFailureWarner {
        CallbackFailureWarner(Arc::new(CallbackFailureWarningState {
            rate_limiter: RateLimitedWarner::new(Duration::ZERO),
            warning_active: AtomicBool::new(false),
        }))
    }

    /// A refused guard must leave the failure pending rather than take it.
    ///
    /// The first warning is due because no interval has been claimed yet. With
    /// the guard held, the report must take nothing, and the next permitted
    /// report must include both failures.
    #[test]
    fn a_refused_guard_leaves_the_failure_count_pending() {
        let warner = CallbackFailureWarner::default();
        let held = WarningActiveGuard::acquire(&warner.0.warning_active)
            .expect("warning activity starts free");

        warner.report(|_| panic!("a refused report must not invoke its callback"));
        assert_eq!(
            warner.0.rate_limiter.pending_drops(),
            1,
            "a refused report must not take the count it just recorded",
        );

        drop(held);
        let mut reported = Vec::new();
        warner.report(|count| reported.push(count));
        assert_eq!(
            reported,
            vec![2],
            "the refused failure must be reported with the next permitted warning",
        );
    }

    /// A callback panic must reset the guard so later reports are not refused.
    #[test]
    fn a_panicking_callback_releases_the_guard() {
        let warner = warner_without_interval();
        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            warner.report(|_| panic!("the warning sink failed"));
        }));
        assert!(panicked.is_err(), "the callback should have panicked");

        let mut reported = Vec::new();
        warner.report(|count| reported.push(count));
        assert_eq!(
            reported,
            vec![1],
            "unwinding must reset the guard, leaving the next failure reportable",
        );
    }
}
