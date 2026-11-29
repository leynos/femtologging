//! Exact byte layouts for the formatter's structural cases.
//!
//! Each case is checked against both the production renderer and the
//! independent string-building reference. These literals are the contract the
//! bounded writer must preserve while it removes the intermediate copies.

use super::super::{format_exception_payload, format_stack_payload};
use super::reference::{reference_exception, reference_stack};
use crate::exception_schema::{ExceptionPayload, StackFrame, StackTracePayload};

/// Assert that production and reference output both match `expected`.
fn assert_exception_layout(payload: &ExceptionPayload, expected: &str) {
    assert_eq!(format_exception_payload(payload), expected);
    assert_eq!(reference_exception(payload), expected);
}

/// Assert that production and reference stack output both match `expected`.
fn assert_stack_layout(payload: &StackTracePayload, expected: &str) {
    assert_eq!(format_stack_payload(payload), expected);
    assert_eq!(reference_stack(payload), expected);
}

#[test]
fn nested_groups_render_one_prefix_per_level() {
    let mut inner = ExceptionPayload::new("InnerGroup", "inner");
    inner.exceptions = vec![
        ExceptionPayload::new("ValueError", "value error"),
        ExceptionPayload::new("TypeError", "type error"),
    ];
    let mut outer = ExceptionPayload::new("OuterGroup", "outer");
    outer.exceptions = vec![inner, ExceptionPayload::new("KeyError", "key error")];

    let expected = concat!(
        "Traceback (most recent call last):\n",
        "OuterGroup: outer\n",
        "  |\n",
        "  +---- [1]   |     Traceback (most recent call last):\n",
        "  |     InnerGroup: inner\n",
        "  |       |\n",
        "  |       +---- [1]   |     Traceback (most recent call last):\n",
        "  |       |     ValueError: value error\n",
        "  |       +---- [2]   |     Traceback (most recent call last):\n",
        "  |       |     TypeError: type error\n",
        "  +---- [2]   |     Traceback (most recent call last):\n",
        "  |     KeyError: key error\n",
    );

    assert_exception_layout(&outer, expected);
}

#[test]
fn multiline_and_empty_members_keep_their_line_layout() {
    let mut multiline =
        ExceptionPayload::new("Multi", "first\nsecond\r\nthird\rfourth\u{2028}fifth");
    multiline.notes = vec!["note one\nnote two\r\nnote three".to_owned()];
    let mut group = ExceptionPayload::new("Group", "head");
    group.exceptions = vec![multiline, ExceptionPayload::new("Empty", "")];

    let expected = concat!(
        "Traceback (most recent call last):\n",
        "Group: head\n",
        "  |\n",
        "  +---- [1]   |     Traceback (most recent call last):\n",
        "  |     Multi: first\n",
        "  |     second\n",
        "  |     third\rfourth\u{2028}fifth\n",
        "  |       note one\n",
        "  |     note two\n",
        "  |     note three\n",
        "  +---- [2]   |     Traceback (most recent call last):\n",
        "  |     Empty: \n",
    );

    assert_exception_layout(&group, expected);
}

#[test]
fn empty_message_lines_and_notes_keep_their_positions() {
    let mut payload = ExceptionPayload::new("Blank", "a\n\nb");
    payload.notes = vec![String::new()];

    let expected = concat!(
        "Traceback (most recent call last):\n",
        "Blank: a\n",
        "\n",
        "b\n",
        "  \n",
    );

    assert_exception_layout(&payload, expected);
}

#[test]
fn siblings_render_in_numbered_order() {
    let mut group = ExceptionPayload::new("Group", "siblings");
    group.exceptions = vec![
        ExceptionPayload::new("First", "one"),
        ExceptionPayload::new("Second", "two"),
        ExceptionPayload::new("Third", "three"),
    ];

    let expected = concat!(
        "Traceback (most recent call last):\n",
        "Group: siblings\n",
        "  |\n",
        "  +---- [1]   |     Traceback (most recent call last):\n",
        "  |     First: one\n",
        "  +---- [2]   |     Traceback (most recent call last):\n",
        "  |     Second: two\n",
        "  +---- [3]   |     Traceback (most recent call last):\n",
        "  |     Third: three\n",
    );

    assert_exception_layout(&group, expected);
}

#[test]
fn frames_and_columns_render_an_aligned_underline() {
    let mut frame = StackFrame::new("demo.py", 10, "main");
    frame.source_line = Some("    value = call()".to_owned());
    frame.colno = Some(13);
    frame.end_colno = Some(19);

    let mut payload = ExceptionPayload::new("FrameError", "boom").with_frames(vec![frame.clone()]);
    payload.notes = vec!["after frame".to_owned()];

    let expected = concat!(
        "Traceback (most recent call last):\n",
        "  File \"demo.py\", line 10, in main\n",
        "    value = call()\n",
        "            ^^^^^^\n",
        "FrameError: boom\n",
        "  after frame\n",
    );
    assert_exception_layout(&payload, expected);

    let stack = StackTracePayload::new(vec![frame]);
    let stack_expected = concat!(
        "Stack (most recent call last):\n",
        "  File \"demo.py\", line 10, in main\n",
        "    value = call()\n",
        "            ^^^^^^\n",
    );
    assert_stack_layout(&stack, stack_expected);
}

#[test]
fn a_cause_precedes_context_and_uses_the_cause_separator() {
    let mut payload = ExceptionPayload::new("Effect", "effect");
    payload.cause = Some(Box::new(ExceptionPayload::new("Cause", "cause")));
    payload.context = Some(Box::new(ExceptionPayload::new("Context", "context")));

    let expected = concat!(
        "Traceback (most recent call last):\n",
        "Cause: cause\n",
        "\n",
        "The above exception was the direct cause of the following exception:\n",
        "\n",
        "Traceback (most recent call last):\n",
        "Effect: effect\n",
    );

    assert_exception_layout(&payload, expected);
    assert!(!expected.contains("Context: context"));
}

#[test]
fn a_suppressed_context_is_not_rendered() {
    let mut payload = ExceptionPayload::new("Suppressed", "outer");
    payload.context = Some(Box::new(ExceptionPayload::new("Context", "hidden")));
    payload.suppress_context = true;

    let expected = concat!(
        "Traceback (most recent call last):\n",
        "Suppressed: outer\n",
    );

    assert_exception_layout(&payload, expected);
    assert!(!expected.contains("Context: hidden"));
}

#[test]
fn lone_carriage_returns_survive_group_prefixing() {
    let mut odd = ExceptionPayload::new("Odd", "a\rb");
    odd.notes = vec!["x\r".to_owned(), "y\r\nz".to_owned()];
    let mut group = ExceptionPayload::new("OddGroup", "o");
    group.exceptions = vec![odd];

    let expected = concat!(
        "Traceback (most recent call last):\n",
        "OddGroup: o\n",
        "  |\n",
        "  +---- [1]   |     Traceback (most recent call last):\n",
        "  |     Odd: a\rb\n",
        "  |       x\n",
        "  |       y\n",
        "  |     z\n",
    );

    assert_exception_layout(&group, expected);
}
