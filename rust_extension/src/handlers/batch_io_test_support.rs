//! Scripted writers and an independent byte oracle for batch I/O tests.

use std::collections::VecDeque;
use std::io::{self, IoSlice, Write};

use proptest::prelude::*;

/// A scripted writer response.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Reply {
    /// Accept this many bytes from the offered slices.
    Accept(usize),
    /// Report an interruption, expecting a retry.
    Interrupt,
    /// Report a terminal error of this kind.
    Fail(io::ErrorKind),
    /// Report a terminal error with an exact message.
    FailMessage(String),
}

/// Writer that plays back a fixed response sequence and records each offer.
#[derive(Default)]
pub(super) struct ScriptedWriter {
    /// Responses in order; once exhausted, every call accepts everything.
    script: VecDeque<Reply>,
    /// Bytes accepted, in the order the writer accepted them.
    pub(super) written: Vec<u8>,
    /// Lengths of every offered slice array, for boundedness assertions.
    pub(super) offered: Vec<usize>,
}

impl ScriptedWriter {
    /// Build a writer that follows `script`.
    pub(super) fn new(script: Vec<Reply>) -> Self {
        Self {
            script: script.into(),
            written: Vec::new(),
            offered: Vec::new(),
        }
    }
}

impl Write for ScriptedWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        // The scalar path is what the default `write_vectored` would fall back
        // to, so it shares the scripted behaviour rather than diverging from it.
        match self.next_reply() {
            Reply::Accept(count) => {
                let accepted = count.min(buf.len());
                self.written.extend(buf.iter().take(accepted).copied());
                Ok(accepted)
            }
            Reply::Interrupt => Err(io::Error::from(io::ErrorKind::Interrupted)),
            Reply::Fail(kind) => Err(io::Error::from(kind)),
            Reply::FailMessage(message) => Err(io::Error::other(message)),
        }
    }

    fn write_vectored(&mut self, bufs: &[IoSlice<'_>]) -> io::Result<usize> {
        self.offered.push(bufs.len());
        match self.next_reply() {
            Reply::Accept(count) => {
                let mut accepted = 0;
                for buf in bufs {
                    let take = count.saturating_sub(accepted).min(buf.len());
                    self.written.extend(buf.iter().take(take).copied());
                    accepted += take;
                    if accepted == count {
                        break;
                    }
                }
                Ok(accepted)
            }
            Reply::Interrupt => Err(io::Error::from(io::ErrorKind::Interrupted)),
            Reply::Fail(kind) => Err(io::Error::from(kind)),
            Reply::FailMessage(message) => Err(io::Error::other(message)),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl ScriptedWriter {
    /// Take the next scripted reply, defaulting to accepting everything.
    fn next_reply(&mut self) -> Reply {
        self.script.pop_front().unwrap_or(Reply::Accept(usize::MAX))
    }
}

/// Convert `parts` to owned record lines the helper accepts.
pub(super) fn records(parts: &[&[u8]]) -> Vec<Vec<u8>> {
    parts.iter().map(|part| part.to_vec()).collect()
}

/// Flatten the oracle's expected output for an error-free run.
pub(super) fn flattened(records: &[Vec<u8>]) -> Vec<u8> {
    records
        .iter()
        .flat_map(|line| line.iter().copied())
        .collect()
}

/// Writer that overrides only `write`, leaving the default vectored fallback.
#[derive(Default)]
pub(super) struct ScalarWriter {
    /// Bytes accepted so far.
    pub(super) written: Vec<u8>,
}

impl Write for ScalarWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.written.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }

    fn write_all(&mut self, buf: &[u8]) -> io::Result<()> {
        self.written.extend_from_slice(buf);
        Ok(())
    }
}

/// One generated schedule step: an accepted byte count or an interruption.
#[derive(Clone, Debug)]
pub(super) enum Step {
    /// Accept this many bytes.
    Accept(usize),
    /// Report an interruption.
    Interrupt,
}

/// Generate a schedule of bounded accepts and interruptions.
pub(super) fn schedule() -> impl Strategy<Value = Vec<Step>> {
    prop::collection::vec(
        prop_oneof![(0usize..=64).prop_map(Step::Accept), Just(Step::Interrupt),],
        0..24,
    )
}

/// Compute accepted bytes independently of record and cursor boundaries.
///
/// Zero progress terminates immediately. When the script is exhausted, the
/// writer accepts everything left; interruptions never consume bytes.
pub(super) fn oracle(lines: &[Vec<u8>], schedule: &[Step]) -> Vec<u8> {
    let mut flat = flattened(lines);
    let mut accepted = 0usize;
    for step in schedule {
        if accepted == flat.len() {
            return flat;
        }
        match step {
            Step::Accept(0) => {
                flat.truncate(accepted);
                return flat;
            }
            Step::Accept(count) => accepted = (accepted + count).min(flat.len()),
            Step::Interrupt => {}
        }
    }
    flat
}

impl From<&Step> for Reply {
    fn from(step: &Step) -> Self {
        match step {
            Step::Accept(count) => Self::Accept(*count),
            Step::Interrupt => Self::Interrupt,
        }
    }
}
