//! Glue between the Python message boundary and the existing producer path.
//!
//! The producer's job is unchanged: it gates on level, runs filters, renders
//! and dispatches. The only new work is turning a Python call into owned text
//! before a record exists. [`FemtoLogger::py_log_with_boundary`] does that by
//! calling the shared materializer, applying the fixed failure policy, and then
//! delegating to the same `log_record_with_capture` path the crate has always
//! used.
//!
//! The sentinel-dispatch guard is held here, not in the materializer, because
//! it must cover the synchronous filter and dispatch pipeline of a *failed*
//! record — including the cleanup that follows it. A filter that logs another
//! failing interpolation therefore cannot start a second conversion.

use pyo3::prelude::*;
use pyo3::types::PyTuple;

use crate::level::FemtoLevel;
use crate::log_context;
use crate::log_record::{FemtoLogRecord, RecordMetadata};
use crate::logger::python_helpers;
use crate::message_interpolation::accounting::Disposition;
use crate::message_interpolation::guards::SentinelGuard;
use crate::message_interpolation::materialize::{
    BoundaryOutcome, Materialized, failure_sentinel, materialize,
};
use crate::message_interpolation::python::MessageStyle;

use crate::logger::FemtoLogger;

/// The context a Python call already validated before the boundary runs.
///
/// Context and `extra` are validated before the level gate, so by the time a
/// message is materialized they are already an owned map. Passing them as a
/// value keeps the boundary from re-reading Python state.
pub(crate) struct PreparedContext {
    /// The merged key-value fields for the record.
    pub(crate) key_values: std::collections::BTreeMap<String, String>,
    /// The validated `exc_info` argument, if capture was requested.
    pub(crate) exc_info: Option<Py<PyAny>>,
    /// Whether the caller requested a stack capture.
    pub(crate) stack_info: Option<bool>,
}

impl FemtoLogger {
    /// Materialize a Python message and log it through the existing producer.
    ///
    /// This is the shared tail of every Python entry point: logger methods,
    /// the exception wrapper, and the module-level functions all reach it with
    /// the same `message`, `args`, and `style`. It performs no Python work when
    /// the boundary reports [`BoundaryOutcome::Recursive`]; the nested call is
    /// counted and dropped before a record is built.
    ///
    /// # Errors
    ///
    /// Propagates a fatal Python exception from the boundary (`MemoryError`, or
    /// anything outside `Exception`). An ordinary conversion failure is
    /// contained: the fixed sentinel is emitted and this logger's
    /// format-error counter incremented once.
    pub(crate) fn py_log_with_boundary(
        &self,
        py: Python<'_>,
        level: FemtoLevel,
        message: &Bound<'_, PyAny>,
        args: &Bound<'_, PyTuple>,
        style: MessageStyle,
        context: PreparedContext,
    ) -> PyResult<Option<String>> {
        let outcome = materialize(py, message, args, style)?;
        match outcome {
            BoundaryOutcome::Ready(materialized) => {
                self.dispatch_materialized(py, level, materialized, context)
            }
            BoundaryOutcome::Failed => self.dispatch_failure(py, level, context),
            BoundaryOutcome::Recursive => {
                self.message_format_errors
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                Ok(None)
            }
        }
    }

    /// Build and dispatch a record whose message materialized successfully.
    fn dispatch_materialized(
        &self,
        py: Python<'_>,
        level: FemtoLevel,
        materialized: Materialized,
        context: PreparedContext,
    ) -> PyResult<Option<String>> {
        if materialized.disposition == Disposition::Truncated {
            self.message_truncations
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        self.build_and_dispatch(py, level, materialized.text, context)
    }

    /// Emit the fixed sentinel for a contained conversion failure.
    ///
    /// The sentinel travels through the normal pipeline, but under the
    /// sentinel-dispatch guard, so a filter that logs cannot start another
    /// conversion. The guard drops after the synchronous pipeline and its
    /// cleanup complete.
    fn dispatch_failure(
        &self,
        py: Python<'_>,
        level: FemtoLevel,
        context: PreparedContext,
    ) -> PyResult<Option<String>> {
        self.message_format_errors
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let sentinel_guard = SentinelGuard::try_enter();
        let sentinel = failure_sentinel().to_owned();
        let result = self.build_and_dispatch(py, level, sentinel, context);
        drop(sentinel_guard);
        result
    }

    /// Construct the record and run the existing producer path.
    fn build_and_dispatch(
        &self,
        py: Python<'_>,
        level: FemtoLevel,
        message: String,
        context: PreparedContext,
    ) -> PyResult<Option<String>> {
        let record = FemtoLogRecord::with_metadata(
            &self.name,
            level,
            &message,
            RecordMetadata {
                key_values: context.key_values,
                ..Default::default()
            },
        );
        let capture_exc = context.exc_info;
        let stack_info = context.stack_info;
        let capture = move |record: &mut FemtoLogRecord| {
            python_helpers::attach_captured_payloads(
                py,
                capture_exc.as_ref().map(|exc| exc.bind(py)),
                stack_info,
                record,
            );
        };
        Ok(self.log_record_with_capture(record, capture))
    }
}

/// Validate `exc_info` for a call that has already passed the level gate.
///
/// Returning an owned reference keeps the selected exception alive until the
/// deferred capture hook runs, without borrowing the caller frame's temporary.
pub(crate) fn prepare_exc_info<'py>(
    py: Python<'py>,
    exc_info: Option<&Bound<'py, PyAny>>,
) -> PyResult<Option<Py<PyAny>>> {
    let validated = python_helpers::validated_exc_info(py, exc_info)?;
    Ok(validated.map(|exc| exc.clone().unbind()))
}

/// Merge the active Python context with an optional `extra` mapping.
///
/// Context is validated before the level gate by every entry point, so a
/// failure here is a programming error the caller must see even when the record
/// would be filtered out.
pub(crate) fn prepare_context<'py>(
    py: Python<'py>,
    extra: Option<&Bound<'py, PyAny>>,
) -> PyResult<std::collections::BTreeMap<String, String>> {
    let mut key_values = log_context::current_python_context(py)?;
    if let Some(extra_mapping) = extra {
        key_values.extend(crate::python_context::extract_python_context_map(
            extra_mapping,
        )?);
    }
    log_context::validate_context_map(&key_values)
        .map_err(|err| pyo3::exceptions::PyValueError::new_err(err.to_string()))?;
    Ok(key_values)
}
