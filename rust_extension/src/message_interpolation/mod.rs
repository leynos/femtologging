//! Caller-side bounded message interpolation for the Python boundary.
//!
//! Python callers may pass a template plus positional arguments, an optional
//! mapping operand, or a non-string message. This module turns such a call
//! into owned UTF-8 text exactly once, on the calling thread, after the
//! logger has accepted the level. The native record, filter and dispatch
//! pipeline therefore keeps receiving an owned [`String`]; no Python template,
//! argument tuple, callable, or traceback ever enters a queued record.
//!
//! The boundary is split by responsibility:
//!
//! - [`accounting`] owns the checked byte budgets behind template admission and
//!   bounded output accumulation. It has no Python dependency, so native
//!   builds and tests exercise the same source as the Python lanes.
//! - `python` performs the Python conversion operations (percent and brace
//!   interpolation, mapping recognition, string conversion).
//! - `guards` owns the caller-thread re-entry guards.
//! - `materialize` orchestrates the call ordering and failure policy.
//!
//! Only the accounting module is compiled without the `python` feature. The
//! remaining modules need the interpreter, and are gated accordingly.

#![cfg(any(feature = "python", test))]

pub(crate) mod accounting;

#[cfg(feature = "python")]
pub(crate) mod guards;
#[cfg(feature = "python")]
pub(crate) mod materialize;
#[cfg(feature = "python")]
pub(crate) mod python;

#[cfg(test)]
pub(crate) mod tests;
