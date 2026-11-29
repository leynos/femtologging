//! Tests for exception and stack trace formatting.
//!
//! This module is split into submodules:
//! - `basics`: Behavioural checks that predate the bounded-writer refactor
//! - `budget`: Output byte-budget boundaries
//! - `depth`: Exception nesting-budget boundaries
//! - `literal`: Exact byte layouts for structural cases
//! - `properties`: Generated comparison with the reference renderer
//! - `reference`: Independent string-building reference renderer
//! - `writer`: Bounded-writer and member-adapter primitives

mod basics;
mod budget;
mod depth;
mod literal;
mod properties;
mod reference;
mod writer;

use super::{ExceptionFormatLimits, MAX_EXCEPTION_FORMAT_DEPTH};

/// Build limits with an explicit byte ceiling and the default depth ceiling.
fn limits_with_bytes(max_bytes: usize) -> ExceptionFormatLimits {
    ExceptionFormatLimits {
        max_bytes,
        max_depth: MAX_EXCEPTION_FORMAT_DEPTH,
    }
}

/// Build limits with explicit byte and depth ceilings.
fn limits_with(max_bytes: usize, max_depth: usize) -> ExceptionFormatLimits {
    ExceptionFormatLimits {
        max_bytes,
        max_depth,
    }
}
