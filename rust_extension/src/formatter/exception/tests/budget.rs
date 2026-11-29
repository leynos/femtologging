//! Boundary tests for the aggregate output byte budget.
//!
//! The writer accepts content through the full ceiling, so a rendering that
//! fits exactly is never marked. One byte beyond it, the retained text is cut
//! at a UTF-8 boundary, a partial line is terminated, and the marker is
//! appended without exceeding the ceiling.

use super::super::writer::{
    BoundedWriter, CONTENT_CHUNK_BYTES, ExceptionWrite, MEMBER_PREFIX, MemberWriter,
    OUTPUT_TRUNCATED_MARKER, Stopped, TRUNCATION_RESERVE,
};
use super::super::{
    ExceptionFormat, MAX_EXCEPTION_FORMAT_BYTES, MAX_EXCEPTION_FORMAT_DEPTH,
    format_exception_with_limits,
};
use super::{limits_with, limits_with_bytes};
use crate::exception_schema::{ExceptionPayload, StackFrame};

/// Assert that `output` is `body`, a line feed, and the truncation marker.
fn assert_truncated_output(output: &str, body: &str, max_bytes: usize) {
    assert_eq!(output, format!("{body}\n{OUTPUT_TRUNCATED_MARKER}"));
    assert_eq!(output.len(), max_bytes);
}

#[test]
fn content_at_the_total_limit_is_kept() {
    let max_bytes = TRUNCATION_RESERVE + 8;
    let content = "x".repeat(max_bytes);
    let mut writer = BoundedWriter::new(limits_with_bytes(max_bytes));

    writer.write_text(&content).expect("content fits exactly");

    assert_eq!(writer.into_string(), content);
}

#[test]
fn content_past_the_limit_stops_within_the_total_budget() {
    let max_bytes = TRUNCATION_RESERVE + 8;
    let mut writer = BoundedWriter::new(limits_with_bytes(max_bytes));

    assert_eq!(writer.write_text(&"x".repeat(max_bytes + 1)), Err(Stopped));

    let output = writer.into_string();
    assert_truncated_output(&output, &"x".repeat(8), max_bytes);
}

#[test]
fn an_incoming_multibyte_cut_steps_back_to_a_character_boundary() {
    let max_bytes = TRUNCATION_RESERVE + 2;
    let mut writer = BoundedWriter::new(limits_with_bytes(max_bytes));
    let content = format!("a{}", "é".repeat(19));

    assert_eq!(writer.write_text(&content), Err(Stopped));

    let output = writer.into_string();
    assert_eq!(output, format!("a\n{OUTPUT_TRUNCATED_MARKER}"));
    assert!(output.len() <= max_bytes);
    assert!(!output.contains('\u{FFFD}'));
}

#[test]
fn retained_output_is_cut_at_a_character_boundary_on_overflow() {
    let max_bytes = TRUNCATION_RESERVE + 2;
    let mut writer = BoundedWriter::new(limits_with_bytes(max_bytes));

    writer
        .write_text("aé")
        .expect("three bytes fit the total ceiling");
    assert_eq!(
        writer.write_text(&"x".repeat(TRUNCATION_RESERVE)),
        Err(Stopped)
    );

    let output = writer.into_string();
    assert_eq!(output, format!("a\n{OUTPUT_TRUNCATED_MARKER}"));
    assert!(!output.contains('\u{FFFD}'));
}

#[test]
fn a_cut_immediately_after_a_newline_does_not_add_another() {
    let max_bytes = TRUNCATION_RESERVE + 4;
    let mut writer = BoundedWriter::new(limits_with_bytes(max_bytes));
    let content = format!("abc\n{}", "x".repeat(TRUNCATION_RESERVE + 1));

    assert_eq!(writer.write_text(&content), Err(Stopped));

    let output = writer.into_string();
    assert_eq!(output, format!("abc\n{OUTPUT_TRUNCATED_MARKER}"));
    assert_eq!(output.matches('\n').count(), 1);
}

#[test]
fn zero_and_sub_reserve_budgets_are_clamped_to_the_marker_reserve() {
    for max_bytes in [0, OUTPUT_TRUNCATED_MARKER.len(), TRUNCATION_RESERVE - 1] {
        let fitting = "x".repeat(TRUNCATION_RESERVE);
        let mut writer = BoundedWriter::new(limits_with_bytes(max_bytes));
        writer
            .write_text(&fitting)
            .expect("the clamped ceiling accepts the reserve-sized content");
        assert_eq!(writer.into_string(), fitting);

        let mut writer = BoundedWriter::new(limits_with_bytes(max_bytes));
        assert_eq!(
            writer.write_text(&"x".repeat(TRUNCATION_RESERVE + 1)),
            Err(Stopped)
        );
        assert_eq!(writer.into_string(), OUTPUT_TRUNCATED_MARKER);
    }
}

#[test]
fn budget_stop_makes_later_writes_no_ops() {
    let max_bytes = TRUNCATION_RESERVE + 1;
    let mut writer = BoundedWriter::new(limits_with_bytes(max_bytes));
    writer
        .write_text(&"x".repeat(max_bytes))
        .expect("the total ceiling fits");

    assert_eq!(writer.write_text("y"), Err(Stopped));
    assert_eq!(writer.write_text("z"), Err(Stopped));

    let output = writer.into_string();
    assert_truncated_output(&output, "x", max_bytes);
}

#[test]
fn repeated_writes_stop_at_the_budget() {
    let max_bytes = TRUNCATION_RESERVE + 10;
    let mut writer = BoundedWriter::new(limits_with_bytes(max_bytes));

    assert_eq!(writer.write_repeated(b'^', usize::MAX), Err(Stopped));

    let output = writer.into_string();
    assert_truncated_output(&output, &"^".repeat(10), max_bytes);
}

#[test]
fn nested_members_stop_scanning_when_the_sink_stops() {
    let max_bytes = TRUNCATION_RESERVE + 8;
    let mut sink = BoundedWriter::new(limits_with_bytes(max_bytes));
    let mut outer = MemberWriter::new(&mut sink);
    let input = "x".repeat(1_000_000);

    let (result, inner_scanned) = {
        let mut inner = MemberWriter::new(&mut outer);
        let result = inner.write_text(&input);
        (result, inner.scanned_bytes())
    };

    assert_eq!(result, Err(Stopped));
    assert!(
        inner_scanned <= CONTENT_CHUNK_BYTES,
        "inner adapter scanned {inner_scanned} bytes"
    );
    // The outer adapter also scans the fixed member prefix written before
    // the content chunk.
    assert!(
        outer.scanned_bytes() <= CONTENT_CHUNK_BYTES + MEMBER_PREFIX.len(),
        "outer adapter scanned {} bytes",
        outer.scanned_bytes()
    );
}

#[test]
fn a_multibyte_message_cut_keeps_valid_utf8() {
    let payload = ExceptionPayload::new("Error", "é".repeat(80));
    let max_bytes = TRUNCATION_RESERVE + 64;

    let output =
        format_exception_with_limits(&payload, limits_with(max_bytes, MAX_EXCEPTION_FORMAT_DEPTH));

    assert!(output.len() <= max_bytes);
    assert!(output.ends_with(OUTPUT_TRUNCATED_MARKER));
    assert!(!output.contains('\u{FFFD}'));
}

#[test]
fn a_maximum_column_span_stops_at_the_default_budget() {
    let mut frame = StackFrame::new("demo.py", 1, "main");
    frame.source_line = Some("x".to_owned());
    frame.colno = Some(1);
    frame.end_colno = Some(u32::MAX);

    let output = frame.format_exception();

    assert_eq!(output.len(), MAX_EXCEPTION_FORMAT_BYTES);
    assert!(output.ends_with(OUTPUT_TRUNCATED_MARKER));
}
