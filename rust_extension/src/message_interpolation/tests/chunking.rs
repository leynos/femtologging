//! Chunk-size independence for template admission.
//!
//! Production reads a template 1,024 code points at a time. These witnesses
//! need an interpreter, so they live outside the native property module and
//! run only in the `python` lane.

use pyo3::Python;
use pyo3::types::PyString;

use crate::message_interpolation::accounting::MESSAGE_BYTE_LIMIT;
use crate::message_interpolation::materialize::admit_template_in_chunks_for_test;

/// The template admit/refuse decision is independent of the chunk size.
///
/// An exactly fitting template is admitted and an overflowing or multibyte
/// template is refused at every chunk size, including scalar-at-a-time reads.
#[test]
fn template_admission_is_chunk_size_independent() {
    Python::attach(|py| {
        let limit = usize::try_from(MESSAGE_BYTE_LIMIT).expect("fits usize");
        let exact = "a".repeat(limit);
        let over = format!("{exact}a");
        let multibyte = "\u{20AC}".repeat(limit / 3 + 2);
        for chunk in [1, 2, 7, 64, 1024] {
            let cases = [
                (exact.as_str(), true),
                (over.as_str(), false),
                (multibyte.as_str(), false),
            ];
            for (text, expected) in cases {
                let value = PyString::new(py, text);
                let admitted = admit_template_in_chunks_for_test(&value, chunk)
                    .expect("admission does not raise for these inputs");
                assert_eq!(
                    admitted,
                    expected,
                    "chunk {chunk} decided {admitted} for a {}-byte template",
                    text.len()
                );
            }
        }
    });
}
