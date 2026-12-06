//! Tests for fileConfig parsing, decoding, and source-handling limits.

use super::{
    BoundedRead, MAX_INI_BYTES, decode_contents, decode_utf8, parse_ini_file, parse_sections,
    read_bounded,
};

use pyo3::exceptions::{
    PyFileNotFoundError, PyIOError, PyLookupError, PyRuntimeError, PyUnicodeDecodeError,
};
use pyo3::prelude::*;
use pyo3::types::PyAnyMethods;
use rstest::rstest;
use std::ffi::CString;
use std::io::{self, Cursor, ErrorKind, Read, Write};
use std::sync::Mutex;
use tempfile::NamedTempFile;

static LOCALE_MUTATION_GUARD: Mutex<()> = Mutex::new(());

/// A reader that records how many bytes were consumed from its inner source.
struct CountingReader<R> {
    /// The wrapped source, which may produce bytes indefinitely.
    inner: R,
    /// Total bytes returned by `read` so far.
    consumed: u64,
}

impl<R: Read> Read for CountingReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let count = self.inner.read(buf)?;
        self.consumed += count as u64;
        Ok(count)
    }
}

/// A reader that yields a fixed number of bytes and then fails.
struct FailingReader {
    /// Bytes still to be yielded before the simulated failure.
    remaining: usize,
}

impl Read for FailingReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.remaining == 0 {
            return Err(io::Error::other("simulated read failure"));
        }
        let count = self.remaining.min(buf.len());
        self.remaining -= count;
        buf[..count].fill(b'a');
        Ok(count)
    }
}

/// Write `contents` to a fresh temporary file and return its handle.
fn write_temp_file(contents: &[u8]) -> NamedTempFile {
    let mut file = NamedTempFile::new().expect("create temp ini file");
    file.write_all(contents).expect("write ini contents");
    file
}

/// Build valid INI content of exactly `size` bytes, padded with a comment.
fn ini_contents_of_size(size: usize) -> Vec<u8> {
    const PREFIX: &[u8] = b"[loggers]\nkeys = root\n\n[logger_root]\nlevel = INFO\n";
    assert!(size >= PREFIX.len(), "INI size must fit the fixed prefix");
    let mut contents = Vec::with_capacity(size);
    contents.extend_from_slice(PREFIX);
    contents.resize(size, b'#');
    contents
}

/// Render the Python exception's text for assertions.
fn error_text(py: Python<'_>, err: &PyErr) -> String {
    err.value(py).to_string()
}

/// Whether `err` is a `FileNotFoundError`.
fn is_not_found(py: Python<'_>, err: &PyErr) -> bool {
    err.is_instance_of::<PyFileNotFoundError>(py)
}

/// Whether `err` is an `OSError`, pyo3's `PyIOError`.
fn is_os_error(py: Python<'_>, err: &PyErr) -> bool {
    err.is_instance_of::<PyIOError>(py)
}

/// Whether `err` is a `RuntimeError`.
fn is_runtime_error(py: Python<'_>, err: &PyErr) -> bool {
    err.is_instance_of::<PyRuntimeError>(py)
}

/// Parse `path`, assert `expected_type`, and return the exception text.
fn parse_ini_error_text(path: &str, expected_type: fn(Python<'_>, &PyErr) -> bool) -> String {
    Python::attach(|py| {
        let err = parse_ini_file(py, path, None).expect_err("an invalid source must fail");
        assert!(expected_type(py, &err), "unexpected exception type");
        error_text(py, &err)
    })
}

// Generated range properties that complement the named boundary cases.
#[path = "file_config_property_tests.rs"]
mod property;

#[rstest]
fn parses_sections_in_order() {
    let contents = r#"[DEFAULT]
key = value

[loggers]
keys = root

[logger_root]
level = INFO
"#;
    let parsed = parse_sections("config.ini", contents).expect("parse_sections succeeds");
    let names: Vec<_> = parsed.iter().map(|(name, _)| name).collect();
    assert_eq!(
        names,
        &["DEFAULT", "loggers", "logger_root"],
        "the section names must keep document order"
    );
    assert_eq!(
        parsed[0].1[0],
        ("key".to_owned(), "value".to_owned()),
        "the first DEFAULT entry must be parsed"
    );
}

#[rstest]
fn decode_rejects_unknown_encoding() {
    Python::attach(|py| {
        let err = decode_contents(py, b"data", Some("does-not-exist"))
            .expect_err("expected lookup failure");
        assert!(
            err.is_instance_of::<PyLookupError>(py),
            "an unknown encoding must raise LookupError"
        );
    });
}

#[rstest]
fn read_bounded_accepts_input_at_the_limit() {
    let outcome = read_bounded(Cursor::new(b"12345".to_vec()), 5).expect("bounded read succeeds");
    assert_eq!(outcome, BoundedRead::Complete(b"12345".to_vec()));
}

#[rstest]
fn read_bounded_rejects_input_past_the_limit() {
    let outcome = read_bounded(Cursor::new(b"123456".to_vec()), 5).expect("bounded read succeeds");
    assert_eq!(outcome, BoundedRead::TooLarge);
}

/// The buffer is reserved at the budget, so vector doubling cannot exceed it.
#[rstest]
fn read_bounded_caps_buffer_capacity_at_the_budget() {
    let outcome = read_bounded(Cursor::new(vec![b'a'; 16]), 16).expect("bounded read succeeds");
    let BoundedRead::Complete(bytes) = outcome else {
        panic!("expected a complete read at the limit");
    };
    assert_eq!(bytes.len(), 16);
    assert!(
        bytes.capacity() <= 17,
        "buffer capacity {} exceeded the 17-byte budget",
        bytes.capacity()
    );
}

#[rstest]
fn read_bounded_returns_empty_input_unchanged() {
    let outcome = read_bounded(Cursor::new(Vec::new()), 5).expect("bounded read succeeds");
    assert_eq!(outcome, BoundedRead::Complete(Vec::new()));
}

#[rstest]
fn read_bounded_stops_an_endless_source() {
    let mut source = CountingReader {
        inner: io::repeat(b'a'),
        consumed: 0,
    };
    let outcome = read_bounded(&mut source, 16).expect("bounded read succeeds");
    assert_eq!(outcome, BoundedRead::TooLarge);
    assert!(
        source.consumed <= 17,
        "bounded read consumed {} bytes for a limit of 16",
        source.consumed
    );
}

#[rstest]
fn read_bounded_propagates_io_failures() {
    let err = read_bounded(FailingReader { remaining: 3 }, 16)
        .expect_err("a failing source must report its I/O error");
    assert_eq!(err.kind(), ErrorKind::Other);
}

#[rstest]
fn parse_ini_file_reads_from_disk() {
    let file = write_temp_file(
        b"[loggers]\nkeys = root\n\n[logger_root]\nlevel = INFO\nhandlers = console",
    );
    let path = file.path().display().to_string();
    Python::attach(|py| {
        let sections = parse_ini_file(py, &path, None).expect("should parse");
        assert_eq!(sections.len(), 2);
    });
}

#[rstest]
fn parse_ini_file_rejects_empty_file() {
    let file = NamedTempFile::new().expect("create temp ini file");
    let path = file.path().display().to_string();
    assert_eq!(
        parse_ini_error_text(&path, is_runtime_error),
        format!("{path} is an empty file")
    );
}

#[rstest]
fn parse_ini_file_accepts_a_source_at_the_size_limit() {
    let file = write_temp_file(&ini_contents_of_size(MAX_INI_BYTES));
    let path = file.path().display().to_string();
    Python::attach(|py| {
        let sections = parse_ini_file(py, &path, None)
            .expect("a source exactly at the size limit should parse");
        assert_eq!(sections.len(), 2);
    });
}

#[rstest]
fn parse_ini_file_rejects_a_source_past_the_size_limit() {
    let file = write_temp_file(&ini_contents_of_size(MAX_INI_BYTES + 1));
    let path = file.path().display().to_string();
    let text = parse_ini_error_text(&path, is_runtime_error);
    let expected = format!("exceeds the INI size limit of {MAX_INI_BYTES} bytes");
    assert!(text.contains(&expected), "unexpected error text: {text}");
}

#[rstest]
fn parse_ini_file_reports_a_missing_file() {
    let dir = tempfile::tempdir().expect("create temp dir");
    let path = dir.path().join("missing.ini").display().to_string();
    assert_eq!(
        parse_ini_error_text(&path, is_not_found),
        format!("{path} doesn't exist")
    );
}

#[cfg(unix)]
#[rstest]
fn parse_ini_file_rejects_a_directory() {
    let dir = tempfile::tempdir().expect("create temp dir");
    let path = dir.path().display().to_string();
    assert_eq!(
        parse_ini_error_text(&path, is_os_error),
        format!("{path} is not a regular file")
    );
}

#[cfg(unix)]
#[rstest]
fn parse_ini_file_rejects_a_device_source() {
    let path = "/dev/zero";
    assert_eq!(
        parse_ini_error_text(path, is_os_error),
        format!("{path} is not a regular file")
    );
}

#[rstest]
fn parse_ini_file_respects_locale_default() {
    let _guard = LOCALE_MUTATION_GUARD
        .lock()
        .expect("acquire locale mutation guard");
    let file = write_temp_file(
        b"[loggers]\nkeys = root\n\n[logger_root]\nlevel = INF\xC9\nhandlers = console",
    );
    let path = file.path().display().to_string();
    Python::attach(|py| {
        let locale = py.import("locale").expect("import locale module");
        let original = locale
            .getattr("getpreferredencoding")
            .expect("get locale.getpreferredencoding")
            .unbind();
        let expr =
            CString::new("lambda _=False: 'cp1252'").expect("create CString for locale shim");
        let shim = py
            .eval(expr.as_c_str(), None, None)
            .expect("evaluate locale shim");
        locale
            .setattr("getpreferredencoding", shim)
            .expect("patch locale encoding");

        let result = parse_ini_file(py, &path, None);

        locale
            .setattr("getpreferredencoding", original)
            .expect("restore locale encoding");

        let sections = result.expect("cp1252 default should parse");
        assert_eq!(sections.len(), 2);
    });
}

#[rstest]
fn decode_contents_handles_latin1() {
    Python::attach(|py| {
        let bytes = b"caf\xE9";
        let decoded = decode_contents(py, bytes, Some("latin1")).expect("latin1 decode");
        assert_eq!(decoded, "caf\u{e9}");
    });
}

#[rstest]
fn decode_utf8_reports_error_span() {
    Python::attach(|py| {
        let bytes = b"Hello\xFF\xFE";
        let err = decode_utf8(py, bytes).expect_err("invalid utf-8 must fail");
        let value = err
            .value(py)
            .cast::<PyUnicodeDecodeError>()
            .expect("unicode decode error");
        let start: isize = value
            .getattr("start")
            .expect("unicode decode error start")
            .extract()
            .expect("extract start");
        let end: isize = value
            .getattr("end")
            .expect("unicode decode error end")
            .extract()
            .expect("extract end");
        assert_eq!((start, end), (5, 6));
    });
}
