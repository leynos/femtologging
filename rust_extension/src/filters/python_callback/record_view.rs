//! Creates and reconciles the Python `LogRecord` view used by callback filters.
//!
//! `get_or_create_filter_record` caches one view per filter chain in
//! `FilterContext`, and `create_filter_record` builds it from
//! `record_to_dict` and `logging.makeLogRecord`. `snapshot_record_attrs` and
//! `restore_record_attrs` let the chain discard a rejected callback's changes,
//! while `extract_enrichment` and `apply_enrichment_to_record_view` turn the
//! surviving attributes into the `SerializedEnrichment` carried by
//! `FilterDecision` and the `TypedEnrichment` copied onto the record view.

use std::collections::BTreeMap;

use log::warn;
use pyo3::basic::CompareOp;
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList};

use crate::formatter::python::record_to_dict;
use crate::log_record::FemtoLogRecord;

use super::super::python_callback_validation::{
    extract_supported_value, is_reserved_enrichment_key, validate_enrichment_key,
    validate_enrichment_total, validate_enrichment_value,
};
use super::{FilterContext, SerializedEnrichment, TypedEnrichment};

/// Returns the cached callback record view or creates it for this filter chain.
pub(super) fn get_or_create_filter_record<'py>(
    py: Python<'py>,
    record: &FemtoLogRecord,
    context: &mut FilterContext,
) -> PyResult<Bound<'py, PyAny>> {
    if context.python_record_view.is_none() {
        context.python_record_view = Some(create_filter_record(py, record)?.unbind());
    }
    Ok(context
        .python_record_view
        .as_ref()
        .ok_or_else(|| {
            pyo3::exceptions::PyRuntimeError::new_err("python record view not initialised")
        })?
        .bind(py)
        .clone())
}

/// The Python-side halves of one serialized record.
///
/// `record_to_dict` produces all three together and each is only meaningful
/// beside the others, so they travel as one value from the serialized record to
/// the payload stdlib logging consumes.
struct SerializedRecordView<'py> {
    /// The whole record dict, source of the optional exception and stack payloads.
    record: Bound<'py, PyDict>,
    /// The record's provenance metadata.
    metadata: Bound<'py, PyDict>,
    /// User enrichments copied onto the payload as extra attributes.
    extra: Bound<'py, PyDict>,
}

impl<'py> SerializedRecordView<'py> {
    /// Split a serialized record into the dicts the payload needs.
    ///
    /// `record_to_dict` builds every one of them, so a missing key is a
    /// programming error rather than a user error, and the runtime error names
    /// which one is absent.
    fn from_record_dict(record: &Bound<'py, PyDict>) -> PyResult<Self> {
        let metadata = require_dict_item(record, "metadata")?;
        let extra = require_dict_item(&metadata, "key_values")?;
        Ok(Self {
            record: record.clone(),
            metadata,
            extra,
        })
    }
}

/// Converts the Rust record and its metadata into a stdlib-compatible record.
fn create_filter_record<'py>(
    py: Python<'py>,
    record: &FemtoLogRecord,
) -> PyResult<Bound<'py, PyAny>> {
    let record_dict_obj = record_to_dict(py, record)?;
    let record_dict = record_dict_obj.bind(py).cast::<PyDict>()?;
    let view = SerializedRecordView::from_record_dict(record_dict)?;
    let payload = build_log_record_payload(py, record, &view)?;
    py.import("logging")?
        .call_method1("makeLogRecord", (payload,))
}

/// Read a dict entry that must be a nested dict.
fn require_dict_item<'py>(dict: &Bound<'py, PyDict>, key: &str) -> PyResult<Bound<'py, PyDict>> {
    let item = dict.get_item(key)?.ok_or_else(|| {
        pyo3::exceptions::PyRuntimeError::new_err(format!("record dict missing {key}"))
    })?;
    Ok(item.cast::<PyDict>()?.clone())
}

/// Build the payload the stdlib `logging.makeLogRecord` factory consumes.
fn build_log_record_payload<'py>(
    py: Python<'py>,
    record: &FemtoLogRecord,
    view: &SerializedRecordView<'py>,
) -> PyResult<Bound<'py, PyDict>> {
    let payload = PyDict::new(py);
    set_record_identity_items(&payload, record)?;
    payload.set_item("metadata", &view.metadata)?;
    payload.set_item("args", PyList::empty(py))?;
    copy_optional_payloads(&payload, &view.record)?;
    copy_enrichments(&payload, &view.extra)?;
    Ok(payload)
}

/// Set the scalar fields that describe the logging call itself.
fn set_record_identity_items(payload: &Bound<'_, PyDict>, record: &FemtoLogRecord) -> PyResult<()> {
    let metadata = record.metadata();
    payload.set_item("name", record.logger())?;
    payload.set_item("msg", record.message())?;
    payload.set_item("levelname", record.level_str())?;
    payload.set_item("levelno", u8::from(record.level()))?;
    payload.set_item("pathname", &metadata.filename)?;
    payload.set_item("filename", &metadata.filename)?;
    payload.set_item("module", &metadata.module_path)?;
    payload.set_item("lineno", metadata.line_number)?;
    payload.set_item("logger", record.logger())?;
    payload.set_item("level", record.level_str())?;
    payload.set_item("message", record.message())?;
    Ok(())
}

/// Carry the optional exception and stack payloads over from the record dict.
fn copy_optional_payloads(
    payload: &Bound<'_, PyDict>,
    record_dict: &Bound<'_, PyDict>,
) -> PyResult<()> {
    if let Some(exc_info) = record_dict.get_item("exc_info")? {
        payload.set_item("exc_info", exc_info)?;
    }
    if let Some(stack_info) = record_dict.get_item("stack_info")? {
        payload.set_item("stack_info", stack_info)?;
    }
    Ok(())
}

/// Copy non-reserved user enrichments onto the payload as extra attributes.
fn copy_enrichments(payload: &Bound<'_, PyDict>, extra: &Bound<'_, PyDict>) -> PyResult<()> {
    for (key, value) in extra.iter() {
        let key = key.extract::<String>()?;
        if is_reserved_enrichment_key(&key) {
            continue;
        }
        payload.set_item(key, value)?;
    }
    Ok(())
}

/// Copies current record attributes so rejected callback changes can be discarded.
pub(super) fn snapshot_record_attrs(
    record_view: &Bound<'_, PyAny>,
) -> PyResult<BTreeMap<String, Py<PyAny>>> {
    let py = record_view.py();
    let copy = py.import("copy")?;
    let binding = record_view.getattr("__dict__")?;
    let dict = binding.cast::<PyDict>()?;
    let mut attrs = BTreeMap::new();
    for (key, value) in dict.iter() {
        let copied = copy.call_method1("deepcopy", (value,))?;
        attrs.insert(key.extract::<String>()?, copied.unbind());
    }
    Ok(attrs)
}

/// Restores the record attributes captured before a callback ran.
pub(super) fn restore_record_attrs(
    record_view: &Bound<'_, PyAny>,
    before: &BTreeMap<String, Py<PyAny>>,
) -> PyResult<()> {
    let py = record_view.py();
    let binding = record_view.getattr("__dict__")?;
    let dict = binding.cast::<PyDict>()?;
    let keys = dict.keys();
    for key in keys.iter() {
        let key = key.extract::<String>()?;
        if !before.contains_key(&key) {
            dict.del_item(&key)?;
        }
    }
    for (key, value) in before {
        dict.set_item(key, value.bind(py))?;
    }
    Ok(())
}

/// Applies validated callback enrichment to both record attributes and metadata.
pub(super) fn apply_enrichment_to_record_view(
    record_view: &Bound<'_, PyAny>,
    enrichment: &SerializedEnrichment,
    typed_enrichment: &TypedEnrichment,
) -> PyResult<()> {
    let py = record_view.py();
    let binding = record_view.getattr("__dict__")?;
    let dict = binding.cast::<PyDict>()?;
    for (key, value) in typed_enrichment {
        dict.set_item(key, value.bind(py))?;
    }
    if let Some(metadata) = dict.get_item("metadata")? {
        let metadata = metadata.cast::<PyDict>()?;
        if let Some(key_values) = metadata.get_item("key_values")? {
            let key_values = key_values.cast::<PyDict>()?;
            for (key, value) in typed_enrichment {
                key_values.set_item(key, value.bind(py))?;
            }
        }
    }
    debug_assert_eq!(
        enrichment.len(),
        typed_enrichment.len(),
        "the serialized and typed enrichment maps must gain one value per accepted attribute"
    );
    Ok(())
}

/// Shares the callback snapshot and accumulation maps during enrichment extraction.
struct EnrichmentInsertionContext<'py, 'a> {
    /// Python token used for value comparisons.
    py: Python<'py>,
    /// Callback label included in rejected-enrichment warnings.
    description: &'a str,
    /// Original callback attributes used to detect changed values.
    before: &'a BTreeMap<String, Py<PyAny>>,
    /// String values accepted for Rust-side structured metadata.
    enrichment: &'a mut SerializedEnrichment,
    /// Original Python values retained for the callback record view.
    typed_enrichment: &'a mut TypedEnrichment,
}

/// Validates one changed callback attribute before adding it to enrichment maps.
fn try_validate_and_insert_enrichment(
    context: &mut EnrichmentInsertionContext<'_, '_>,
    key: &str,
    value: &Bound<'_, PyAny>,
) -> PyResult<bool> {
    let previous = context.before.get(key);
    let has_changed = match previous {
        // A reserved attribute whose comparison raises is treated as changed so
        // the callback is warned about and the change is discarded, rather than
        // rejecting the record through the comparison error.
        Some(previous) if is_reserved_enrichment_key(key) => {
            !python_values_equal(context.py, previous, value).unwrap_or(false)
        }
        Some(previous) => !python_values_equal(context.py, previous, value)?,
        None => true,
    };
    if !has_changed {
        return Ok(false);
    }
    // Validate the key before the value so a changed reserved attribute is
    // reported as reserved even when its new value cannot be serialized.
    if let Err(err) = validate_enrichment_key(key) {
        warn!(
            "Python filter callback '{}' ignored enrichment: {err}",
            context.description
        );
        return Ok(false);
    }
    let candidate = match extract_supported_value(key, value) {
        Ok(candidate) => candidate,
        Err(err) => {
            warn!(
                "Python filter callback '{}' ignored enrichment: {err}",
                context.description
            );
            return Ok(false);
        }
    };
    if let Err(err) = validate_enrichment_value(key, &candidate) {
        warn!(
            "Python filter callback '{}' ignored enrichment: {err}",
            context.description
        );
        return Ok(false);
    }
    context.enrichment.insert(key.to_owned(), candidate);
    context
        .typed_enrichment
        .insert(key.to_owned(), value.clone().unbind());
    if let Err(err) = validate_enrichment_total(context.enrichment) {
        context.enrichment.remove(key);
        context.typed_enrichment.remove(key);
        warn!(
            "Python filter callback '{}' ignored enrichment: {err}",
            context.description
        );
        return Ok(false);
    }
    Ok(true)
}

/// Extracts changed, valid attributes from the callback record.
pub(super) fn extract_enrichment(
    py: Python<'_>,
    record_view: &Bound<'_, PyAny>,
    before: &BTreeMap<String, Py<PyAny>>,
    description: &str,
) -> PyResult<(SerializedEnrichment, TypedEnrichment)> {
    let binding = record_view.getattr("__dict__")?;
    let after = binding.cast::<PyDict>()?;
    let mut enrichment = SerializedEnrichment::new();
    let mut typed_enrichment = TypedEnrichment::new();
    {
        let mut context = EnrichmentInsertionContext {
            py,
            description,
            before,
            enrichment: &mut enrichment,
            typed_enrichment: &mut typed_enrichment,
        };
        for (key, value) in after.iter() {
            let key = key.extract::<String>()?;
            // Unchanged attributes, including the built-in fields, are skipped
            // before validation; a changed reserved attribute is warned about.
            let _ = try_validate_and_insert_enrichment(&mut context, &key, &value)?;
        }
    }
    Ok((enrichment, typed_enrichment))
}

/// Compares Python values using their native equality semantics.
fn python_values_equal(
    py: Python<'_>,
    previous: &Py<PyAny>,
    current: &Bound<'_, PyAny>,
) -> PyResult<bool> {
    previous
        .bind(py)
        .rich_compare(current, CompareOp::Eq)?
        .is_truthy()
}

#[cfg(test)]
mod tests {
    //! Tests for the log record payload helpers.

    use pyo3::Python;
    use pyo3::types::{PyDict, PyDictMethods};

    use super::{copy_enrichments, require_dict_item};

    #[test]
    fn require_dict_item_names_the_missing_key() {
        Python::attach(|py| {
            let record_dict = PyDict::new(py);
            let err = match require_dict_item(&record_dict, "metadata") {
                Ok(_) => panic!("metadata must be required"),
                Err(err) => err,
            };
            assert_eq!(
                err.to_string(),
                "RuntimeError: record dict missing metadata"
            );

            let metadata = PyDict::new(py);
            record_dict
                .set_item("metadata", &metadata)
                .expect("set metadata");
            let err = match require_dict_item(&record_dict, "key_values") {
                Ok(_) => panic!("key_values must be required"),
                Err(err) => err,
            };
            assert_eq!(
                err.to_string(),
                "RuntimeError: record dict missing key_values"
            );
        });
    }

    #[test]
    fn copy_enrichments_skips_reserved_keys() {
        Python::attach(|py| {
            let extra = PyDict::new(py);
            extra.set_item("request_id", "abc").expect("set extra");
            extra.set_item("message", "ignored").expect("set extra");
            let payload = PyDict::new(py);
            copy_enrichments(&payload, &extra).expect("copy extras");

            assert!(payload.get_item("request_id").expect("lookup").is_some());
            assert!(payload.get_item("message").expect("lookup").is_none());
        });
    }
}
