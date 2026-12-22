//! Snapshot of deterministic message-only handler output.
//!
//! The snapshot pins the exact persisted bytes for a formatter whose output
//! contains no timestamps or other volatile content. Choosing a deterministic
//! formatter, rather than deleting meaningful fields from the assertion, is
//! what keeps the snapshot stable; a batching change that reorders, duplicates,
//! or drops a line still fails it.

use std::io::{Seek, SeekFrom, Write};
use std::sync::{Arc, Mutex};

use _femtologging_rs::{
    DefaultFormatter, FemtoFileHandler, FemtoHandlerTrait, FemtoLevel, FemtoLogRecord,
    OverflowPolicy, TestConfig,
};

/// Records whose rendering exercises Unicode, empty messages, and newlines.
const MESSAGES: &[&str] = &[
    "plain",
    "",
    "unicode — café 你好",
    "embedded\nnewline",
    "trailing spaces   ",
];

/// In-memory writer the handler owns a clone of.
#[derive(Clone, Default)]
struct SharedBuffer {
    /// Bytes accepted by the worker.
    bytes: Arc<Mutex<Vec<u8>>>,
}

impl Write for SharedBuffer {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.bytes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Seek for SharedBuffer {
    fn seek(&mut self, _pos: SeekFrom) -> std::io::Result<u64> {
        Err(std::io::Error::from(std::io::ErrorKind::Unsupported))
    }
}

/// Persist every message through a batched handler and return the bytes.
fn render_batched() -> String {
    let buffer = SharedBuffer::default();
    let mut config = TestConfig::new(buffer.clone(), DefaultFormatter);
    config.capacity = 16;
    // Periodic flushing is disabled so only the explicit flush makes the
    // records visible; the snapshot then shows the complete output.
    config.flush_interval = 0;
    config.overflow_policy = OverflowPolicy::Drop;
    let handler = FemtoFileHandler::with_writer_for_test(config);

    for message in MESSAGES {
        handler
            .handle(FemtoLogRecord::new("core", FemtoLevel::Info, message))
            .expect("the queue must accept the record");
    }
    assert!(handler.flush(), "the snapshot flush must be acknowledged");
    handler.close();

    let bytes = buffer
        .bytes
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    String::from_utf8(bytes).expect("formatted output must be UTF-8")
}

/// Pin the batched handler's exact output bytes.
#[test]
fn batched_message_output_matches_snapshot() {
    // `assert_snapshot!` with an expression snapshots its `Debug` rendering,
    // which would escape the message text a second time. Snapshotting the
    // borrowed string records the bytes the handler actually wrote.
    let rendered = render_batched();
    insta::assert_snapshot!(rendered);
}

/// Guard the fixture's byte shape: every message renders exactly one line.
///
/// The default formatter escapes line separators, so the message containing a
/// newline is written as a single line holding `\n` rather than splitting the
/// record across two.
#[test]
fn snapshot_fixture_has_the_expected_shape() {
    let rendered = render_batched();
    assert_eq!(
        rendered.lines().count(),
        MESSAGES.len(),
        "each message, including the one with a newline, renders exactly one line",
    );
    assert!(
        rendered.ends_with("trailing spaces   \n"),
        "the final record keeps its trailing spaces and newline",
    );
}
