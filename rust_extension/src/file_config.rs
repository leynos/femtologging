//! INI parsing helpers exposed to Python.
//!
//! The Python `fileConfig` implementation delegates INI parsing to Rust so we
//! can reuse the `rust-ini` crate and keep the parser consistent across
//! platforms.

use encoding_rs::Encoding;
use ini::Ini;
use pyo3::exceptions::{
    PyFileNotFoundError, PyIOError, PyLookupError, PyRuntimeError, PyUnicodeDecodeError,
};
use pyo3::prelude::*;
use std::fs::File;
use std::io::{self, ErrorKind, Read};

/// Entries retained from one INI section, preserving the parser's key order.
type SectionEntries = Vec<(String, String)>;
/// Parsed INI sections paired with their entries, including the synthetic `DEFAULT` name.
type ParsedSections = Vec<(String, SectionEntries)>;

/// Largest INI source accepted, in raw bytes.
///
/// The limit is inclusive and counts bytes before decoding. It is enforced
/// while reading, not taken from metadata, because a special source can
/// report any size or keep supplying bytes indefinitely.
const MAX_INI_BYTES: usize = 1024 * 1024;

/// Outcome of reading an INI source under a byte budget.
#[derive(Debug, PartialEq, Eq)]
enum BoundedRead {
    /// The source ended without exceeding the byte budget.
    Complete(Vec<u8>),
    /// The source produced more bytes than the budget allows.
    TooLarge,
}

/// Read at most `limit` bytes from `source`, or report that it has more.
///
/// The buffer is reserved once at `limit + 1` bytes, so its capacity cannot
/// grow past the budget the way `Vec` doubling would allow. `Take` then caps
/// the bytes consumed, whatever the source reports or keeps producing.
fn read_bounded<R: Read>(source: R, limit: usize) -> io::Result<BoundedRead> {
    let budget = limit.saturating_add(1);
    let mut bytes = Vec::with_capacity(budget);
    source.take(budget as u64).read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        Ok(BoundedRead::TooLarge)
    } else {
        Ok(BoundedRead::Complete(bytes))
    }
}

/// Read, decode, and parse a Python `fileConfig` INI file without changing logger state.
///
/// The source must be a regular file; symlinks to regular files are followed,
/// while other file types raise `OSError`. Sources larger than
/// [`MAX_INI_BYTES`] raise `RuntimeError` before decoding or parsing. Missing
/// files, unknown encodings, decoding failures, empty files, and invalid INI
/// syntax are reported as Python exceptions before the caller can apply the
/// returned sections.
#[pyfunction]
pub(crate) fn parse_ini_file(
    py: Python<'_>,
    path: &str,
    encoding: Option<&str>,
) -> PyResult<ParsedSections> {
    let bytes = read_file_bytes(path)?;
    if bytes.is_empty() {
        return Err(PyRuntimeError::new_err(format!("{path} is an empty file")));
    }
    let text = decode_contents(py, &bytes, encoding)?;
    parse_sections(path, &text)
}

/// Read the raw bytes of `path`, enforcing the regular-file and size rules.
///
/// The source is opened once and its type is checked through that handle, so a
/// path replaced between a separate check and the read cannot substitute a
/// device or FIFO. Symlinks to regular files are followed by [`File::open`].
fn read_file_bytes(path: &str) -> PyResult<Vec<u8>> {
    let file = File::open(path).map_err(|err| read_error(path, &err))?;
    let metadata = file.metadata().map_err(|err| read_error(path, &err))?;
    if !metadata.file_type().is_file() {
        return Err(PyIOError::new_err(format!("{path} is not a regular file")));
    }
    match read_bounded(file, MAX_INI_BYTES).map_err(|err| read_error(path, &err))? {
        BoundedRead::Complete(bytes) => Ok(bytes),
        BoundedRead::TooLarge => Err(PyRuntimeError::new_err(format!(
            "{path} exceeds the INI size limit of {MAX_INI_BYTES} bytes"
        ))),
    }
}

/// Map one filesystem failure to the Python exception contract.
fn read_error(path: &str, err: &io::Error) -> PyErr {
    match err.kind() {
        ErrorKind::NotFound => PyFileNotFoundError::new_err(format!("{path} doesn't exist")),
        _ => PyIOError::new_err(format!("failed to read {path}: {err}")),
    }
}

/// Decode file bytes using the explicit encoding or Python's preferred encoding.
fn decode_contents<'a>(py: Python<'a>, bytes: &[u8], encoding: Option<&str>) -> PyResult<String> {
    match encoding {
        Some(label) => decode_with_encoding(py, bytes, label),
        None => {
            let label = preferred_encoding(py)?;
            decode_with_encoding(py, bytes, &label)
        }
    }
}

/// Ask Python for the locale-preferred encoding used when `fileConfig` omits one.
fn preferred_encoding(py: Python<'_>) -> PyResult<String> {
    let locale = py.import("locale")?;
    let func = locale.getattr("getpreferredencoding")?;
    func.call1((false,))?.extract::<String>()
}

/// Decodes UTF-8 directly so tests can exercise the same Python error shape as configured decoding.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "Used only in tests; production path calls decode_with_encoding"
    )
)]
fn decode_utf8(py: Python<'_>, bytes: &[u8]) -> PyResult<String> {
    match std::str::from_utf8(bytes) {
        Ok(text) => Ok(text.to_owned()),
        Err(err) => {
            let start = err.valid_up_to();
            let end = start + err.error_len().unwrap_or(1);
            Err(unicode_decode_err(
                py,
                &UnicodeDecodeErrorInfo {
                    encoding: "utf-8",
                    bytes,
                    start,
                    end,
                    reason: "invalid utf-8 sequence",
                },
            ))
        }
    }
}

/// Decode bytes with a named `encoding_rs` codec and preserve Unicode error details.
fn decode_with_encoding(py: Python<'_>, bytes: &[u8], label: &str) -> PyResult<String> {
    let normalized_label = label.trim().to_ascii_lowercase();
    let encoding = Encoding::for_label(normalized_label.as_bytes())
        .ok_or_else(|| PyLookupError::new_err(format!("unknown encoding {label}")))?;
    let (decoded, _, had_errors) = encoding.decode(bytes);
    if had_errors {
        // encoding_rs does not surface precise error offsets, so report the
        // entire byte range to keep Python's UnicodeDecodeError consistent.
        return Err(unicode_decode_err(
            py,
            &UnicodeDecodeErrorInfo {
                encoding: encoding.name(),
                bytes,
                start: 0,
                end: bytes.len(),
                reason: "decoding error",
            },
        ));
    }
    Ok(decoded.into_owned())
}

/// Describe the byte range and codec needed to construct a Python decode error.
struct UnicodeDecodeErrorInfo<'a> {
    /// Codec name reported by Python in the exception.
    encoding: &'a str,
    /// Original bytes retained for Python's `UnicodeDecodeError` payload.
    bytes: &'a [u8],
    /// First byte offset of the reported decoding failure.
    start: usize,
    /// Exclusive end offset, clamped when converted into the Python exception.
    end: usize,
    /// Human-readable reason attached to the decode failure.
    reason: &'a str,
}

/// Convert decoding details into the Python `UnicodeDecodeError` shape.
fn unicode_decode_err(_py: Python<'_>, info: &UnicodeDecodeErrorInfo<'_>) -> PyErr {
    PyUnicodeDecodeError::new_err((
        info.encoding.to_owned(),
        info.bytes.to_vec(),
        info.start,
        info.end.min(info.bytes.len()),
        info.reason.to_owned(),
    ))
}

/// Parse INI sections into owned entries while retaining section order.
///
/// The nameless section is exposed as `DEFAULT`; an empty nameless section is
/// omitted because it carries no configuration.
fn parse_sections(path: &str, text: &str) -> PyResult<ParsedSections> {
    let ini = Ini::load_from_str(text)
        .map_err(|err| PyRuntimeError::new_err(format!("{path} is invalid: {err}")))?;
    Ok(ini
        .iter()
        .filter_map(|(section, props)| {
            let entries: Vec<(String, String)> = props
                .iter()
                .map(|(key, value)| (key.to_owned(), value.to_owned()))
                .collect();
            if section.is_none() && entries.is_empty() {
                return None;
            }
            let name = section
                .map(|s| s.to_owned())
                .unwrap_or_else(|| "DEFAULT".to_owned());
            Some((name, entries))
        })
        .collect())
}

#[cfg(test)]
#[path = "file_config_tests.rs"]
mod tests;
