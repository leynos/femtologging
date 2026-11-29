//! Exact layouts for group members that carry line breaks, frames, or links.
//!
//! These cases pin the interaction between the member adapter's prefixing and
//! the structures a member can contain. Each is checked against the production
//! renderer and the independent reference.

use super::assert_exception_layout;
use crate::exception_schema::{ExceptionPayload, StackFrame};

#[test]
fn a_nested_group_with_crlf_and_lone_cr_keeps_every_line_boundary() {
    let mut inner_member = ExceptionPayload::new(
        "Inner",
        "inner first\r\ninner second\rinner third\ninner fourth\u{2028}inner fifth",
    );
    inner_member.notes = vec!["inner note one\r\ninner note two\rinner note three".to_owned()];
    let mut inner_group = ExceptionPayload::new("InnerGroup", "inner group\r\nhead");
    inner_group.exceptions = vec![inner_member];
    let mut multi = ExceptionPayload::new("Multi", "first\r\nsecond\rthird\nfourth\u{2028}fifth");
    multi.notes = vec!["note one\r\nnote two\rnote three".to_owned()];
    multi.exceptions = vec![inner_group];
    let mut outer = ExceptionPayload::new("OuterGroup", "outer\r\nhead");
    outer.exceptions = vec![multi, ExceptionPayload::new("Sibling", "sibling\r\nline")];

    let expected = concat!(
        "Traceback (most recent call last):\n",
        "OuterGroup: outer\r\nhead\n",
        "  |\n",
        "  +---- [1]   |     Traceback (most recent call last):\n",
        "  |     Multi: first\n",
        "  |     second\rthird\n",
        "  |     fourth\u{2028}fifth\n",
        "  |       note one\n",
        "  |     note two\rnote three\n",
        "  |       |\n",
        "  |       +---- [1]   |     Traceback (most recent call last):\n",
        "  |       |     InnerGroup: inner group\n",
        "  |       |     head\n",
        "  |       |       |\n",
        "  |       |       +---- [1]   |     Traceback (most recent call last):\n",
        "  |       |       |     Inner: inner first\n",
        "  |       |       |     inner second\rinner third\n",
        "  |       |       |     inner fourth\u{2028}inner fifth\n",
        "  |       |       |       inner note one\n",
        "  |       |       |     inner note two\rinner note three\n",
        "  +---- [2]   |     Traceback (most recent call last):\n",
        "  |     Sibling: sibling\n",
        "  |     line\n",
    );

    assert_exception_layout(&outer, expected);
}

#[test]
fn a_group_member_with_frames_keeps_the_frame_and_underline_prefix() {
    let mut frame = StackFrame::new("demo.py", 10, "main");
    frame.source_line = Some("    value = call()".to_owned());
    frame.colno = Some(13);
    frame.end_colno = Some(19);
    let mut member = ExceptionPayload::new("FrameError", "boom").with_frames(vec![frame]);
    member.notes = vec!["after frame".to_owned()];
    let mut group = ExceptionPayload::new("Group", "frames");
    group.exceptions = vec![member, ExceptionPayload::new("Other", "other")];

    let expected = concat!(
        "Traceback (most recent call last):\n",
        "Group: frames\n",
        "  |\n",
        "  +---- [1]   |     Traceback (most recent call last):\n",
        "  |       File \"demo.py\", line 10, in main\n",
        "  |         value = call()\n",
        "  |                 ^^^^^^\n",
        "  |     FrameError: boom\n",
        "  |       after frame\n",
        "  +---- [2]   |     Traceback (most recent call last):\n",
        "  |     Other: other\n",
    );

    assert_exception_layout(&group, expected);
}

#[test]
fn group_members_keep_their_cause_and_context_separators() {
    let mut cause_member = ExceptionPayload::new("CauseMember", "cause member");
    cause_member.cause = Some(Box::new(ExceptionPayload::new("Cause", "cause")));
    cause_member.context = Some(Box::new(ExceptionPayload::new("HiddenContext", "hidden")));
    let mut context_member = ExceptionPayload::new("ContextMember", "context member");
    context_member.context = Some(Box::new(ExceptionPayload::new("Context", "context")));
    let mut group = ExceptionPayload::new("Group", "links");
    group.exceptions = vec![cause_member, context_member];

    let expected = concat!(
        "Traceback (most recent call last):\n",
        "Group: links\n",
        "  |\n",
        "  +---- [1]   |     Traceback (most recent call last):\n",
        "  |     Cause: cause\n",
        "  |     \n",
        "  |     The above exception was the direct cause of the following exception:\n",
        "  |     \n",
        "  |     Traceback (most recent call last):\n",
        "  |     CauseMember: cause member\n",
        "  +---- [2]   |     Traceback (most recent call last):\n",
        "  |     Context: context\n",
        "  |     \n",
        "  |     During handling of the above exception, another exception occurred:\n",
        "  |     \n",
        "  |     Traceback (most recent call last):\n",
        "  |     ContextMember: context member\n",
    );

    assert_exception_layout(&group, expected);
    assert!(!expected.contains("HiddenContext"));
}
