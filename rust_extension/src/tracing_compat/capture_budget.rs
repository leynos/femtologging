//! Resource budget for tracing field capture.
//!
//! The tracing bridge captures fields on the producer thread before the record
//! reaches femtologging's bounded logger queue, so the queue cannot limit how
//! much memory a single event or span asks the bridge to retain. This module
//! gives the bridge its own budget, using the same numbers as structured
//! context so a record that passes the bridge also passes final admission:
//!
//! - [`MAX_CONTEXT_KEYS`] keys in one captured map.
//! - [`MAX_KEY_BYTES`] UTF-8 bytes in one key.
//! - [`MAX_VALUE_BYTES`] UTF-8 bytes in one value.
//! - [`MAX_TOTAL_BYTES`] UTF-8 bytes across all retained keys and values.
//!
//! Two limits are specific to tracing because it has payloads structured
//! context does not: [`MAX_SPAN_DEPTH`] active spans merged into one event, and
//! [`MAX_TRACING_MESSAGE_BYTES`] for an event message or its fallback rendering.
//!
//! The policy is truncate-then-omit, never reject. A value that exceeds its
//! per-value or remaining aggregate room is shortened with the marker from
//! [`super::bounded_text`]; once no key, value or marker can fit, the field is
//! omitted. The event or span itself is still recorded. This keeps an
//! attacker-controlled field from turning an ordinary log call into a failed
//! one, while final logger admission remains the single authority on whether
//! the completed record is accepted.
//!
//! [`CaptureLoss`] records what was shortened or dropped so the bridge can
//! emit one rate-limited diagnostic per affected capture.

use super::bounded_text::TRUNCATION_MARKER;

pub(crate) use crate::log_context::{
    MAX_CONTEXT_KEYS, MAX_KEY_BYTES, MAX_TOTAL_BYTES, MAX_VALUE_BYTES,
};

/// Maximum number of active spans merged into one event.
pub(crate) const MAX_SPAN_DEPTH: usize = 16;

/// Maximum UTF-8 byte length of an event message or its fallback rendering.
pub(crate) const MAX_TRACING_MESSAGE_BYTES: usize = 16 * 1024;

/// What one capture shortened or dropped.
///
/// The counters exist for tests and for reasoning about a capture; the
/// diagnostic path only asks [`Self::is_loss`], because its unit is the capture
/// that lost data rather than the individual field.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct CaptureLoss {
    /// Values shortened to fit their per-value or aggregate budget.
    pub(crate) truncated_values: u64,
    /// Fields omitted because no bounded representation could fit.
    pub(crate) omitted_fields: u64,
    /// Spans dropped because the active scope exceeded [`MAX_SPAN_DEPTH`].
    pub(crate) omitted_spans: u64,
}

impl CaptureLoss {
    /// Return whether this capture shortened or dropped anything.
    pub(crate) fn is_loss(&self) -> bool {
        self.truncated_values > 0 || self.omitted_fields > 0 || self.omitted_spans > 0
    }

    /// Fold another capture's loss into this one.
    pub(crate) fn merge(&mut self, other: Self) {
        self.truncated_values += other.truncated_values;
        self.omitted_fields += other.omitted_fields;
        self.omitted_spans += other.omitted_spans;
    }

    /// Record one shortened value.
    pub(crate) fn record_truncated_value(&mut self) {
        self.truncated_values += 1;
    }

    /// Record one omitted span.
    pub(crate) fn record_omitted_span(&mut self) {
        self.omitted_spans += 1;
    }
}

/// Tracks retained keys and bytes while a capture admits fields.
#[derive(Debug, Default)]
pub(crate) struct CaptureBudget {
    /// Number of distinct keys retained in the captured map.
    entry_count: usize,
    /// UTF-8 bytes retained across keys and values.
    total_bytes: usize,
    /// What the capture had to shorten or drop.
    loss: CaptureLoss,
}

/// How a known candidate value may be retained for a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReplacementAdmission {
    /// The candidate fits in full and needs no truncation marker.
    Fits,
    /// The candidate may be retained up to this cap, then truncated.
    Capped(usize),
    /// No bounded representation fits; the field is omitted.
    Omitted,
}

impl CaptureBudget {
    /// Start an empty budget for a new event or span.
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Start a budget from a map that is already retained.
    ///
    /// Span updates apply candidates on top of the fields stored at creation,
    /// so their budget must count those fields before deciding what room a
    /// replacement or a new field has.
    pub(crate) fn seeded(entry_count: usize, total_bytes: usize) -> Self {
        Self {
            entry_count,
            total_bytes,
            loss: CaptureLoss::default(),
        }
    }

    /// Return the UTF-8 bytes retained across keys and values.
    pub(crate) fn total_bytes(&self) -> usize {
        self.total_bytes
    }

    /// Return what this capture has shortened or dropped so far.
    pub(crate) fn loss(&self) -> CaptureLoss {
        self.loss
    }

    /// Return the raw room available for a value before its formatter runs.
    ///
    /// `previous_value_len` is `Some` when the key is already present, which
    /// frees its old value's bytes and does not consume another key slot.
    /// Unlike the known-candidate path, this does not require space for the
    /// truncation marker: a formatter may produce a complete value of zero, one
    /// or two bytes that fits. The caller formats under this cap and decides
    /// whether a completed value is retained or a truncated value without
    /// marker room is omitted. A refusal for key length, key count or key cost
    /// is tallied here, so the caller must not record it again.
    pub(crate) fn format_room(
        &mut self,
        key: &str,
        previous_value_len: Option<usize>,
    ) -> Option<usize> {
        let room = self.replacement_room(key, previous_value_len);
        if room.is_none() {
            self.loss.omitted_fields += 1;
        }
        room
    }

    /// Decide how a known candidate value may be retained for `key`.
    ///
    /// When the candidate is already in hand, it is admitted in full if it
    /// fits the remaining room, even when that room is below the truncation
    /// marker width: replacing a 1,024-byte value with a one-byte one frees
    /// enough room without needing a marker. A candidate that does not fit is
    /// capped for truncation when marker room remains, or omitted. A refusal is
    /// tallied here so callers do not double count.
    pub(crate) fn admit_replacement(
        &mut self,
        key: &str,
        candidate_len: usize,
        previous_value_len: Option<usize>,
    ) -> ReplacementAdmission {
        let room = self.replacement_room(key, previous_value_len);
        let Some(room) = room else {
            self.loss.omitted_fields += 1;
            return ReplacementAdmission::Omitted;
        };
        if candidate_len <= room {
            return ReplacementAdmission::Fits;
        }
        if room >= TRUNCATION_MARKER.len() {
            return ReplacementAdmission::Capped(room);
        }
        self.loss.omitted_fields += 1;
        ReplacementAdmission::Omitted
    }

    /// Return the room left for a candidate after its key cost and freed bytes.
    ///
    /// `None` means the key itself cannot be admitted: it is too long, the map
    /// is at its key limit, or its own bytes would exceed the aggregate. A
    /// replacement of an existing key can never exceed the aggregate through
    /// key cost alone, so this mainly protects new span fields.
    fn replacement_room(&self, key: &str, previous_value_len: Option<usize>) -> Option<usize> {
        if key.len() > MAX_KEY_BYTES {
            return None;
        }
        if previous_value_len.is_none() && self.entry_count >= MAX_CONTEXT_KEYS {
            return None;
        }
        let is_new_key = previous_value_len.is_none();
        let freed = previous_value_len.unwrap_or(0);
        let key_cost = if is_new_key { key.len() } else { 0 };
        let used = self
            .total_bytes
            .saturating_sub(freed)
            .checked_add(key_cost)?;
        let remaining = MAX_TOTAL_BYTES.checked_sub(used)?;
        Some(MAX_VALUE_BYTES.min(remaining))
    }

    /// Record that `value_len` bytes were retained for `key`.
    ///
    /// Call this only after [`Self::format_room`] or
    /// [`Self::admit_replacement`] admitted the field and the retained value
    /// was bounded to that room.
    pub(crate) fn admit(&mut self, key: &str, value_len: usize, previous_value_len: Option<usize>) {
        let is_new_key = previous_value_len.is_none();
        let freed = previous_value_len.unwrap_or(0);
        self.total_bytes = self
            .total_bytes
            .saturating_sub(freed)
            .saturating_add(if is_new_key { key.len() } else { 0 })
            .saturating_add(value_len);
        if is_new_key {
            self.entry_count += 1;
        }
    }

    /// Record one value that had to be shortened.
    pub(crate) fn record_truncated_value(&mut self) {
        self.loss.record_truncated_value();
    }

    /// Record one field that had to be omitted.
    pub(crate) fn record_omitted_field(&mut self) {
        self.loss.omitted_fields += 1;
    }
}

#[cfg(test)]
#[path = "capture_budget_tests.rs"]
mod tests;
