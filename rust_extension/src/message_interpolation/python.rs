//! Python operations for bounded message materialization.
//!
//! This module isolates every place the boundary calls into Python: style
//! selection, mapping recognition, message conversion, and the native percent
//! and brace interpolation operators. Everything here is a thin, named wrapper
//! so the orchestration in `materialize` reads as the design's call ordering
//! rather than a wall of interpreter calls.
//!
//! No function here inspects, copies, or serializes a user object beyond what
//! the operation it names requires. Percent and brace interpolation use
//! Python's own operators, so numeric width, precision, `%s`, `%r`, `!s`,
//! `!r`, `!a`, format specifications, and escapes all follow the interpreter
//! rather than a reimplementation.

use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::{PyAnyMethods, PyString, PyTuple};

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
    /// that is neither `"%"` nor `"{"` with `ValueError`. Both failures are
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

/// Return whether `value` is any `str`, including a subclass.
pub(crate) fn is_str(value: &Bound<'_, PyAny>) -> bool {
    value.is_instance_of::<PyString>()
}

/// Return whether `value` is recognised as a mapping by Python.
///
/// This asks `collections.abc.Mapping`, matching the stdlib normalization rule
/// that treats exactly one truthy mapping as the percent operand. The check
/// does not enumerate or copy the mapping; it only asks the abstract base class
/// whether the type registers as one.
pub(crate) fn is_mapping(py: Python<'_>, value: &Bound<'_, PyAny>) -> PyResult<bool> {
    let mapping = py.import("collections.abc")?.getattr("Mapping")?;
    value.is_instance(&mapping)
}

/// Return the truthiness of `value`.
pub(crate) fn is_truthy(value: &Bound<'_, PyAny>) -> PyResult<bool> {
    value.is_truthy()
}

/// Convert `message` with `str()` exactly once.
///
/// The result may be a plain `str` even when `message` was a subclass, because
/// `str()` on a subclass runs its `__str__`. Callers must not use this for the
/// no-argument literal path, which deliberately skips conversion.
pub(crate) fn to_message_str<'py>(
    py: Python<'py>,
    message: &Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyString>> {
    let _ = py;
    message.str()
}

/// Extract the underlying text of a `str`, bypassing any `__str__` override.
///
/// This is the literal path's extraction: the object's contents are used
/// directly, so a subclass with a raising or side-effecting `__str__` is not
/// consulted.
pub(crate) fn contents_of<'py>(value: &Bound<'py, PyString>) -> PyResult<Bound<'py, PyString>> {
    Ok(value.clone())
}

/// Return an exact `str` holding `value`'s characters.
///
/// A result or template may be a `str` subclass: `str()` returns whatever a
/// user `__str__` produced, and a native operator on a subclass template can do
/// the same. Indexing such an object would dispatch an overridden
/// `__getitem__`. Calling `str.__str__` from the *type* gives a genuine `str`
/// copy without invoking any override, so every later length and index read is
/// the interpreter's own.
pub(crate) fn exact_str<'py>(
    py: Python<'py>,
    value: &Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyString>> {
    let text = value
        .cast::<PyString>()
        .map_err(|_| pyo3::exceptions::PyTypeError::new_err("expected a str"))?;
    if text.is_exact_instance_of::<PyString>() {
        return Ok(text.clone());
    }
    let converted = py
        .get_type::<PyString>()
        .getattr("__str__")?
        .call1((text,))?;
    converted
        .cast_into::<PyString>()
        .map_err(|_| pyo3::exceptions::PyTypeError::new_err("expected a str"))
}

/// Return the code points in `[start, end)` as a new Python `str`.
///
/// The range is in code points, so a chunk boundary never splits a scalar.
/// Callers keep `end` at or below [`code_point_len`].
pub(crate) fn slice<'py>(
    value: &Bound<'py, PyString>,
    start: usize,
    end: usize,
) -> PyResult<Bound<'py, PyString>> {
    let start = isize::try_from(start)
        .map_err(|_| pyo3::exceptions::PyOverflowError::new_err("slice start too large"))?;
    let end = isize::try_from(end)
        .map_err(|_| pyo3::exceptions::PyOverflowError::new_err("slice end too large"))?;
    let slice = pyo3::types::PySlice::new(value.py(), start, end, 1);
    let item = value.get_item(slice)?;
    item.cast_into::<PyString>()
        .map_err(|_| pyo3::exceptions::PyTypeError::new_err("expected a str"))
}

/// Return the number of code points in a `str`.
///
/// The count is the interpreter's own code-point length, not any subclass
/// `__len__`, because `PyStringMethods::len` reads the string's storage.
pub(crate) fn code_point_len(value: &Bound<'_, PyString>) -> PyResult<usize> {
    value.len()
}

/// Return the code point at `index` in a `str`.
///
/// Indexing the string directly yields a one-character `str`. The caller must
/// keep `index` below [`code_point_len`].
pub(crate) fn code_point_at<'py>(
    value: &Bound<'py, PyString>,
    index: usize,
) -> PyResult<Bound<'py, PyString>> {
    let item = value.get_item(index)?;
    item.cast_into::<PyString>()
        .map_err(|_| pyo3::exceptions::PyTypeError::new_err("expected a one-character str"))
}

/// Apply Python percent interpolation to a converted template.
///
/// `template` is the result of `str(message)`; `operand` is either the argument
/// tuple or the single normalized mapping. Python performs the interpolation,
/// preserving every native conversion, width, precision, and escape.
pub(crate) fn percent_interpolate<'py>(
    template: &Bound<'py, PyAny>,
    operand: &Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyAny>> {
    template.rem(operand)
}

/// Apply Python brace interpolation with positional arguments.
///
/// The variadic tuple is *spread* into `str.format` so each element becomes a
/// positional field value. Passing the tuple as a single argument would format
/// it as one object and produce `"{0}" -> "('Ada',)"`, which is not what a
/// brace call means.
pub(crate) fn brace_format<'py>(
    template: &Bound<'py, PyAny>,
    args: &Bound<'py, PyTuple>,
) -> PyResult<Bound<'py, PyAny>> {
    template.call_method("format", args, None)
}

/// Apply Python brace interpolation with a single mapping.
pub(crate) fn brace_format_map<'py>(
    template: &Bound<'py, PyAny>,
    mapping: &Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyAny>> {
    template.call_method1("format_map", (mapping,))
}
