//! Instrumented writer used by the batching behaviour scenarios.
//!
//! The writer records every accepted byte and every flush, and can hold its
//! first submission at a one-shot gate. That lets a scenario observe ordering
//! and the flush barrier rather than infer them from scheduling. The gate
//! keeps both of its flags under one mutex, because Rust requires a condition
//! variable to be used with a single mutex.

use std::io::{self, Seek, SeekFrom, Write};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Bytes each writer call accepts when the scenario caps progress.
pub(super) const SHORT_WRITE_BYTES: usize = 3;

/// One observed writer operation.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Event {
    /// Bytes accepted by a write call.
    Written(Vec<u8>),
    /// A flush call.
    Flushed,
}

/// A one-shot gate that holds the first submission open.
///
/// The writer reaches `entered` and blocks until `released`, so a scenario can
/// prove the flush acknowledgement is still pending while a write is in
/// flight. Both flags share one mutex because they share one condition
/// variable, which Rust requires.
#[derive(Default)]
pub(crate) struct WriteGate {
    /// Whether the writer has arrived, and whether it may proceed.
    state: Mutex<GateState>,
    /// Signalled on arrival or release.
    changed: std::sync::Condvar,
}

/// Gate flags guarded by the gate's one mutex.
#[derive(Default)]
struct GateState {
    /// Whether the first gated write has arrived.
    is_entered: bool,
    /// Whether the scenario has released the writer.
    is_released: bool,
}

impl WriteGate {
    /// Block until released; later calls return immediately.
    pub(crate) fn pass(&self) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.is_released {
            return;
        }
        state.is_entered = true;
        self.changed.notify_all();
        while !state.is_released {
            state = self
                .changed
                .wait(state)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
    }

    /// Wait until the writer has reached the gate.
    pub(crate) fn wait_entered(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        while !state.is_entered {
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            let (next, _) = self
                .changed
                .wait_timeout(state, deadline - now)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state = next;
        }
        true
    }

    /// Release the writer.
    pub(crate) fn release(&self) {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_released = true;
        self.changed.notify_all();
    }
}

/// Instrumented writer shared between the worker and the scenario.
#[derive(Clone, Default)]
pub(crate) struct Recorder {
    /// Accepted bytes and flush events in order.
    events: Arc<Mutex<Vec<Event>>>,
    /// Maximum bytes accepted per call; `usize::MAX` accepts everything.
    limit: Option<usize>,
    /// A one-shot gate the first `write` waits on, when the scenario uses one.
    gate: Option<Arc<WriteGate>>,
}

impl Recorder {
    /// A recorder that accepts at most [`SHORT_WRITE_BYTES`] per call.
    pub(crate) fn short() -> Self {
        Self {
            limit: Some(SHORT_WRITE_BYTES),
            ..Self::default()
        }
    }

    /// A recorder that holds its first write open until released.
    pub(crate) fn gated() -> (Self, Arc<WriteGate>) {
        let gate = Arc::new(WriteGate::default());
        let recorder = Self {
            gate: Some(Arc::clone(&gate)),
            ..Self::default()
        };
        (recorder, gate)
    }

    /// Append one event, recovering from poisoning as the bytes remain valid.
    fn record(&self, event: Event) {
        self.events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(event);
    }

    /// Return the accepted bytes concatenated.
    pub(crate) fn text(&self) -> String {
        let events = self
            .events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut bytes = Vec::new();
        for event in events.iter() {
            if let Event::Written(chunk) = event {
                bytes.extend_from_slice(chunk);
            }
        }
        String::from_utf8(bytes).expect("formatted output must be UTF-8")
    }

    /// Number of flush events observed.
    pub(crate) fn flushes(&self) -> usize {
        self.events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .filter(|event| **event == Event::Flushed)
            .count()
    }
}

impl Write for Recorder {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if let Some(gate) = self.gate.as_ref() {
            gate.pass();
        }
        let limit = self.limit.unwrap_or(usize::MAX);
        let accepted = limit.min(buf.len());
        if accepted == 0 && !buf.is_empty() {
            return Err(io::Error::from(io::ErrorKind::WriteZero));
        }
        let accepted_bytes = buf.get(..accepted).unwrap_or(buf);
        self.record(Event::Written(accepted_bytes.to_vec()));
        Ok(accepted)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.record(Event::Flushed);
        Ok(())
    }
}

impl Seek for Recorder {
    fn seek(&mut self, _pos: SeekFrom) -> io::Result<u64> {
        Err(io::Error::from(io::ErrorKind::Unsupported))
    }
}
