//! Sinks that count writes, bytes, and completed records.
//!
//! These live beside the shared benchmark helpers so the file arm can
//! verify not just that bytes arrived but that every completed record's
//! line did, beneath the production `BufWriter` stack.

use std::{
    io::{self, Seek, SeekFrom, Write},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

use cap_std::fs::File;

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

/// A file that counts the writes, bytes, and lines that reach it.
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
}

impl Write for CountingFile {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.writes.fetch_add(1, Ordering::Relaxed);
        let written = self.file.write(buf)?;
        self.bytes.fetch_add(written, Ordering::Relaxed);
        let lines = buf.get(..written).map_or(0, |prefix| {
            prefix.iter().filter(|&&byte| byte == b'\n').count()
        });
        self.lines.fetch_add(lines, Ordering::Relaxed);
        Ok(written)
    }

    fn write_vectored(&mut self, bufs: &[io::IoSlice<'_>]) -> io::Result<usize> {
        self.writes.fetch_add(1, Ordering::Relaxed);
        let written = self.file.write_vectored(bufs)?;
        self.bytes.fetch_add(written, Ordering::Relaxed);
        self.lines
            .fetch_add(newlines_in_prefix(bufs, written), Ordering::Relaxed);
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
}

/// Wrap `file` so its writes are counted into `counters`.
pub(crate) fn counting_file(file: File, counters: &Counters) -> CountingFile {
    CountingFile {
        file,
        writes: Arc::clone(&counters.writes),
        bytes: Arc::clone(&counters.bytes),
        lines: Arc::clone(&counters.lines),
    }
}

impl Counters {
    /// Return `(writes, bytes, lines)` observed so far.
    pub(crate) fn snapshot(&self) -> (usize, usize, usize) {
        (
            self.writes.load(Ordering::Relaxed),
            self.bytes.load(Ordering::Relaxed),
            self.lines.load(Ordering::Relaxed),
        )
    }
}
