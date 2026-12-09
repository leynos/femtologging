//! The message interpolation style selector shared by every build.
//!
//! The selector is validated in both feature configurations: the Python
//! message boundary uses it to choose an interpolation path, and a build
//! without that boundary still rejects an invalid selector before the level
//! gate instead of silently accepting it. Keeping the enum and its parser in
//! this always-compiled module lets both paths share one implementation and
//! one set of tests.

use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;

/// Which message interpolation syntax the caller selected.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum MessageStyle {
    /// Python percent interpolation, the default.
    Percent,
    /// Python brace interpolation, selected explicitly.
    Brace,
}

impl MessageStyle {
    /// Resolve an already-extracted `message_style` string to a supported style.
    ///
    /// Extraction to a Rust `String` already rejected every non-string value
    /// with `TypeError`, including `None`, so this only has to reject a string
    /// that is neither `"%"` nor `"{"` with `ValueError`. The failure is
    /// checked before the level gate, so a disabled call still reports an
    /// invalid selector exactly as an enabled one does.
    pub(crate) fn from_name(name: &str) -> PyResult<Self> {
        match name {
            "%" => Ok(Self::Percent),
            "{" => Ok(Self::Brace),
            _ => Err(PyValueError::new_err("message_style must be '%' or '{'")),
        }
    }
}
