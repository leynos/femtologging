//! Sinks that count writes, bytes, and completed records, and capture a
//! bounded prefix of the exact output.
//!
//! They live beside the shared benchmark helpers so every arm can verify not
//! just that bytes arrived but that the first burst's content was exactly the
//! formatted records, beneath the production `BufWriter` stack where that
//! applies. Bounding the capture keeps a long Criterion measurement from
//! retaining every burst.

use std::{
    io::{self, Seek, SeekFrom, Write},
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

use _femtologging_rs::{DefaultFormatter, FemtoFormatter, FemtoLogRecord};
use cap_std::fs::File;

/// The exact formatted bytes one burst of `records` must produce.
pub(crate) fn formatted_burst(records: &[FemtoLogRecord]) -> Vec<u8> {
    let formatter = DefaultFormatter;
    let mut bytes = Vec::new();
    for record in records {
        bytes.extend_from_slice(formatter.format(record).as_bytes());
        bytes.push(b'\n');
    }
    bytes
}

/// Count newline bytes in the accepted prefix of `bufs`.
fn newlines_in_prefix(bufs: &[io::IoSlice<'_>], written: usize) -> usize {
    let mut remaining = written;
    let mut lines = 0;
    for buf in bufs {
        let take = remaining.min(buf.len());
        lines += buf.get(..take).map_or(0, |prefix| {
            prefix.iter().filter(|&&byte| byte == b'\n').count()
        });
        remaining -= take;
        if remaining == 0 {
            break;
        }
    }
    lines
}

/// Append accepted bytes to `capture` until its limit is reached.
fn capture_bytes(capture: &Mutex<Vec<u8>>, limit: usize, bytes: &[u8]) {
    if limit == 0 {
        return;
    }
    let mut buffer = capture
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let room = limit.saturating_sub(buffer.len());
    let take = room.min(bytes.len());
    if let Some(prefix) = bytes.get(..take) {
        buffer.extend_from_slice(prefix);
    }
}

/// Append the accepted prefix of `bufs` to `capture` until its limit.
fn capture_slices(
    capture: &Mutex<Vec<u8>>,
    limit: usize,
    bufs: &[io::IoSlice<'_>],
    written: usize,
) {
    if limit == 0 {
        return;
    }
    let mut remaining = written;
    for buf in bufs {
        let take = remaining.min(buf.len());
        if let Some(prefix) = buf.get(..take) {
            capture_bytes(capture, limit, prefix);
        }
        remaining -= take;
        if remaining == 0 {
            break;
        }
    }
}

/// A file that counts and captures the writes that reach it.
///
/// The counter sits beneath the handler's `BufWriter`, so it reports the writes
/// that survive buffering rather than the calls the worker made. Every
/// formatted record ends in exactly one newline, so the line count is the
/// completed-record count.
pub(crate) struct CountingFile {
    /// The real file receiving the bytes.
    file: File,
    /// Writes that reached the file.
    writes: Arc<AtomicUsize>,
    /// Bytes that reached the file.
    bytes: Arc<AtomicUsize>,
    /// Newlines that reached the file.
    lines: Arc<AtomicUsize>,
    /// The first `capture_limit` accepted bytes.
    capture: Arc<Mutex<Vec<u8>>>,
    /// Bytes to capture, or zero to disable capture.
    capture_limit: usize,
}

impl CountingFile {
    /// Account for `written` accepted bytes of `buf`.
    fn note(&self, buf: &[u8], written: usize) {
        self.bytes.fetch_add(written, Ordering::Relaxed);
        let lines = buf.get(..written).map_or(0, |prefix| {
            prefix.iter().filter(|&&byte| byte == b'\n').count()
        });
        self.lines.fetch_add(lines, Ordering::Relaxed);
        if let Some(prefix) = buf.get(..written) {
            capture_bytes(&self.capture, self.capture_limit, prefix);
        }
    }
}

impl Write for CountingFile {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.writes.fetch_add(1, Ordering::Relaxed);
        let written = self.file.write(buf)?;
        self.note(buf, written);
        Ok(written)
    }

    fn write_vectored(&mut self, bufs: &[io::IoSlice<'_>]) -> io::Result<usize> {
        self.writes.fetch_add(1, Ordering::Relaxed);
        let written = self.file.write_vectored(bufs)?;
        self.bytes.fetch_add(written, Ordering::Relaxed);
        self.lines
            .fetch_add(newlines_in_prefix(bufs, written), Ordering::Relaxed);
        capture_slices(&self.capture, self.capture_limit, bufs, written);
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

impl Seek for CountingFile {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.file.seek(pos)
    }
}

/// Counters read back after a timed run.
#[derive(Clone, Default)]
pub(crate) struct Counters {
    /// Writes that reached the underlying sink.
    writes: Arc<AtomicUsize>,
    /// Bytes that reached the underlying sink.
    bytes: Arc<AtomicUsize>,
    /// Newlines that reached the underlying sink.
    lines: Arc<AtomicUsize>,
    /// The first `capture_limit` accepted bytes.
    capture: Arc<Mutex<Vec<u8>>>,
    /// Bytes to capture, or zero to disable capture.
    capture_limit: usize,
}

/// Wrap `file` so its writes are counted into `counters`.
pub(crate) fn counting_file(file: File, counters: &Counters) -> CountingFile {
    CountingFile {
        file,
        writes: Arc::clone(&counters.writes),
        bytes: Arc::clone(&counters.bytes),
        lines: Arc::clone(&counters.lines),
        capture: Arc::clone(&counters.capture),
        capture_limit: counters.capture_limit,
    }
}

impl Counters {
    /// Build counters that also capture the first `limit` bytes.
    pub(crate) fn capturing(limit: usize) -> Self {
        Self {
            capture_limit: limit,
            ..Self::default()
        }
    }

    /// Return `(writes, bytes, lines)` observed so far.
    pub(crate) fn snapshot(&self) -> (usize, usize, usize) {
        (
            self.writes.load(Ordering::Relaxed),
            self.bytes.load(Ordering::Relaxed),
            self.lines.load(Ordering::Relaxed),
        )
    }

    /// Return the captured prefix of the output.
    pub(crate) fn captured(&self) -> Vec<u8> {
        self.capture
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Discard the captured prefix so the next burst can be checked.
    pub(crate) fn reset_capture(&self) {
        self.capture
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
    }
}

/// In-memory stream sink that counts and captures a bounded prefix.
#[derive(Clone, Default)]
pub(crate) struct SharedSink {
    /// Bytes accepted by the worker.
    bytes: Arc<AtomicUsize>,
    /// Newlines accepted by the worker.
    lines: Arc<AtomicUsize>,
    /// The first `capture_limit` accepted bytes.
    capture: Arc<Mutex<Vec<u8>>>,
    /// Bytes to capture, or zero to disable capture.
    capture_limit: usize,
}

impl SharedSink {
    /// Build a sink that also captures the first `limit` bytes.
    pub(crate) fn capturing(limit: usize) -> Self {
        Self {
            capture_limit: limit,
            ..Self::default()
        }
    }

    /// Return how many bytes the worker wrote.
    pub(crate) fn len(&self) -> usize {
        self.bytes.load(Ordering::Relaxed)
    }

    /// Return how many newlines the worker wrote.
    ///
    /// Every formatted record ends in exactly one newline, so this is the
    /// completed-record count.
    pub(crate) fn newlines(&self) -> usize {
        self.lines.load(Ordering::Relaxed)
    }

    /// Return the captured prefix of the output.
    pub(crate) fn captured(&self) -> Vec<u8> {
        self.capture
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Discard the captured prefix so the next burst can be checked.
    pub(crate) fn reset_capture(&self) {
        self.capture
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
    }

    /// Account for one accepted chunk.
    fn note(&self, bytes: &[u8]) {
        self.bytes.fetch_add(bytes.len(), Ordering::Relaxed);
        let lines = bytes.iter().filter(|&&byte| byte == b'\n').count();
        self.lines.fetch_add(lines, Ordering::Relaxed);
        capture_bytes(&self.capture, self.capture_limit, bytes);
    }
}

impl Write for SharedSink {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.note(buf);
        Ok(buf.len())
    }

    fn write_vectored(&mut self, bufs: &[io::IoSlice<'_>]) -> io::Result<usize> {
        let mut written = 0;
        for buf in bufs {
            self.note(buf);
            written += buf.len();
        }
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
