//! Closure observation for a completely full queue held behind a worker gate.

use std::thread;
use std::time::{Duration, Instant};

use _femtologging_rs::{
    FemtoFileHandler, FemtoHandlerTrait, FemtoLevel, FemtoLogRecord, HandlerError,
};

/// Scheduling boundaries exposed to the delayed-closer regression test.
pub(super) enum CloseObservation {
    /// The full queue rejected a probe before the sender was removed.
    Pending,
    /// Closure has been checked and the worker is about to be released.
    BeforeDrain,
}

/// Probe closure without adding bytes to the completely full, gated queue.
pub(super) fn probe_queue(handler: &FemtoFileHandler) -> Result<(), HandlerError> {
    handler.handle(FemtoLogRecord::new("probe", FemtoLevel::Info, "closure"))
}

/// Wait for sender removal, notifying the test whenever the queue remains full.
pub(super) fn wait_for_closed(
    handler: &FemtoFileHandler,
    timeout: Duration,
    mut on_pending: impl FnMut(),
) {
    let deadline = Instant::now() + timeout;
    loop {
        match probe_queue(handler) {
            Err(HandlerError::Closed) => break,
            Err(HandlerError::QueueFull) => {
                assert!(Instant::now() < deadline, "close must remove the sender");
                on_pending();
                thread::yield_now();
            }
            result => panic!("the gated queue must reject every probe: {result:?}"),
        }
    }
}
