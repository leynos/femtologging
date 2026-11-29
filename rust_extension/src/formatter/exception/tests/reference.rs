//! An independent string-building reference renderer.
//!
//! The production renderer streams through one bounded writer. This reference
//! keeps the pre-refactor construction: render each nested payload to a
//! `String`, then apply `str::lines()` at every group-member boundary. The
//! literal tests pin both renderers to the same bytes; the property tests use
//! the reference as an oracle over generated trees.

use crate::exception_schema::{ExceptionPayload, StackFrame, StackTracePayload};
use crate::formatter::exception_markers::{
    format_exception_summary, format_omitted_links, push_frame_omission,
};

use super::super::writer::DEPTH_TRUNCATED_MARKER;

/// Render `payload` without an effective nesting limit.
pub(super) fn reference_exception(payload: &ExceptionPayload) -> String {
    reference_exception_at(payload, 0, usize::MAX)
}

/// Render `payload` with an explicit nesting-edge ceiling.
pub(super) fn reference_exception_with_depth(
    payload: &ExceptionPayload,
    max_depth: usize,
) -> String {
    reference_exception_at(payload, 0, max_depth)
}

/// Render a standalone stack with the pre-refactor string construction.
pub(super) fn reference_stack(payload: &StackTracePayload) -> String {
    let mut output = String::from("Stack (most recent call last):\n");
    push_frame_omission(&mut output, payload.truncation.as_ref());
    for frame in &payload.frames {
        output.push_str(&reference_frame(frame));
    }
    output.push_str(&format_exception_summary(payload.truncation.as_ref()));
    output
}

/// Apply the member prefix to every line, as `str::lines()` splits the text.
pub(super) fn reference_member_prefix(text: &str) -> String {
    let mut output = String::new();
    for line in text.lines() {
        output.push_str("  |     ");
        output.push_str(line);
        output.push('\n');
    }
    output
}

/// Render one payload at `depth` with the pre-refactor construction.
fn reference_exception_at(payload: &ExceptionPayload, depth: usize, max_depth: usize) -> String {
    let mut output = reference_chain(payload, depth, max_depth);
    output.push_str(&reference_body(payload));
    output.push_str(&reference_notes(&payload.notes));
    output.push_str(&reference_group(payload, depth, max_depth));
    output.push_str(&format_exception_summary(payload.truncation.as_ref()));
    output
}

/// Render the retained cause or context, then markers for omitted links.
fn reference_chain(payload: &ExceptionPayload, depth: usize, max_depth: usize) -> String {
    let mut output = String::new();
    if let Some(cause) = payload.cause.as_deref() {
        output.push_str(&reference_predecessor(cause, depth, max_depth));
        output
            .push_str("\nThe above exception was the direct cause of the following exception:\n\n");
    } else if let Some(context) = reference_displayed_context(payload) {
        output.push_str(&reference_predecessor(context, depth, max_depth));
        output
            .push_str("\nDuring handling of the above exception, another exception occurred:\n\n");
    }
    output.push_str(&format_omitted_links(
        payload.truncation.as_ref(),
        payload.cause.is_some(),
        reference_displayed_context(payload).is_some(),
    ));
    output
}

/// Select the context the reference renderer displays, independently.
///
/// The reference keeps its own precedence rule so a regression in the
/// production selector does not silently affect both sides of a comparison.
fn reference_displayed_context(payload: &ExceptionPayload) -> Option<&ExceptionPayload> {
    if payload.cause.is_some() || payload.suppress_context {
        return None;
    }
    payload.context.as_deref()
}

/// Render a cause or context, or the nesting marker when too deep.
fn reference_predecessor(payload: &ExceptionPayload, depth: usize, max_depth: usize) -> String {
    let next_depth = depth.saturating_add(1);
    if next_depth > max_depth {
        format!("{DEPTH_TRUNCATED_MARKER}\n")
    } else {
        reference_exception_at(payload, next_depth, max_depth)
    }
}

/// Render the traceback header, frames, and exception header line.
fn reference_body(payload: &ExceptionPayload) -> String {
    let mut output = String::from("Traceback (most recent call last):\n");
    push_frame_omission(&mut output, payload.truncation.as_ref());
    for frame in &payload.frames {
        output.push_str(&reference_frame(frame));
    }
    output.push_str(&reference_header(payload));
    output
}

/// Render the exception header line (module, type, and message).
fn reference_header(payload: &ExceptionPayload) -> String {
    if let Some(module) = payload.module.as_ref() {
        format!("{}.{}: {}\n", module, payload.type_name, payload.message)
    } else {
        format!("{}: {}\n", payload.type_name, payload.message)
    }
}

/// Render exception notes as indented lines.
fn reference_notes(notes: &[String]) -> String {
    let mut output = String::new();
    for note in notes {
        output.push_str(&format!("  {note}\n"));
    }
    output
}

/// Render exception groups with the pre-refactor line-by-line prefixing.
fn reference_group(payload: &ExceptionPayload, depth: usize, max_depth: usize) -> String {
    let omitted = payload
        .truncation
        .map_or(0, |marker| marker.exceptions_omitted);
    let is_lower_bound = payload
        .truncation
        .is_some_and(|marker| marker.exceptions_omitted_is_lower_bound);
    if payload.exceptions.is_empty() && omitted == 0 {
        return String::new();
    }

    let mut output = String::from("  |\n");
    let next_depth = depth.saturating_add(1);
    for (index, member) in payload.exceptions.iter().enumerate() {
        output.push_str(&format!("  +---- [{}] ", index + 1));
        if next_depth > max_depth {
            output.push_str("  |     ");
            output.push_str(DEPTH_TRUNCATED_MARKER);
            output.push('\n');
        } else {
            let nested = reference_exception_at(member, next_depth, max_depth);
            for line in nested.lines() {
                output.push_str("  |     ");
                output.push_str(line);
                output.push('\n');
            }
        }
    }
    push_reference_group_tail(&mut output, omitted, is_lower_bound);
    output
}

/// Append the reference group tail, qualified when the count is a minimum.
fn push_reference_group_tail(output: &mut String, omitted: u32, is_lower_bound: bool) {
    if omitted == 0 {
        return;
    }
    let qualifier = if is_lower_bound { "at least " } else { "" };
    output.push_str(&format!(
        "  ... and {qualifier}{omitted} more exceptions ...\n"
    ));
}

/// Render one stack frame with the pre-refactor string construction.
fn reference_frame(frame: &StackFrame) -> String {
    let mut output = format!(
        "  File \"{}\", line {}, in {}\n",
        frame.filename, frame.lineno, frame.function
    );

    let Some(source) = frame.source_line.as_ref() else {
        return output;
    };
    let trimmed = source.trim_start();
    let trimmed_end = trimmed.trim_end();
    if trimmed_end.is_empty() {
        return output;
    }

    output.push_str(&format!("    {trimmed_end}\n"));
    if let Some(underline) =
        reference_column_underline(source, trimmed, frame.colno, frame.end_colno)
    {
        output.push_str(&underline);
    }

    output
}

/// Build the underline line with the pre-refactor string construction.
fn reference_column_underline(
    source: &str,
    trimmed_source: &str,
    colno: Option<u32>,
    end_colno: Option<u32>,
) -> Option<String> {
    let (colno, end_colno) = colno.zip(end_colno)?;

    let leading_trimmed = source.len() - trimmed_source.len();
    let col_start = (colno.saturating_sub(1) as usize).saturating_sub(leading_trimmed);
    let col_end = (end_colno.saturating_sub(1) as usize).saturating_sub(leading_trimmed);
    let underline_len = col_end.saturating_sub(col_start).max(1);

    Some(format!(
        "    {}{}\n",
        " ".repeat(col_start),
        "^".repeat(underline_len)
    ))
}
