//! Log severity levels used by [`FemtoLogger`].
//!
//! This module defines the [`FemtoLevel`] enum and helper functions for
//! converting between strings and numeric representations so loggers can
//! efficiently filter records.

use pyo3::Borrowed;
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use std::fmt;
use std::io::Write;
use std::str::FromStr;

/// Severity of a log record, ordered from least (`Trace`) to most (`Critical`) severe.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Default)]
#[repr(u8)]
pub enum FemtoLevel {
    /// Fine-grained diagnostic detail, usually too noisy for production.
    Trace,
    /// Diagnostic information for investigating a specific problem.
    Debug,
    /// Routine events that describe normal operation. This is the default level.
    #[default]
    Info,
    /// An unexpected condition that the operation survived.
    Warn,
    /// An operation failed and needs attention.
    Error,
    /// A severe failure that may leave the program unable to continue.
    Critical,
}

impl fmt::Display for FemtoLevel {
    /// Write the canonical name [`FemtoLevel::as_str`] already defines.
    ///
    /// One table is the single source of the spelling, so `Display` and the
    /// const accessor cannot drift apart.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for FemtoLevel {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_uppercase().as_str() {
            "TRACE" => Ok(Self::Trace),
            "DEBUG" => Ok(Self::Debug),
            "INFO" => Ok(Self::Info),
            "WARN" | "WARNING" => Ok(Self::Warn),
            "ERROR" => Ok(Self::Error),
            "CRITICAL" => Ok(Self::Critical),
            _ => Err(()),
        }
    }
}

impl FemtoLevel {
    /// Return the canonical string representation of the level.
    ///
    /// This is a `const fn` enabling compile-time evaluation and zero-cost
    /// access to level names. Use this instead of [`Display`]/[`to_string()`]
    /// when you need a static string slice without allocation overhead.
    ///
    /// [`Display`]: std::fmt::Display
    /// [`to_string()`]: std::string::ToString::to_string
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Trace => "TRACE",
            Self::Debug => "DEBUG",
            Self::Info => "INFO",
            Self::Warn => "WARN",
            Self::Error => "ERROR",
            Self::Critical => "CRITICAL",
        }
    }

    /// Parse a string into a level, warning on invalid input.
    ///
    /// The warning is written directly to standard error, which is what this
    /// public helper has always done: it must not lose the warning when no
    /// `log` implementation is installed. A closed or full stderr ends the
    /// diagnostic rather than panicking on a path that may run while a logger
    /// is being configured.
    pub fn parse_or_warn(s: &str) -> Self {
        Self::parse_or_warn_with(s, &mut std::io::stderr())
    }

    /// Parse a string, reporting an invalid value to `writer`.
    ///
    /// The writer seam makes both the warning text and the failed-write
    /// behaviour testable without installing a logger or replacing the
    /// process's stderr.
    fn parse_or_warn_with(s: &str, writer: &mut impl Write) -> Self {
        match s.parse() {
            Ok(level) => level,
            Err(_) => {
                let _ = writeln!(
                    writer,
                    "Warning: unrecognized log level '{s}', defaulting to INFO"
                );
                Self::Info
            }
        }
    }

    /// Parse a string into a level, returning PyValueError on invalid input.
    ///
    /// Use this in PyO3 bindings instead of `parse_or_warn` to propagate
    /// errors to Python rather than silently defaulting.
    pub fn parse_py(s: &str) -> PyResult<Self> {
        match s.parse() {
            Ok(level) => Ok(level),
            Err(_) => Err(PyErr::new::<PyValueError, _>(format!(
                "invalid log level: {s}"
            ))),
        }
    }
}

impl From<FemtoLevel> for u8 {
    fn from(level: FemtoLevel) -> Self {
        level as Self
    }
}

impl TryFrom<u8> for FemtoLevel {
    type Error = ();

    fn try_from(value: u8) -> Result<Self, <Self as TryFrom<u8>>::Error> {
        match value {
            0 => Ok(Self::Trace),
            1 => Ok(Self::Debug),
            2 => Ok(Self::Info),
            3 => Ok(Self::Warn),
            4 => Ok(Self::Error),
            5 => Ok(Self::Critical),
            _ => Err(()),
        }
    }
}

impl<'a, 'py> FromPyObject<'a, 'py> for FemtoLevel {
    type Error = PyErr;

    fn extract(obj: Borrowed<'a, 'py, PyAny>) -> PyResult<Self> {
        let s: &str = obj.extract()?;
        Self::parse_py(s)
    }
}

#[cfg(test)]
mod tests {
    //! Tests for level parsing and its warning writer seam.

    use super::FemtoLevel;
    use std::io::{self, Write};

    /// A writer whose every write fails, standing in for a closed stderr.
    struct FailingWriter;

    impl Write for FailingWriter {
        fn write(&mut self, _buffer: &[u8]) -> io::Result<usize> {
            Err(io::Error::other("diagnostic stream is closed"))
        }

        fn flush(&mut self) -> io::Result<()> {
            Err(io::Error::other("diagnostic stream is closed"))
        }
    }

    /// An invalid level falls back to INFO and reports the warning.
    #[test]
    fn an_invalid_level_warns_and_falls_back() {
        let mut warning = Vec::new();
        let level = FemtoLevel::parse_or_warn_with("bogus", &mut warning);
        assert_eq!(
            level,
            FemtoLevel::Info,
            "an invalid level must fall back to INFO"
        );
        assert_eq!(
            String::from_utf8(warning).expect("the warning should be UTF-8"),
            "Warning: unrecognized log level 'bogus', defaulting to INFO\n",
            "the warning must name the invalid level and the fallback"
        );
    }

    /// A valid level parses without writing a warning.
    #[test]
    fn a_valid_level_writes_nothing() {
        let mut warning = Vec::new();
        assert_eq!(
            FemtoLevel::parse_or_warn_with("warn", &mut warning),
            FemtoLevel::Warn,
            "a valid level must parse"
        );
        assert!(warning.is_empty(), "a valid level must not warn");
    }

    /// A failed diagnostic write does not panic and still falls back.
    #[test]
    fn a_failed_warning_write_still_falls_back() {
        assert_eq!(
            FemtoLevel::parse_or_warn_with("bogus", &mut FailingWriter),
            FemtoLevel::Info,
            "a closed diagnostic stream must not change the fallback"
        );
    }
}
