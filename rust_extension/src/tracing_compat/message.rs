//! Bounded fallback rendering for tracing events without a message.
//!
//! The fallback is built incrementally into a byte-capped sink so a
//! message-less event cannot duplicate its whole metadata payload as a second
//! allocation. The prefix stays readable when the cap is reached.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use super::bounded_text::{BoundedText, BoundedWriter};
use super::capture_budget::MAX_TRACING_MESSAGE_BYTES;

/// Message used when a tracing event has no `message` field.
pub(crate) const FALLBACK_EVENT_MESSAGE: &str = "tracing event";

/// Build a stable fallback message from captured fields.
///
/// The rendering is written incrementally into a bounded sink so a
/// message-less event cannot duplicate its whole metadata payload as a second
/// allocation.
pub(crate) fn fallback_message(key_values: &BTreeMap<String, String>) -> BoundedText {
    if key_values.is_empty() {
        return BoundedText::complete(FALLBACK_EVENT_MESSAGE.to_owned());
    }

    let mut writer = BoundedWriter::new(MAX_TRACING_MESSAGE_BYTES);
    let _ = writer.write_str(FALLBACK_EVENT_MESSAGE);
    let _ = writer.write_str(" (");
    for (index, (key, value)) in key_values.iter().enumerate() {
        if index > 0 {
            let _ = writer.write_str(", ");
        }
        let _ = write!(writer, "{key}={value}");
    }
    let _ = writer.write_str(")");
    writer.finish()
}
