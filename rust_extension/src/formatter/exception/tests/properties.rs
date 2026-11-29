//! Generated tests that compare the bounded renderer with the reference.
//!
//! The case count is deliberately small: each case can build a recursive
//! payload tree, and the reference deliberately materializes every nested
//! rendering. The literal tests pin the shapes; these properties cover the
//! rule over arbitrary Unicode, multiline text, and arbitrary fragment splits.

use proptest::prelude::*;

use super::super::writer::{
    BoundedWriter, ExceptionWrite, MemberWriter, OUTPUT_TRUNCATED_MARKER, TRUNCATION_RESERVE,
};
use super::super::{
    MAX_EXCEPTION_FORMAT_BYTES, MAX_EXCEPTION_FORMAT_DEPTH, format_exception_payload,
    format_exception_with_limits, format_stack_payload,
};
use super::limits_with;
use super::reference::{
    reference_exception, reference_exception_with_depth, reference_member_prefix, reference_stack,
};
use crate::exception_schema::{ExceptionPayload, PayloadTruncation, StackFrame, StackTracePayload};

/// Generate short arbitrary Unicode text, including CR, LF, and separators.
fn text_strategy() -> impl Strategy<Value = String> {
    prop::collection::vec(any::<char>(), 0..10)
        .prop_map(|characters| characters.into_iter().collect())
}

/// Generate one frame with a small column span.
fn frame_strategy() -> impl Strategy<Value = StackFrame> {
    (
        text_strategy(),
        0u32..40,
        text_strategy(),
        prop::option::of(text_strategy()),
        prop::option::of(0u32..16),
        prop::option::of(0u32..16),
    )
        .prop_map(
            |(filename, lineno, function, source_line, colno, end_colno)| StackFrame {
                filename,
                lineno,
                function,
                source_line,
                colno,
                end_colno,
                ..StackFrame::default()
            },
        )
}

/// Generate a bounded truncation marker with arbitrary counts and flags.
fn truncation_strategy() -> impl Strategy<Value = PayloadTruncation> {
    (
        any::<u32>(),
        any::<u32>(),
        any::<u32>(),
        any::<u32>(),
        any::<u32>(),
        prop::array::uniform16(any::<bool>()),
    )
        .prop_map(
            |(args, notes, frames, exceptions, failed, flags)| PayloadTruncation {
                message_truncated: flags[0],
                args_omitted: args,
                args_truncated: flags[1],
                notes_omitted: notes,
                notes_truncated: flags[2],
                frames_omitted: frames,
                frames_omitted_is_lower_bound: flags[3],
                cause_omitted: flags[4],
                context_omitted: flags[5],
                exceptions_omitted: exceptions,
                exceptions_omitted_is_lower_bound: flags[8],
                members_truncated: flags[6],
                failed_elements: failed,
                budget_exhausted: flags[7],
            },
        )
}

/// Generate a recursively nested exception payload.
fn payload_strategy() -> impl Strategy<Value = ExceptionPayload> {
    let leaf = (text_strategy(), text_strategy())
        .prop_map(|(type_name, message)| ExceptionPayload::new(type_name, message));
    leaf.prop_recursive(4, 24, 3, |inner| {
        (
            text_strategy(),
            text_strategy(),
            prop::collection::vec(text_strategy(), 0..3),
            prop::collection::vec(frame_strategy(), 0..2),
            prop::collection::vec(inner.clone(), 0..3),
            prop::option::of(inner.clone()),
            prop::option::of(inner),
            prop::option::of(truncation_strategy()),
            any::<bool>(),
        )
            .prop_map(
                |(
                    type_name,
                    message,
                    notes,
                    frames,
                    exceptions,
                    cause,
                    context,
                    truncation,
                    suppress_context,
                )| {
                    let mut payload = ExceptionPayload::new(type_name, message);
                    payload.notes = notes;
                    payload.frames = frames;
                    payload.exceptions = exceptions;
                    payload.cause = cause.map(Box::new);
                    payload.context = context.map(Box::new);
                    payload.truncation = truncation.and_then(PayloadTruncation::into_option);
                    payload.suppress_context = suppress_context;
                    payload
                },
            )
    })
}

/// Generate a standalone stack payload with bounded frames.
fn stack_strategy() -> impl Strategy<Value = StackTracePayload> {
    (
        prop::collection::vec(frame_strategy(), 0..3),
        prop::option::of(truncation_strategy()),
    )
        .prop_map(|(frames, truncation)| {
            let mut payload = StackTracePayload::new(frames);
            payload.truncation = truncation.and_then(PayloadTruncation::into_option);
            payload
        })
}

/// Render `text` through one member adapter in the supplied chunk sizes.
fn render_member_in_chunks(text: &str, sizes: &[usize]) -> String {
    let mut sink = BoundedWriter::new(super::super::ExceptionFormatLimits::default());
    {
        let mut member = MemberWriter::new(&mut sink);
        let mut remaining = text;
        for &size in sizes {
            if remaining.is_empty() {
                break;
            }
            let end = next_chunk_end(remaining, size);
            member
                .write_text(&remaining[..end])
                .expect("generated member text fits the default budget");
            remaining = &remaining[end..];
        }
        if !remaining.is_empty() {
            member
                .write_text(remaining)
                .expect("generated member text fits the default budget");
        }
        member
            .finish()
            .expect("generated member text fits the default budget");
    }
    sink.into_string()
}

/// Return a char-boundary end for a chunk of at most `size` bytes.
///
/// A zero size still makes progress, so an arbitrary size sequence cannot
/// stall the loop.
fn next_chunk_end(text: &str, size: usize) -> usize {
    let mut end = size.min(text.len());
    while end < text.len() && !text.is_char_boundary(end) {
        end += 1;
    }
    if end == 0 {
        return text.chars().next().map_or(0, char::len_utf8);
    }
    end
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn default_rendering_matches_the_reference(payload in payload_strategy()) {
        let output = format_exception_payload(&payload);
        let reference = reference_exception(&payload);
        prop_assert_eq!(output, reference);
    }

    #[test]
    fn stack_rendering_matches_the_reference(stack in stack_strategy()) {
        let output = format_stack_payload(&stack);
        let reference = reference_stack(&stack);
        prop_assert_eq!(output, reference);
    }

    #[test]
    fn depth_limited_rendering_matches_the_reference(
        payload in payload_strategy(),
        max_depth in 0usize..5,
    ) {
        let output = format_exception_with_limits(
            &payload,
            limits_with(MAX_EXCEPTION_FORMAT_BYTES, max_depth),
        );
        let reference = reference_exception_with_depth(&payload, max_depth);
        prop_assert!(output.len() < MAX_EXCEPTION_FORMAT_BYTES);
        prop_assert_eq!(output, reference);
    }

    #[test]
    fn small_budgets_truncate_to_the_longest_reference_prefix(
        payload in payload_strategy(),
        offset in 0usize..256,
    ) {
        let reference = reference_exception(&payload);
        let span = reference.len().saturating_sub(TRUNCATION_RESERVE);
        prop_assume!(span > 0);
        let max_bytes = TRUNCATION_RESERVE + (offset % span);
        let output = format_exception_with_limits(
            &payload,
            limits_with(max_bytes, MAX_EXCEPTION_FORMAT_DEPTH),
        );

        let body_limit = max_bytes - TRUNCATION_RESERVE;
        let mut body_len = body_limit.min(reference.len());
        while body_len > 0 && !reference.is_char_boundary(body_len) {
            body_len -= 1;
        }
        let mut expected = reference[..body_len].to_owned();
        if !expected.is_empty() && !expected.ends_with('\n') {
            expected.push('\n');
        }
        expected.push_str(OUTPUT_TRUNCATED_MARKER);

        prop_assert!(output.len() <= max_bytes);
        prop_assert_eq!(output, expected);
    }

    #[test]
    fn member_adapter_matches_the_line_prefix_reference(
        text in text_strategy(),
        sizes in prop::collection::vec(0usize..8, 0..12),
    ) {
        let expected = reference_member_prefix(&text);
        let actual = render_member_in_chunks(&text, &sizes);
        prop_assert_eq!(actual, expected);
    }
}
