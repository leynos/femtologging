//! Queue a captured tracing record on its resolved logger.
//!
//! The layer resolves and bounds an event first; this module owns the final
//! hand-off to the logger so the dispatch path keeps resolution, message
//! construction and enqueueing as separate steps.

use pyo3::prelude::*;

use crate::level::FemtoLevel;
use crate::log_record::{FemtoLogRecord, RecordMetadata, RecordOrigin};

/// One captured record ready to be queued on its resolved logger.
pub(super) struct PreparedRecord<'a> {
    /// Logger resolved for the event.
    pub(super) logger: &'a Py<crate::FemtoLogger>,
    /// Event level after mapping.
    pub(super) level: FemtoLevel,
    /// Explicit message or bounded fallback.
    pub(super) message: &'a str,
    /// Record source metadata, including merged span fields.
    pub(super) metadata: RecordMetadata,
    /// Transport marker captured before field capture.
    pub(super) origin: RecordOrigin,
}

/// Queue a captured record on its resolved logger.
pub(super) fn enqueue_record(py: Python<'_>, record: PreparedRecord<'_>) {
    let guarded = record.logger.borrow(py);
    let prebuilt = FemtoLogRecord::with_metadata(
        guarded.name(),
        record.level,
        record.message,
        record.metadata,
    )
    .with_origin(record.origin);
    let _ = guarded.log_prebuilt(prebuilt);
}
