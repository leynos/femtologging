//! Field visitors for tracing events and spans.
//!
//! Every value a `tracing` field can hand over is converted through the
//! bounded primitives in [`super::bounded_text`] and accounted for by a
//! [`CaptureBudget`]. The budget is queried before a value is formatted, so a
//! `Debug` implementation that would render megabytes is stopped at the cap
//! rather than allocated and discarded. Fields that cannot fit are omitted and
//! counted; values that fit only partially are truncated with a marker and
//! counted. The visitor itself never rejects a field expression by panicking.
//!
//! Event visitation extracts the `message` field into its own bounded slot.
//! Span visitation keeps `message` as an ordinary structured field, matching
//! the record shape events inherit from their spans.

use std::collections::BTreeMap;
use std::fmt;

use tracing::Event;
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Record};

use super::bounded_text::{
    BoundedText, TRUNCATION_MARKER, format_debug, format_display, truncate_text,
};
use super::capture_budget::{
    CaptureBudget, CaptureLoss, MAX_TRACING_MESSAGE_BYTES, ReplacementAdmission,
};
use crate::log_context::is_reserved_structured_key;

/// Captured tracing values split into an event message and structured fields.
#[derive(Debug, Default)]
pub(crate) struct CapturedFields {
    /// Event message, when the event supplies a field named `message`.
    pub(crate) message: Option<String>,
    /// Stringified fields retained for metadata or span context merging.
    pub(crate) key_values: BTreeMap<String, String>,
    /// What the capture had to shorten or drop.
    pub(crate) loss: CaptureLoss,
    /// UTF-8 bytes retained across `key_values` keys and values.
    total_bytes: usize,
}

impl CapturedFields {
    /// Return the bytes retained across the captured fields.
    ///
    /// Span extension storage keeps this figure so later updates can apply
    /// replacement accounting without rescanning the map.
    pub(crate) fn total_bytes(&self) -> usize {
        self.total_bytes
    }
}

/// Accumulates tracing fields while deciding whether `message` is special.
#[derive(Debug)]
struct FieldCaptureVisitor {
    /// Event message captured separately when not preserving message fields.
    message: Option<String>,
    /// Stringified fields captured in tracing visitation order.
    key_values: BTreeMap<String, String>,
    /// If true, treat `message` as a regular field instead of extracting it.
    /// This is used for spans, where `message` is just a structured field.
    preserve_message_field: bool,
    /// Resource budget and loss tally for this capture.
    budget: CaptureBudget,
}

impl FieldCaptureVisitor {
    /// Start an event visitor that extracts `message` from structured fields.
    fn for_event() -> Self {
        Self::new(false)
    }

    /// Start a span visitor that keeps every field, including `message`.
    fn for_span() -> Self {
        Self::new(true)
    }

    /// Build a visitor for either message policy.
    fn new(preserve_message_field: bool) -> Self {
        Self {
            message: None,
            key_values: BTreeMap::new(),
            preserve_message_field,
            budget: CaptureBudget::new(),
        }
    }

    /// Return whether this field is the event's message slot.
    fn is_message_field(&self, field: &Field) -> bool {
        field.name() == "message" && !self.preserve_message_field
    }

    /// Retain a bounded message, noting that the cap shortened it.
    fn store_message(&mut self, text: BoundedText) {
        if text.is_truncated() {
            self.budget.record_truncated_value();
        }
        self.message = Some(text.into_string());
    }

    /// Retain a bounded field value, noting that the cap shortened it.
    fn store_field(&mut self, field: &Field, text: BoundedText) {
        if text.is_truncated() {
            self.budget.record_truncated_value();
        }
        self.commit_field(field, text.into_string());
    }

    /// Admit a retained value and insert it under the field's name.
    fn commit_field(&mut self, field: &Field, value: String) {
        let previous_len = self.key_values.get(field.name()).map(String::len);
        self.budget.admit(field.name(), value.len(), previous_len);
        self.key_values.insert(field.name().to_owned(), value);
    }

    /// Retain a reserved event field name even when the budget cannot fit it.
    ///
    /// Final logger admission rejects any record whose structured map contains
    /// a reserved name. If capture omitted such a field for budget reasons, that
    /// rejection would silently disappear, so the key is retained with an empty
    /// value and without budget admission; the whole record is dropped either
    /// way. Span fields are exempt because merging prefixes their names, which
    /// makes them ordinary keys.
    fn retain_reserved_event_key(&mut self, field: &Field) -> bool {
        if self.preserve_message_field || !is_reserved_structured_key(field.name()) {
            return false;
        }
        self.key_values
            .insert(field.name().to_owned(), String::new());
        true
    }

    /// Admit a field, format its value with the available room, and retain it.
    ///
    /// The room is queried before `format` runs, so the formatter cannot
    /// allocate more than the budget permits even for a hostile `Debug`
    /// implementation. A complete value of zero, one or two bytes is retained
    /// even when that room is below the truncation-marker width; only a value
    /// that actually truncates without marker room is omitted.
    fn capture_field(&mut self, field: &Field, format: impl FnOnce(usize) -> BoundedText) {
        if self.retain_reserved_event_key(field) {
            return;
        }
        let previous_len = self.key_values.get(field.name()).map(String::len);
        let Some(room) = self
            .budget
            .try_reserve_format_room(field.name(), previous_len)
        else {
            return;
        };
        let text = format(room);
        if text.is_truncated() && room < TRUNCATION_MARKER.len() {
            self.budget.record_omitted_field();
            return;
        }
        self.store_field(field, text);
    }

    /// Admit a value whose length is already known, retaining it in full if it
    /// fits without needing a truncation marker.
    ///
    /// Short strings and scalars take this path so a replacement that frees
    /// bytes is not refused merely because the remaining room cannot also hold
    /// the marker.
    fn capture_known_len(&mut self, field: &Field, value: String) {
        if self.retain_reserved_event_key(field) {
            return;
        }
        let previous_len = self.key_values.get(field.name()).map(String::len);
        let retained =
            match self
                .budget
                .try_reserve_replacement(field.name(), value.len(), previous_len)
            {
                ReplacementAdmission::Fits => value,
                ReplacementAdmission::Capped(cap) => {
                    let bounded = truncate_text(value, cap);
                    if bounded.is_truncated() {
                        self.budget.record_truncated_value();
                    }
                    bounded.into_string()
                }
                ReplacementAdmission::Omitted => return,
            };
        self.commit_field(field, retained);
    }

    /// Admit a borrowed string field, retaining it in full when it fits.
    fn capture_str(&mut self, field: &Field, value: &str) {
        if self.retain_reserved_event_key(field) {
            return;
        }
        let previous_len = self.key_values.get(field.name()).map(String::len);
        let retained =
            match self
                .budget
                .try_reserve_replacement(field.name(), value.len(), previous_len)
            {
                ReplacementAdmission::Fits => value.to_owned(),
                ReplacementAdmission::Capped(cap) => {
                    let bounded = truncate_text(value, cap);
                    if bounded.is_truncated() {
                        self.budget.record_truncated_value();
                    }
                    bounded.into_string()
                }
                ReplacementAdmission::Omitted => return,
            };
        self.commit_field(field, retained);
    }

    /// Finish visitation and return owned message and field data.
    fn finish(self) -> CapturedFields {
        CapturedFields {
            message: self.message,
            key_values: self.key_values,
            loss: self.budget.loss(),
            total_bytes: self.budget.total_bytes(),
        }
    }
}

impl Visit for FieldCaptureVisitor {
    fn record_str(&mut self, field: &Field, value: &str) {
        if self.is_message_field(field) {
            self.store_message(truncate_text(value, MAX_TRACING_MESSAGE_BYTES));
        } else {
            self.capture_str(field, value);
        }
    }

    fn record_bool(&mut self, field: &Field, value: bool) {
        self.record_scalar(field, value.to_string());
    }

    fn record_i64(&mut self, field: &Field, value: i64) {
        self.record_scalar(field, value.to_string());
    }

    fn record_u64(&mut self, field: &Field, value: u64) {
        self.record_scalar(field, value.to_string());
    }

    fn record_i128(&mut self, field: &Field, value: i128) {
        self.record_scalar(field, value.to_string());
    }

    fn record_u128(&mut self, field: &Field, value: u128) {
        self.record_scalar(field, value.to_string());
    }

    fn record_f64(&mut self, field: &Field, value: f64) {
        self.record_scalar(field, value.to_string());
    }

    fn record_error(&mut self, field: &Field, value: &(dyn std::error::Error + 'static)) {
        if self.is_message_field(field) {
            self.store_message(format_display(value, MAX_TRACING_MESSAGE_BYTES));
        } else {
            self.capture_field(field, |cap| format_display(value, cap));
        }
    }

    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        if self.is_message_field(field) {
            self.store_message(format_debug(value, MAX_TRACING_MESSAGE_BYTES));
        } else {
            self.capture_field(field, |cap| format_debug(value, cap));
        }
    }

    fn record_bytes(&mut self, field: &Field, value: &[u8]) {
        if self.is_message_field(field) {
            self.store_message(format_debug(value, MAX_TRACING_MESSAGE_BYTES));
        } else {
            self.capture_field(field, |cap| format_debug(value, cap));
        }
    }
}

impl FieldCaptureVisitor {
    /// Retain a scalar rendered through `to_string()`.
    ///
    /// Scalars are short, but they still pass through the same cap and budget
    /// so a future `Display` implementation cannot bypass the policy.
    fn record_scalar(&mut self, field: &Field, text: String) {
        if self.is_message_field(field) {
            self.store_message(truncate_text(text, MAX_TRACING_MESSAGE_BYTES));
        } else {
            self.capture_known_len(field, text);
        }
    }
}

/// Capture an event's fields, extracting its `message` field when present.
pub(crate) fn capture_event(event: &Event<'_>) -> CapturedFields {
    let mut visitor = FieldCaptureVisitor::for_event();
    event.record(&mut visitor);
    visitor.finish()
}

/// Capture span-creation attributes while preserving `message` as a field.
pub(crate) fn capture_attributes(attrs: &Attributes<'_>) -> CapturedFields {
    let mut visitor = FieldCaptureVisitor::for_span();
    attrs.record(&mut visitor);
    visitor.finish()
}

/// Capture later span-record updates with the same field-preserving semantics.
pub(crate) fn capture_record(record: &Record<'_>) -> CapturedFields {
    let mut visitor = FieldCaptureVisitor::for_span();
    record.record(&mut visitor);
    visitor.finish()
}
