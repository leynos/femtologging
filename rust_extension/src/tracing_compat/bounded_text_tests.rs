//! Tests for byte-bounded text capture.
//!
//! These pin the properties that make the sink safe to hand to an arbitrary
//! `Debug` implementation: the cap is never exceeded, truncation is always
//! marked within the cap, UTF-8 boundaries survive, formatting stops at the
//! first rejected write, and a formatter that fails on its own is replaced
//! rather than allowed to panic.

use std::fmt;
use std::fmt::Write as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use proptest::prelude::*;

use super::{
    BoundedWriter, FORMAT_FAILURE_PLACEHOLDER, TRUNCATION_MARKER, format_debug, format_display,
    truncate_text,
};

/// Assert that the captured text is valid UTF-8, inside its cap, and marked.
fn assert_truncated_within(text: &str, limit: usize) {
    assert!(
        text.len() <= limit,
        "captured {} bytes for a {limit}-byte cap: {text:?}",
        text.len()
    );
    assert!(
        text.ends_with(TRUNCATION_MARKER),
        "truncated text must end with the marker: {text:?}"
    );
}

#[test]
fn a_value_at_the_cap_is_retained_without_a_marker() {
    let captured = truncate_text("abcdef", 6);
    assert!(!captured.is_truncated());
    assert_eq!(captured.into_string(), "abcdef");
}

#[test]
fn an_over_cap_value_keeps_the_marker_inside_the_cap() {
    let captured = truncate_text("abcdefgh", 6);
    assert!(captured.is_truncated());
    assert_eq!(captured.into_string(), "abc…");
}

#[test]
fn truncation_stops_on_a_utf8_boundary() {
    // Five two-byte code points; a seven-byte cap leaves four bytes for the
    // prefix even though the marker itself needs three.
    let captured = truncate_text("ééééé", 7);
    assert!(captured.is_truncated());
    let text = captured.into_string();
    assert_truncated_within(&text, 7);
    assert_eq!(text, "éé…");
}

#[test]
fn truncation_after_a_multi_byte_character_does_not_split_it() {
    // The prefix cap lands inside the first code point, so only the marker is
    // retained rather than half a character.
    let captured = truncate_text("ééé", 4);
    assert!(captured.is_truncated());
    assert_eq!(captured.into_string(), "…");
}

#[test]
fn an_owned_value_at_the_cap_is_returned_unchanged() {
    let captured = truncate_text(String::from("abcdef"), 6);
    assert!(!captured.is_truncated());
    assert_eq!(captured.into_string(), "abcdef");
}

#[test]
fn an_owned_value_beyond_the_cap_is_truncated_on_a_boundary() {
    let captured = truncate_text(String::from("ééééé"), 7);
    assert!(captured.is_truncated());
    assert_eq!(captured.into_string(), "éé…");
}

#[test]
fn a_writer_accepting_exactly_the_cap_is_not_truncated() {
    let mut writer = BoundedWriter::new(3);
    writer.write_str("abc").expect("an exact fit must succeed");
    assert!(!writer.is_truncated());
    assert_eq!(writer.finish().into_string(), "abc");
}

#[test]
fn a_writer_stops_a_chatty_formatter_at_the_first_overflow() {
    let attempts = Arc::new(AtomicUsize::new(0));
    let captured = format_debug(
        &MegaWriter {
            attempts: attempts.as_ref(),
        },
        64,
    );

    assert!(captured.is_truncated());
    let text = captured.into_string();
    assert_eq!(text.len(), 64);
    assert!(text.ends_with(TRUNCATION_MARKER));
    assert_eq!(
        attempts.load(Ordering::SeqCst),
        5,
        "a 16-byte chunk stream under a 64-byte cap must stop on the fifth write"
    );
}

#[test]
fn a_failing_formatter_becomes_a_fixed_placeholder() {
    let captured = format_debug(&FailingDebug, 1024);
    assert!(!captured.is_truncated());
    assert_eq!(captured.into_string(), FORMAT_FAILURE_PLACEHOLDER);
}

/// A `Debug` implementation that keeps writing 16-byte chunks for 1 MiB.
struct MegaWriter<'a> {
    /// Number of `write_str` calls the formatter attempted.
    attempts: &'a AtomicUsize,
}

impl fmt::Debug for MegaWriter<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let chunk = "0123456789abcdef";
        for _ in 0..(1024 * 1024 / chunk.len()) {
            self.attempts.fetch_add(1, Ordering::SeqCst);
            formatter.write_str(chunk)?;
        }
        Ok(())
    }
}

/// A `Debug` implementation that fails without exceeding any cap.
struct FailingDebug;

impl fmt::Debug for FailingDebug {
    fn fmt(&self, _formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        Err(fmt::Error)
    }
}

/// A `Display` value that writes a fixed text.
struct FixedDisplay<'a>(&'a str);

impl fmt::Display for FixedDisplay<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.0)
    }
}

/// A `Display` implementation that fails without exceeding any cap.
struct FailingDisplay;

impl fmt::Display for FailingDisplay {
    fn fmt(&self, _formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        Err(fmt::Error)
    }
}

#[test]
fn an_over_cap_display_value_is_truncated() {
    let text = "d".repeat(5_000);
    let captured = format_display(&FixedDisplay(&text), 64);
    assert!(captured.is_truncated());
    let output = captured.into_string();
    assert_eq!(output.len(), 64);
    assert!(output.ends_with(TRUNCATION_MARKER));
}

#[test]
fn an_exact_fit_display_value_is_complete() {
    let captured = format_display(&FixedDisplay("abc"), 3);
    assert!(!captured.is_truncated());
    assert_eq!(captured.into_string(), "abc");
}

#[test]
fn a_failing_display_becomes_a_fixed_placeholder() {
    let captured = format_display(&FailingDisplay, 1_024);
    assert!(!captured.is_truncated());
    assert_eq!(captured.into_string(), FORMAT_FAILURE_PLACEHOLDER);
}

proptest! {
    /// Truncation never exceeds the cap and keeps a prefix of the input.
    #[test]
    fn truncation_respects_the_cap_and_keeps_a_prefix(text in ".*", limit in 0usize..2_048) {
        let original = text.clone();
        let captured = truncate_text(text, limit);
        let truncated = captured.is_truncated();
        let output = captured.into_string();
        prop_assert!(output.len() <= limit);
        if truncated {
            if limit >= TRUNCATION_MARKER.len() {
                let prefix = output
                    .strip_suffix(TRUNCATION_MARKER)
                    .expect("a truncated value ends with the marker");
                prop_assert!(original.starts_with(prefix));
            }
        } else {
            prop_assert_eq!(output, original);
        }
    }

    /// The writer never accepts more bytes than its cap.
    #[test]
    fn the_writer_never_accepts_more_than_the_cap(
        chunks in prop::collection::vec(".{0,24}", 0..64),
        limit in 0usize..512,
    ) {
        let mut writer = BoundedWriter::new(limit);
        let mut accepted = 0usize;
        for chunk in chunks {
            if writer.write_str(&chunk).is_ok() {
                accepted += chunk.len();
            }
        }
        let text = writer.finish().into_string();
        prop_assert!(text.len() <= limit);
        prop_assert!(accepted <= limit);
    }
}
