//! Orchestration of the bounded Python message boundary.
//!
//! [`materialize`] is the single helper every Python entry point routes through.
//! It implements the call ordering the message design specifies:
//!
//! 1. A no-argument `str` (or subclass) takes the legacy literal path: its
//!    contents are used directly, with no `__str__`, escape processing, byte
//!    cap, or conversion guard. This keeps existing single-string calls exactly
//!    as cheap as they were.
//! 2. Every other shape runs under the conversion guard, because it may call
//!    user Python. More than [`MAX_ARGUMENTS`] positional arguments are refused
//!    before any element is visited.
//! 3. Percent calls normalize exactly one truthy mapping to the operand before
//!    converting the message, then test the normalized operand's truthiness
//!    again, mirroring `logging.LogRecord.getMessage()`.
//! 4. The converted template is charged against the template budget before any
//!    interpolation operator runs; an oversized template fails rather than
//!    being clipped.
//! 5. The interpolation result is read into a bounded [`OutputAccumulator`]
//!    without first encoding the whole result, so an oversized result never
//!    produces a second full-size buffer.
//!
//! Failure policy is fixed: an ordinary `Exception` yields
//! [`FORMAT_FAILURE_SENTINEL`] and one counter increment, while `MemoryError`
//! and exceptions outside `Exception` propagate with no record. Successful
//! clipping raises the truncation counter by one. The returned text is always
//! owned Rust text; no Python reference survives the call.

use pyo3::exceptions::PyMemoryError;
use pyo3::prelude::*;
use pyo3::types::{PyString, PyStringMethods, PyTuple, PyTupleMethods};

use super::accounting::{
    AccountingError, Disposition, FORMAT_FAILURE_SENTINEL, MAX_ARGUMENTS, OutputAccumulator,
    TemplateBudget,
};
use super::guards::ConversionGuard;
use super::python::{self, MessageStyle};

/// How many code points the template-admission scan reads per Python call.
///
/// A chunk is at most four UTF-8 bytes per scalar, so the bounded encode stays
/// small regardless of how large the template is.
const TEMPLATE_CHUNK_SCALARS: usize = 1024;

/// The outcome of a successful boundary call.
///
/// The text is owned Rust text. `disposition` distinguishes a complete message
/// from one clipped by the output budget, which the caller reports by
/// incrementing the truncation counter once.
#[derive(Debug)]
pub(crate) struct Materialized {
    /// The final message text.
    pub(crate) text: String,
    /// Whether the text was clipped by the output budget.
    pub(crate) disposition: Disposition,
}

/// Materialize a message for a call that has already passed the level gate.
///
/// # Parameters
///
/// - `message`: the message object, exactly as bound by the binding.
/// - `args`: the variadic positional tuple; empty when the caller passed none.
/// - `style`: the resolved interpolation style.
///
/// # Errors
///
/// Returns `Err` only for a fatal Python exception: `MemoryError` or an
/// exception outside `Exception` (`KeyboardInterrupt`, `SystemExit`,
/// `GeneratorExit`). An ordinary conversion failure is contained and reported
/// as the failure sentinel, whose conversion the caller maps to a formatting
/// error count.
///
/// A call attempted while the conversion guard is already active is refused
/// before any Python operation runs; the refusal is reported through
/// [`Refused`] so the caller can count and drop it.
pub(crate) fn materialize(
    py: Python<'_>,
    message: &Bound<'_, PyAny>,
    args: &Bound<'_, PyTuple>,
    style: MessageStyle,
) -> PyResult<BoundaryOutcome> {
    let argument_count = args.len();
    if argument_count == 0 && python::is_str(message) {
        return literal_text(message);
    }
    // Enter the guard before the argument-count check so a nested call with too
    // many arguments is still dropped rather than dispatched as a sentinel.
    let Some(guard) = ConversionGuard::try_enter() else {
        return Ok(BoundaryOutcome::Recursive);
    };
    let outcome = if argument_count > MAX_ARGUMENTS {
        Ok(BoundaryOutcome::Failed)
    } else {
        convert(py, message, args, style)
    };
    drop(guard);
    outcome
}

/// What the boundary produced for one call.
#[derive(Debug)]
pub(crate) enum BoundaryOutcome {
    /// The message was materialized, possibly truncated.
    Ready(Materialized),
    /// Conversion failed ordinarily; emit the sentinel and count once.
    Failed,
    /// A conversion was attempted inside an active guard; count and drop.
    Recursive,
}

/// Extract the underlying contents of a literal string.
///
/// The no-argument string path bypasses conversion, budgets, and both guards:
/// the object's own contents are used, so a subclass with a raising `__str__`
/// still logs its underlying text.
fn literal_text(message: &Bound<'_, PyAny>) -> PyResult<BoundaryOutcome> {
    let text = message
        .cast::<PyString>()
        .map_err(|_| pyo3::exceptions::PyTypeError::new_err("message must be a str"))?;
    let contents = python::contents_of(text)?;
    let owned = contents.to_cow()?.into_owned();
    Ok(BoundaryOutcome::Ready(Materialized {
        text: owned,
        disposition: Disposition::Complete,
    }))
}

/// Convert and interpolate a message under the conversion guard.
///
/// Ordinary exceptions become [`BoundaryOutcome::Failed`]; fatal exceptions are
/// re-raised via `Err`. The split is decided here, once, so the outer call site
/// never inspects Python exception types.
fn convert(
    py: Python<'_>,
    message: &Bound<'_, PyAny>,
    args: &Bound<'_, PyTuple>,
    style: MessageStyle,
) -> PyResult<BoundaryOutcome> {
    match convert_inner(py, message, args, style) {
        Ok(outcome) => Ok(outcome),
        Err(error) if is_fatal(py, &error) => Err(error),
        Err(_ordinary) => Ok(BoundaryOutcome::Failed),
    }
}

/// Return whether `error` must propagate rather than be contained.
///
/// `MemoryError` and anything outside `Exception` are fatal for this boundary:
/// they are process-control or resource conditions the logging call must not
/// swallow.
pub(crate) fn is_fatal(py: Python<'_>, error: &PyErr) -> bool {
    error.is_instance_of::<PyMemoryError>(py)
        || !error.is_instance_of::<pyo3::exceptions::PyException>(py)
}

/// Perform conversion, admission, and interpolation for the selected style.
///
/// A non-string message with no arguments is converted once and clipped: it is
/// not a template, so it is never admitted, parsed, or interpolated. That keeps
/// a rendered value containing `%` or braces literal and truncates an oversized
/// one instead of failing it.
fn convert_inner(
    py: Python<'_>,
    message: &Bound<'_, PyAny>,
    args: &Bound<'_, PyTuple>,
    style: MessageStyle,
) -> PyResult<BoundaryOutcome> {
    if args.is_empty() {
        let converted = python::to_message_str(py, message)?;
        return read_bounded(converted.as_any());
    }
    match style {
        MessageStyle::Percent => percent_path(py, message, args),
        MessageStyle::Brace => brace_path(py, message, args),
    }
}

/// Convert, admit, and render a percent call.
///
/// The operand is normalized before the message is converted, exactly as the
/// standard library does, and its truthiness is tested again before `%`. A
/// mapping whose second test is falsy therefore leaves the template unchanged.
fn percent_path(
    py: Python<'_>,
    message: &Bound<'_, PyAny>,
    args: &Bound<'_, PyTuple>,
) -> PyResult<BoundaryOutcome> {
    let operand = percent_operand(py, args)?;
    // Keep the converted template for the operator: if `str(message)` returned
    // a `str` subclass with an overridden `__mod__`, the stdlib oracle would
    // dispatch that override, and so must this boundary. Bounded reads use the
    // base type's indexing, so no subclass callback runs merely to read a slice.
    let template = python::to_message_str(py, message)?;
    if !admit_template(&template)? {
        return Ok(BoundaryOutcome::Failed);
    }
    let rendered = if python::is_truthy(&operand)? {
        python::percent_interpolate(template.as_any(), &operand)?
    } else {
        template.into_any()
    };
    read_bounded(&rendered)
}

/// Convert, admit, and render a brace call.
fn brace_path(
    py: Python<'_>,
    message: &Bound<'_, PyAny>,
    args: &Bound<'_, PyTuple>,
) -> PyResult<BoundaryOutcome> {
    let template = python::to_message_str(py, message)?;
    if !admit_template(&template)? {
        return Ok(BoundaryOutcome::Failed);
    }
    let rendered = brace_render(py, &template, args)?;
    read_bounded(&rendered)
}

/// Select the percent operand for `args`.
fn percent_operand<'py>(
    py: Python<'py>,
    args: &Bound<'py, PyTuple>,
) -> PyResult<Bound<'py, PyAny>> {
    if args.len() == 1 {
        let candidate = args.get_item(0)?;
        if python::is_mapping(py, &candidate)? && python::is_truthy(&candidate)? {
            return Ok(candidate);
        }
    }
    Ok(args.clone().into_any())
}

/// Render a brace message with `str.format_map` or `str.format`.
///
/// Exactly one mapping uses `format_map`, including an empty mapping; every
/// other call uses `format` with the positional tuple. No mapping recognition
/// applies to braces because the design makes the single-mapping rule explicit.
fn brace_render<'py>(
    py: Python<'py>,
    template: &Bound<'py, PyString>,
    args: &Bound<'py, PyTuple>,
) -> PyResult<Bound<'py, PyAny>> {
    if args.len() == 1 {
        let candidate = args.get_item(0)?;
        if python::is_mapping(py, &candidate)? {
            return python::brace_format_map(template.as_any(), &candidate);
        }
    }
    python::brace_format(template.as_any(), args)
}

/// Read a rendered Python string into a bounded owned accumulator.
///
/// The result is read one code point at a time so an oversized rendering never
/// produces a second full-size UTF-8 buffer. Truncation stops at the first
/// overflowing scalar, so the outcome is independent of chunking and a later
/// encoding error cannot override an established overflow.
///
/// A non-`str` rendering is a formatting failure: native operators return text,
/// so anything else is a user conversion returning the wrong type and follows
/// the ordinary containment policy.
fn read_bounded(rendered: &Bound<'_, PyAny>) -> PyResult<BoundaryOutcome> {
    let text = rendered.cast::<PyString>().map_err(|_| {
        pyo3::exceptions::PyTypeError::new_err("interpolation result must be a str")
    })?;
    let mut accumulator = OutputAccumulator::new();
    let scalar_count = python::code_point_len(text)?;
    for index in 0..scalar_count {
        let scalar = python::code_point_at(text, index)?;
        // `chars()` on a one-character `str` yields exactly one scalar. The
        // conversion uses `to_cow` only for single scalars, never for the whole
        // result.
        let scalar_text = scalar.to_cow()?;
        let Some(character) = scalar_text.chars().next() else {
            continue;
        };
        match accumulator.push_scalar(character) {
            Ok(()) => {}
            Err(AccountingError::ArithmeticOverflow) => return Ok(BoundaryOutcome::Failed),
            Err(AccountingError::CapacityExceeded | AccountingError::OverRelease) => {
                return Ok(BoundaryOutcome::Failed);
            }
        }
        if accumulator.is_truncated() {
            break;
        }
    }
    let disposition = accumulator.disposition();
    Ok(BoundaryOutcome::Ready(Materialized {
        text: accumulator.into_text(),
        disposition,
    }))
}

/// Charge a converted template's UTF-8 bytes in bounded pieces.
///
/// Returns `true` when the whole template fits its budget. A template that
/// exceeds the budget, or that holds an unencodable scalar, is reported as
/// `false`, which the caller maps to the fixed failure outcome. Both cases are
/// the same observable result for a template, so no scalar-order refinement is
/// needed here; the output path, where overflow means truncation, does refine.
///
/// The scan stops as soon as the budget is exhausted, so an oversized template
/// is never encoded in full merely to measure it.
fn admit_template(template: &Bound<'_, PyString>) -> PyResult<bool> {
    admit_template_in_chunks(template, TEMPLATE_CHUNK_SCALARS)
}

/// Charge a template's bytes using chunks of *chunk_scalars* code points.
///
/// The chunk size is a parameter so tests can show that the admit/refuse
/// decision is independent of it, including scalar-at-a-time reads.
fn admit_template_in_chunks(
    template: &Bound<'_, PyString>,
    chunk_scalars: usize,
) -> PyResult<bool> {
    let mut budget = TemplateBudget::new();
    let scalar_count = python::code_point_len(template)?;
    let mut index = 0;
    while index < scalar_count {
        let end = index.saturating_add(chunk_scalars).min(scalar_count);
        let chunk = python::slice(template, index, end)?;
        let text = match chunk.to_cow() {
            Ok(text) => text,
            // An unencodable scalar makes the template unrepresentable. A fatal
            // error (for example a failed UTF-8 cache allocation) must still
            // propagate rather than be contained as a formatting failure.
            Err(error) if is_fatal(template.py(), &error) => return Err(error),
            Err(_) => return Ok(false),
        };
        let bytes = u64::try_from(text.len())
            .map_err(|_| pyo3::exceptions::PyOverflowError::new_err("message too long"))?;
        if budget.admit(bytes).is_err() {
            return Ok(false);
        }
        index = end;
    }
    Ok(true)
}

/// Test-only entry point for the chunked admission scan.
#[cfg(test)]
pub(crate) fn admit_template_in_chunks_for_test(
    template: &Bound<'_, PyString>,
    chunk_scalars: usize,
) -> PyResult<bool> {
    admit_template_in_chunks(template, chunk_scalars)
}

/// The message emitted when conversion is contained.
pub(crate) const fn failure_sentinel() -> &'static str {
    FORMAT_FAILURE_SENTINEL
}

#[cfg(test)]
mod const_pins {
    //! Const-context pins for crate-private `const fn`s.

    use super::failure_sentinel;

    /// Pins `failure_sentinel` as a `const fn`: losing the qualifier fails the
    /// build here, where a behavioural test would not notice.
    const _: &str = failure_sentinel();
}
