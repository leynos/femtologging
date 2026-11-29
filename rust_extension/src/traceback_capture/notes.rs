//! Bounded collection of an exception's `__notes__`.
//!
//! `add_note()` appends to an ordinary list that application code can also
//! assign to directly, so the attribute is untrusted in both size and type: it
//! may be a list of a million strings, a generator that never ends, or an
//! object that is not iterable at all.
//!
//! Every one of those is contained here. A non-iterable attribute is ignored;
//! non-string elements are skipped without being converted, matching the
//! existing partial-extraction rule; and the count and per-note byte ceilings
//! are checked *before* a note is copied or truncated, so an oversized attribute
//! costs the ceilings rather than its own size.

use pyo3::exceptions::PyAttributeError;
use pyo3::prelude::*;
use pyo3::types::{PyIterator, PyString};

use super::attrs::{self, as_u32};
use super::limits::{CaptureBudget, CaptureLimits};
use super::values;
use crate::exception_schema::PayloadTruncation;

/// State of one `__notes__` scan.
///
/// The scan owns its budget and marker for its lifetime: every note decision
/// reads or charges them, and holding the pair here keeps the helpers to the
/// two arguments they actually vary.
struct NoteScan<'a> {
    /// Exact length, when the attribute exposed one.
    known_len: Option<usize>,
    /// Positions the scan will consume.
    scan_limit: usize,
    /// Maximum notes the payload may keep.
    max_notes: usize,
    /// Maximum retained bytes for one note.
    max_note_bytes: usize,
    /// Notes retained so far.
    retained: Vec<String>,
    /// Aggregate allowance shared with the surrounding capture.
    budget: &'a mut CaptureBudget,
    /// Marker for the omissions this scan produces.
    marker: &'a mut PayloadTruncation,
    /// Positions consumed so far.
    visited: usize,
    /// Whether retention stopped because the ceiling was already full.
    tail_after_retention: bool,
    /// Whether the aggregate budget refused a note.
    exhausted: bool,
    /// Whether the iterator raised part way through.
    iteration_failed: bool,
    /// Whether the loop consumed every probe position.
    iterator_ended: bool,
}

impl<'a> NoteScan<'a> {
    /// Start a scan over a note attribute of `known_len`.
    fn new(
        known_len: Option<usize>,
        limits: &CaptureLimits,
        budget: &'a mut CaptureBudget,
        marker: &'a mut PayloadTruncation,
    ) -> Self {
        let probe_limit = limits.max_notes.saturating_add(1);
        let scan_limit = known_len.map_or(probe_limit, |length| length.min(probe_limit));
        Self {
            known_len,
            scan_limit,
            max_notes: limits.max_notes,
            max_note_bytes: limits.max_note_bytes,
            retained: Vec::with_capacity(scan_limit.min(limits.max_notes)),
            budget,
            marker,
            visited: 0,
            tail_after_retention: false,
            exhausted: false,
            iteration_failed: false,
            iterator_ended: false,
        }
    }

    /// Consume the attribute up to the scan ceiling.
    fn run(&mut self, iterator: &mut Bound<'_, PyIterator>) {
        for item in iterator.by_ref().take(self.scan_limit) {
            self.visited += 1;
            self.iterator_ended = self.visited == self.scan_limit;
            if !self.retain_item(item) {
                break;
            }
        }
    }

    /// Retain one scanned item; returns false when the scan must stop.
    fn retain_item(&mut self, item: PyResult<Bound<'_, PyAny>>) -> bool {
        let item = match item {
            Ok(item) => item,
            Err(_) => {
                self.iteration_failed = true;
                self.record_failure();
                return false;
            }
        };
        // Only real strings are notes; other types are skipped silently,
        // matching the existing partial-extraction rule.
        let Ok(note) = item.cast::<PyString>() else {
            return true;
        };
        if self.retained.len() >= self.max_notes {
            self.tail_after_retention = true;
            return false;
        }
        let rendered = values::bounded_string(note, self.max_note_bytes);
        if rendered.failed {
            self.record_failure();
            return true;
        }
        if !self.budget.charge_bytes(rendered.text.len()) {
            self.exhausted = true;
            return false;
        }
        // Only a note that survived the charge is part of the payload, so only
        // then can its shortening be reported as a property of retained text.
        self.marker.notes_truncated |= rendered.truncated;
        self.retained.push(rendered.text);
        true
    }

    /// Count one failed read on the marker.
    fn record_failure(&mut self) {
        self.marker.failed_elements = self.marker.failed_elements.saturating_add(1);
    }

    /// Consume one position past the scan and report whether a tail was proven.
    ///
    /// A successful extra item proves the attribute held more than the scan
    /// saw. A failing extra item is counted as a conversion failure rather than
    /// as an omitted note, because no ceiling has been shown to drop anything.
    fn probe_tail(&mut self, iterator: &mut Bound<'_, PyIterator>) -> bool {
        let ready = self.known_len.is_none()
            && !self.tail_after_retention
            && !self.exhausted
            && !self.iteration_failed
            && self.iterator_ended;
        if !ready {
            return false;
        }
        match iterator.next() {
            None => false,
            // Only a string proves a note was dropped; an unclassified item
            // leaves the tail unknown, which is not reported as an omitted
            // note.
            Some(Ok(item)) => item.cast::<PyString>().is_ok(),
            Some(Err(_)) => {
                self.record_failure();
                false
            }
        }
    }

    /// Record the notes the scan proved were dropped.
    fn record_omissions(&mut self, probed_tail: bool) {
        // A note is only counted as omitted when a probe proves one was
        // dropped, or when the budget refused a note it had already rendered.
        // Entries past the probe stay unclassified: their raw positions are not
        // evidence that they are notes, so the count is a confirmed minimum
        // rather than an inferred total.
        let omitted = usize::from(self.tail_after_retention || probed_tail || self.exhausted);
        self.marker.notes_omitted = self.marker.notes_omitted.saturating_add(as_u32(omitted));
    }
}

/// Read the `__notes__` attribute, distinguishing a missing attribute from a
/// raising one.
///
/// A non-iterable value never reaches this point; it is reported by the caller
/// that starts the iterator.
fn notes_attribute<'py>(
    exception: &Bound<'py, PyAny>,
    marker: &mut PayloadTruncation,
) -> Option<Bound<'py, PyAny>> {
    match exception.getattr("__notes__") {
        Ok(notes) if !notes.is_none() => Some(notes),
        Ok(_) => None,
        Err(error) if error.is_instance_of::<PyAttributeError>(exception.py()) => None,
        Err(_) => {
            marker.failed_elements = marker.failed_elements.saturating_add(1);
            None
        }
    }
}

/// Collect `__notes__` entries, stopping at the count and byte limits.
///
/// Exact built-in lists and tuples expose their C-level length without invoking
/// user code, which bounds the scan and keeps the probe unnecessary. Only
/// entries the scan reached are classified, so the omitted count is a minimum
/// either way: an entry the scan did not reach is not evidence that it was a
/// note. A subclass may override `__iter__`, so it is scanned through at most
/// `max_notes + 1` items and then probed with one further item, reporting one
/// omitted note when that probe yields a string. A probe that yields anything
/// else, or raises, leaves the tail unknown instead.
///
/// Returns `(retained, exhausted)`.
pub(super) fn retain_notes(
    exception: &Bound<'_, PyAny>,
    limits: &CaptureLimits,
    budget: &mut CaptureBudget,
    marker: &mut PayloadTruncation,
) -> (Vec<String>, bool) {
    let Some(notes) = notes_attribute(exception, marker) else {
        return (Vec::new(), false);
    };
    let Ok(mut iterator) = PyIterator::from_object(&notes) else {
        // A `__notes__` attribute that is not iterable is ignored, keeping the
        // existing degradation contract.
        marker.failed_elements = marker.failed_elements.saturating_add(1);
        return (Vec::new(), false);
    };
    let mut scan = NoteScan::new(attrs::exact_collection_len(&notes), limits, budget, marker);
    scan.run(&mut iterator);
    // An unknown-length scan that filled every probe position may have stopped
    // at the work ceiling rather than at the end of the attribute. One extra
    // item distinguishes the two without draining the iterator; when it exists
    // the scan is incomplete, but its size is unknown.
    let probed_note = scan.probe_tail(&mut iterator);
    scan.record_omissions(probed_note);
    (scan.retained, scan.exhausted)
}
