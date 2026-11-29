//! Tests for the text markers that report bounded capture omissions.
//!
//! Each marker is checked by position as well as presence: a reader must see
//! the omission where the missing data would have appeared, not merely
//! somewhere in the output.

use crate::exception_schema::{ExceptionPayload, PayloadTruncation, StackFrame, StackTracePayload};
use crate::formatter::{format_exception_payload, format_stack_payload};

/// Build a one-frame payload so the position of a marker is observable.
fn single_frame_stack() -> StackTracePayload {
    StackTracePayload::new(vec![StackFrame::new("demo.py", 7, "main")])
}

/// Build an exception payload with a single frame.
fn single_frame_exception() -> ExceptionPayload {
    ExceptionPayload::new("ValueError", "boom")
        .with_frames(vec![StackFrame::new("demo.py", 7, "main")])
}

/// The expected positions of a header, a marker and a retained frame.
struct MarkerOrder {
    /// Text that opens the rendered section.
    header: &'static str,
    /// Text that reports the omission.
    marker: &'static str,
    /// Text that identifies the retained frame.
    frame: &'static str,
}

/// Assert that the marker sits between the header and the frame.
///
/// The position is the contract: a marker rendered anywhere else would not
/// explain the data a reader is missing at that point.
fn assert_marker_between(output: &str, order: MarkerOrder) {
    let header = output.find(order.header).expect("header should be present");
    let marker = output
        .find(order.marker)
        .expect("omission marker should be present");
    let frame = output
        .find(order.frame)
        .expect("retained frame should be present");
    assert!(
        header < marker && marker < frame,
        "marker must sit between the header and the retained frames: {output}"
    );
}

/// Format a payload whose only nested exception is chained as cause or context.
fn format_chained(nested: ExceptionPayload, is_cause: bool, marker: PayloadTruncation) -> String {
    let payload = if is_cause {
        ExceptionPayload::new("ValueError", "boom").with_cause(nested)
    } else {
        ExceptionPayload::new("ValueError", "boom").with_context(nested)
    };
    format_exception_payload(&payload.with_truncation(marker))
}

#[test]
fn stack_frame_omission_marker_precedes_retained_frames() {
    let stack = StackTracePayload {
        truncation: PayloadTruncation {
            frames_omitted: 2,
            ..Default::default()
        }
        .into_option(),
        ..single_frame_stack()
    };

    let output = format_stack_payload(&stack);

    assert_marker_between(
        &output,
        MarkerOrder {
            header: "Stack (most recent call last):\n",
            marker: "... 2 earlier frames omitted ...\n",
            frame: "demo.py",
        },
    );
}

#[test]
fn a_lower_bound_frame_count_is_rendered_as_at_least() {
    let stack = StackTracePayload {
        truncation: PayloadTruncation {
            frames_omitted: 2,
            frames_omitted_is_lower_bound: true,
            ..Default::default()
        }
        .into_option(),
        ..single_frame_stack()
    };

    let output = format_stack_payload(&stack);

    assert!(
        output.contains("... at least 2 frames omitted ...\n"),
        "a walk that stopped early must not report an exact count: {output}"
    );
}

#[test]
fn exception_frame_omission_marker_precedes_retained_frames() {
    let payload = single_frame_exception().with_truncation(PayloadTruncation {
        frames_omitted: 5,
        ..Default::default()
    });

    let output = format_exception_payload(&payload);

    assert_marker_between(
        &output,
        MarkerOrder {
            header: "Traceback (most recent call last):\n",
            marker: "... 5 earlier frames omitted ...\n",
            frame: "demo.py",
        },
    );
}

#[test]
fn dropped_cause_and_context_render_their_own_markers() {
    let payload = ExceptionPayload::new("ValueError", "boom").with_truncation(PayloadTruncation {
        cause_omitted: true,
        context_omitted: true,
        ..Default::default()
    });

    let output = format_exception_payload(&payload);

    let cause = output
        .find("... exception cause omitted ...\n")
        .expect("cause marker should be present");
    let context = output
        .find("... exception context omitted ...\n")
        .expect("context marker should be present");
    // The markers stand in for exceptions that would have been rendered before
    // the current traceback, so they belong ahead of its header.
    let header = output
        .find("Traceback (most recent call last):\n")
        .expect("traceback header should be present");
    assert!(
        cause < context && context < header,
        "cause and context must render before the owning traceback: {output}"
    );
}

#[rstest::rstest]
#[case::displayed_cause(
    true,
    "root cause",
    false,
    "a retained cause must not also be reported as omitted"
)]
#[case::retained_context(
    false,
    "outer context",
    true,
    "the missing cause must still be reported beside a retained context"
)]
fn cause_marker_follows_whether_the_cause_is_displayed(
    #[case] is_cause: bool,
    #[case] message: &str,
    #[case] marker_expected: bool,
    #[case] reason: &str,
) {
    let output = format_chained(
        ExceptionPayload::new("OSError", message),
        is_cause,
        PayloadTruncation {
            cause_omitted: true,
            ..Default::default()
        },
    );

    assert!(output.contains(&format!("OSError: {message}")));
    assert_eq!(
        output.contains("... exception cause omitted ..."),
        marker_expected,
        "{reason}: {output}"
    );
}

#[test]
fn suppressed_displayed_context_still_reports_the_omission() {
    let context = ExceptionPayload::new("OSError", "ignored context");
    let mut payload = ExceptionPayload::new("ValueError", "boom")
        .with_context(context)
        .with_truncation(PayloadTruncation {
            context_omitted: true,
            ..Default::default()
        });
    payload.suppress_context = true;

    let output = format_exception_payload(&payload);

    assert!(
        !output.contains("ignored context"),
        "suppressed context must not be rendered: {output}"
    );
    assert!(
        output.contains("... exception context omitted ..."),
        "the omission marker must explain the missing context: {output}"
    );
}

#[rstest::rstest]
#[case::exact(4, false)]
#[case::lower_bound(2, true)]
fn group_omission_marker_reports_dropped_members(
    #[case] omitted: u32,
    #[case] is_lower_bound: bool,
) {
    let payload =
        ExceptionPayload::new("ExceptionGroup", "several").with_truncation(PayloadTruncation {
            exceptions_omitted: omitted,
            exceptions_omitted_is_lower_bound: is_lower_bound,
            ..Default::default()
        });

    let output = format_exception_payload(&payload);
    let qualifier = if is_lower_bound { "at least " } else { "" };

    assert!(
        output.contains(&format!(
            "  ... and {qualifier}{omitted} more exceptions ...\n"
        )),
        "group marker should report the dropped members: {output}"
    );
}

#[test]
fn group_omission_marker_follows_retained_members() {
    let mut payload =
        ExceptionPayload::new("ExceptionGroup", "several").with_truncation(PayloadTruncation {
            exceptions_omitted: 2,
            members_truncated: true,
            ..Default::default()
        });
    payload.exceptions = vec![ExceptionPayload::new("ValueError", "first member")];

    let output = format_exception_payload(&payload);

    let member = output
        .find("ValueError: first member")
        .expect("retained member should be present");
    let marker = output
        .find("  ... and 2 more exceptions ...\n")
        .expect("group marker should report the dropped members");
    assert!(
        member < marker,
        "the marker must follow the members it reports on: {output}"
    );
}

#[test]
fn summary_reports_every_omission_without_a_structural_marker() {
    let payload = ExceptionPayload::new("ValueError", "boom").with_truncation(PayloadTruncation {
        message_truncated: true,
        args_omitted: 2,
        args_truncated: true,
        notes_omitted: 3,
        notes_truncated: true,
        failed_elements: 4,
        members_truncated: true,
        budget_exhausted: true,
        ..Default::default()
    });

    let output = format_exception_payload(&payload);

    let expected = concat!(
        "... exception payload truncated (message truncated; 2 arguments omitted; ",
        "argument representations truncated; at least 3 notes omitted; notes truncated; ",
        "4 elements omitted after conversion failures; exception group members truncated; ",
        "capture budget exhausted) ...\n"
    );
    assert!(
        output.ends_with(expected),
        "summary should be the final line in a fixed order: {output}"
    );
}

#[test]
fn payload_without_a_marker_renders_no_truncation_text() {
    let exception = single_frame_exception();
    let stack = single_frame_stack();

    let exception_output = format_exception_payload(&exception);
    let stack_output = format_stack_payload(&stack);

    for output in [&exception_output, &stack_output] {
        assert!(
            !output.contains("omitted") && !output.contains("truncated"),
            "an untruncated payload must not invent markers: {output}"
        );
    }
}
