//! Tests for exception and stack trace formatting.
//!
//! This module is split into submodules:
//! - `basics`: Behavioural checks that predate the bounded-writer refactor
//! - `budget`: Output byte-budget boundaries
//! - `depth`: Exception nesting-budget boundaries
//! - `literal`: Exact byte layouts for structural cases
//! - `literal_chains`: Exact layouts for nested CR/LF, frame and link members
//! - `literal_plan`: The specific layouts prescribed by the coding plans
//! - `properties`: Generated comparison with the reference renderer
//! - `reference`: Independent string-building reference renderer
//! - `writer`: Bounded-writer and member-adapter primitives

mod basics;
mod budget;
mod depth;
mod literal;
mod literal_chains;
mod literal_plan;
mod properties;
mod reference;
mod writer;

use super::{
    ExceptionFormatLimits, MAX_EXCEPTION_FORMAT_DEPTH, format_exception_payload,
    format_stack_payload,
};
use crate::exception_schema::{ExceptionPayload, StackTracePayload};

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

/// Assert that production and reference exception output match `expected`.
fn assert_exception_layout(payload: &ExceptionPayload, expected: &str) {
    assert_eq!(format_exception_payload(payload), expected);
    assert_eq!(reference::reference_exception(payload), expected);
}

/// Assert that production and reference stack output match `expected`.
fn assert_stack_layout(payload: &StackTracePayload, expected: &str) {
    assert_eq!(format_stack_payload(payload), expected);
    assert_eq!(reference::reference_stack(payload), expected);
}
