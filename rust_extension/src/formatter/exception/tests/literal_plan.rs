//! The literal layouts prescribed by the issue's incorporated coding plans.
//!
//! These are the specific fixtures the plans name: a documented
//! group-within-group example, top-level and note CR/LF endings, consecutive
//! carriage returns, Unicode separators, and multiple frames with exact
//! underlines.

use super::assert_exception_layout;
use crate::exception_schema::{ExceptionPayload, StackFrame};

#[test]
fn the_documented_group_within_group_layout_is_preserved() {
    let mut inner = ExceptionPayload::new("E", "a\r\nb\rc\r");
    inner.notes = vec!["one\n\ntwo\n".to_owned(), "end\r".to_owned()];
    let mut group = ExceptionPayload::new("G", "inner\r");
    group.notes = vec!["n\n\nz\n".to_owned()];
    group.exceptions = vec![inner, ExceptionPayload::new("E", "")];

    let expected = concat!(
        "Traceback (most recent call last):\n",
        "G: inner\r\n",
        "  n\n",
        "\n",
        "z\n",
        "\n",
        "  |\n",
        "  +---- [1]   |     Traceback (most recent call last):\n",
        "  |     E: a\n",
        "  |     b\rc\n",
        "  |       one\n",
        "  |     \n",
        "  |     two\n",
        "  |     \n",
        "  |       end\n",
        "  +---- [2]   |     Traceback (most recent call last):\n",
        "  |     E: \n",
    );

    assert_exception_layout(&group, expected);
}

#[test]
fn a_top_level_trailing_carriage_return_ends_the_header() {
    let payload = ExceptionPayload::new("E", "a\r");

    let expected = concat!("Traceback (most recent call last):\n", "E: a\r\n");

    assert_exception_layout(&payload, expected);
    assert!(expected.ends_with("E: a\r\n"));
}

#[test]
fn trailing_lf_and_crlf_in_messages_keep_their_bytes() {
    let lf = ExceptionPayload::new("E", "a\n");
    let crlf = ExceptionPayload::new("E", "a\r\n");

    assert_exception_layout(
        &lf,
        concat!("Traceback (most recent call last):\n", "E: a\n\n"),
    );
    assert_exception_layout(
        &crlf,
        concat!("Traceback (most recent call last):\n", "E: a\r\n\n"),
    );
}

#[test]
fn consecutive_cr_trailing_lf_and_unicode_separators_keep_their_bytes() {
    let mut payload = ExceptionPayload::new("E", "a\r\r\nb\n\r\nc\u{2028}d");
    payload.notes = vec!["x\r\r\ny\n".to_owned(), "z\r\n".to_owned(), String::new()];

    let expected = concat!(
        "Traceback (most recent call last):\n",
        "E: a\r\r\n",
        "b\n",
        "\r\n",
        "c\u{2028}d\n",
        "  x\r\r\ny\n\n",
        "  z\r\n\n",
        "  \n",
    );

    assert_exception_layout(&payload, expected);
}

#[test]
fn multiple_frames_render_each_exact_underline() {
    let mut first = StackFrame::new("demo.py", 10, "main");
    first.source_line = Some("    value = call()".to_owned());
    first.colno = Some(13);
    first.end_colno = Some(19);
    let mut second = StackFrame::new("helper.py", 20, "run");
    second.source_line = Some("  result = other()".to_owned());
    second.colno = Some(11);
    second.end_colno = Some(17);
    let payload = ExceptionPayload::new("MultiFrame", "boom").with_frames(vec![first, second]);

    let expected = concat!(
        "Traceback (most recent call last):\n",
        "  File \"demo.py\", line 10, in main\n",
        "    value = call()\n",
        "            ^^^^^^\n",
        "  File \"helper.py\", line 20, in run\n",
        "    result = other()\n",
        "            ^^^^^^\n",
        "MultiFrame: boom\n",
    );

    assert_exception_layout(&payload, expected);
}

#[test]
fn the_documented_group_fixture_passes_through_two_group_levels() {
    let mut inner = ExceptionPayload::new("E", "a\r\nb\rc\r");
    inner.notes = vec!["one\n\ntwo\n".to_owned(), "end\r".to_owned()];
    let mut group = ExceptionPayload::new("G", "inner\r");
    group.notes = vec!["n\n\nz\n".to_owned()];
    group.exceptions = vec![inner, ExceptionPayload::new("E", "")];
    let mut outer = ExceptionPayload::new("Outer", "outer");
    outer.exceptions = vec![group];

    let expected = concat!(
        "Traceback (most recent call last):\n",
        "Outer: outer\n",
        "  |\n",
        "  +---- [1]   |     Traceback (most recent call last):\n",
        "  |     G: inner\n",
        "  |       n\n",
        "  |     \n",
        "  |     z\n",
        "  |     \n",
        "  |       |\n",
        "  |       +---- [1]   |     Traceback (most recent call last):\n",
        "  |       |     E: a\n",
        "  |       |     b\rc\n",
        "  |       |       one\n",
        "  |       |     \n",
        "  |       |     two\n",
        "  |       |     \n",
        "  |       |       end\n",
        "  |       +---- [2]   |     Traceback (most recent call last):\n",
        "  |       |     E: \n",
    );

    assert_exception_layout(&outer, expected);
}
