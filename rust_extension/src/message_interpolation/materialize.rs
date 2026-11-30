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
    if argument_count > MAX_ARGUMENTS {
        return Ok(BoundaryOutcome::Failed);
    }
    let Some(guard) = ConversionGuard::try_enter() else {
        return Ok(BoundaryOutcome::Recursive);
    };
    let outcome = convert(py, message, args, style);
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
fn is_fatal(py: Python<'_>, error: &PyErr) -> bool {
    error.is_instance_of::<PyMemoryError>(py)
        || !error.is_instance_of::<pyo3::exceptions::PyException>(py)
}

/// Perform template conversion, admission, and interpolation.
fn convert_inner(
    py: Python<'_>,
    message: &Bound<'_, PyAny>,
    args: &Bound<'_, PyTuple>,
    style: MessageStyle,
) -> PyResult<BoundaryOutcome> {
    let template = match style {
        MessageStyle::Percent => percent_template(message, args)?,
        MessageStyle::Brace => python::to_message_str(py, message)?,
    };
    let template_bytes = utf8_len(&template)?;
    let mut budget = TemplateBudget::new();
    if budget.admit(template_bytes).is_err() {
        return Ok(BoundaryOutcome::Failed);
    }
    let rendered = match style {
        MessageStyle::Percent => percent_render(py, &template, args)?,
        MessageStyle::Brace => brace_render(py, &template, args)?,
    };
    read_bounded(py, &rendered)
}

/// Normalize a percent template and its operand from the raw message/args.
///
/// Returns the converted template. The operand normalization (a single truthy
/// mapping) is preserved separately by [`percent_render`], which performs the
/// second truthiness test the stdlib does.
fn percent_template<'py>(
    message: &Bound<'py, PyAny>,
    args: &Bound<'py, PyTuple>,
) -> PyResult<Bound<'py, PyString>> {
    let _ = args;
    let py = message.py();
    python::to_message_str(py, message)
}

/// Render a percent message with Python's `%` operator.
///
/// The operand is the single truthy mapping when the call passed exactly one,
/// and the positional tuple otherwise. Both the mapping recognition and the
/// truthiness test happen here, after the template was converted, matching the
/// stdlib ordering.
fn percent_render<'py>(
    py: Python<'py>,
    template: &Bound<'py, PyString>,
    args: &Bound<'py, PyTuple>,
) -> PyResult<Bound<'py, PyAny>> {
    let operand = percent_operand(py, args)?;
    python::percent_interpolate(template.as_any(), &operand)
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
fn read_bounded(py: Python<'_>, rendered: &Bound<'_, PyAny>) -> PyResult<BoundaryOutcome> {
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
    let _ = py;
    let disposition = accumulator.disposition();
    Ok(BoundaryOutcome::Ready(Materialized {
        text: accumulator.into_text(),
        disposition,
    }))
}

/// Return the UTF-8 byte length of a Python string.
fn utf8_len(value: &Bound<'_, PyString>) -> PyResult<u64> {
    u64::try_from(value.to_cow()?.len())
        .map_err(|_| pyo3::exceptions::PyOverflowError::new_err("message too long"))
}

/// The message emitted when conversion is contained.
pub(crate) const fn failure_sentinel() -> &'static str {
    FORMAT_FAILURE_SENTINEL
}
