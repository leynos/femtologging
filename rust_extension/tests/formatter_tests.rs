//! Integration tests for the formatter's rendering of Python-facing log records.

use _femtologging_rs::{
    DefaultFormatter, ExceptionFormat, ExceptionPayload, FemtoFormatter, FemtoLevel,
    FemtoLogRecord, MAX_EXCEPTION_FORMAT_BYTES, MAX_EXCEPTION_FORMAT_DEPTH, StackFrame,
    StackTracePayload,
};
use rstest::rstest;

#[rstest]
#[case("core", FemtoLevel::Info, "hello", "core [INFO] hello")]
#[case("sys", FemtoLevel::Error, "fail", "sys [ERROR] fail")]
#[case("", FemtoLevel::Info, "", " [INFO] ")]
#[case("core", FemtoLevel::Warn, "⚠", "core [WARN] ⚠")]
#[case("core", FemtoLevel::Info, "one\ntwo", "core [INFO] one\\ntwo")]
#[case("core", FemtoLevel::Info, "one\rtwo", "core [INFO] one\\rtwo")]
#[case("core", FemtoLevel::Info, "one\r\ntwo", "core [INFO] one\\r\\ntwo")]
#[case("core", FemtoLevel::Info, "one\u{000B}two", "core [INFO] one\\u{b}two")]
#[case("core", FemtoLevel::Info, "one\u{000C}two", "core [INFO] one\\u{c}two")]
#[case(
    "core",
    FemtoLevel::Info,
    "one\u{001C}two",
    "core [INFO] one\\u{1c}two"
)]
#[case(
    "core",
    FemtoLevel::Info,
    "one\u{001D}two",
    "core [INFO] one\\u{1d}two"
)]
#[case(
    "core",
    FemtoLevel::Info,
    "one\u{001E}two",
    "core [INFO] one\\u{1e}two"
)]
#[case(
    "core",
    FemtoLevel::Info,
    "one\u{0085}two",
    "core [INFO] one\\u{85}two"
)]
#[case(
    "core",
    FemtoLevel::Info,
    "one\u{2028}two",
    "core [INFO] one\\u{2028}two"
)]
#[case(
    "core",
    FemtoLevel::Info,
    "one\u{2029}two",
    "core [INFO] one\\u{2029}two"
)]
#[case("core", FemtoLevel::Info, "trailing\n", "core [INFO] trailing\\n")]
#[case(
    "core",
    FemtoLevel::Info,
    "forged\nother [CRITICAL] message",
    "core [INFO] forged\\nother [CRITICAL] message"
)]
#[case(
    "core",
    FemtoLevel::Info,
    "forged\rother [CRITICAL] message",
    "core [INFO] forged\\rother [CRITICAL] message"
)]
#[case(
    "core",
    FemtoLevel::Info,
    "forged\r\nother [CRITICAL] message",
    "core [INFO] forged\\r\\nother [CRITICAL] message"
)]
#[case(
    "core",
    FemtoLevel::Info,
    r"literal\nsequence",
    r"core [INFO] literal\nsequence"
)]
#[case("core", FemtoLevel::Info, "column\tvalue", "core [INFO] column\tvalue")]
fn default_formatter_formats(
    #[case] logger: &str,
    #[case] level: FemtoLevel,
    #[case] message: &str,
    #[case] expected: &str,
) {
    let record = FemtoLogRecord::new(logger, level, message);
    let formatter = DefaultFormatter;
    assert_eq!(formatter.format(&record), expected);
}

/// Marker appended when a payload spends its configured output byte budget.
const OUTPUT_TRUNCATED_MARKER: &str = "... exception output truncated ...";

/// Marker written in place of a subtree beyond the nesting budget.
const DEPTH_TRUNCATED_MARKER: &str = "... exception nesting truncated ...";

#[test]
fn public_exception_formatting_is_bounded_by_bytes() {
    let payload = ExceptionPayload::new("Error", "x".repeat(MAX_EXCEPTION_FORMAT_BYTES + 1));

    let output = payload.format_exception();

    assert!(output.len() <= MAX_EXCEPTION_FORMAT_BYTES);
    assert!(output.ends_with(OUTPUT_TRUNCATED_MARKER));
}

#[test]
fn public_stack_formatting_is_bounded_by_bytes() {
    let mut frame = StackFrame::new("demo.py", 1, "main");
    frame.source_line = Some("x".repeat(MAX_EXCEPTION_FORMAT_BYTES + 1));

    let output = StackTracePayload::new(vec![frame]).format_exception();

    assert!(output.len() <= MAX_EXCEPTION_FORMAT_BYTES);
    assert!(output.ends_with(OUTPUT_TRUNCATED_MARKER));
}

#[test]
fn public_exception_formatting_is_bounded_by_depth() {
    let mut payload = ExceptionPayload::new("Level0", "leaf");
    for level in 1..=MAX_EXCEPTION_FORMAT_DEPTH + 1 {
        let mut wrapper = ExceptionPayload::new(format!("Level{level}"), format!("level {level}"));
        wrapper.cause = Some(Box::new(payload));
        payload = wrapper;
    }

    let output = payload.format_exception();

    assert!(output.contains(DEPTH_TRUNCATED_MARKER));
    assert!(!output.contains("Level0: leaf"));
    assert!(output.len() <= MAX_EXCEPTION_FORMAT_BYTES);
}

#[test]
fn default_formatter_budgets_stack_and_exception_separately() {
    let mut frame = StackFrame::new("demo.py", 1, "main");
    frame.source_line = Some("x".repeat(MAX_EXCEPTION_FORMAT_BYTES + 1));
    let stack = StackTracePayload::new(vec![frame]);
    let exception = ExceptionPayload::new("Error", "y".repeat(MAX_EXCEPTION_FORMAT_BYTES + 1));

    let rendered_stack = stack.format_exception();
    let rendered_exception = exception.format_exception();
    let record = FemtoLogRecord::new("core", FemtoLevel::Error, "failed")
        .with_stack(stack)
        .with_exception(exception);

    let output = DefaultFormatter.format(&record);

    assert_eq!(rendered_stack.len(), MAX_EXCEPTION_FORMAT_BYTES);
    assert_eq!(rendered_exception.len(), MAX_EXCEPTION_FORMAT_BYTES);
    assert_eq!(
        output,
        format!("core [ERROR] failed\n{rendered_stack}\n{rendered_exception}")
    );
    assert_eq!(output.matches(OUTPUT_TRUNCATED_MARKER).count(), 2);
}

#[test]
fn public_wide_multiline_nested_group_is_bounded() {
    let mut group = ExceptionPayload::new("ExceptionGroup", "wide multiline group");
    for index in 0..20 {
        let mut member = ExceptionPayload::new(
            format!("Member{index}"),
            format!("first line\nsecond line\n{}", "x".repeat(80_000)),
        );
        let mut nested = ExceptionPayload::new(
            format!("Nested{index}"),
            format!("nested first\n{}", "y".repeat(80_000)),
        );
        nested.exceptions = vec![ExceptionPayload::new(
            "Leaf",
            format!("leaf first\n{}", "z".repeat(80_000)),
        )];
        member.exceptions = vec![nested];
        group.exceptions.push(member);
    }

    let output = group.format_exception();

    assert!(output.len() <= MAX_EXCEPTION_FORMAT_BYTES);
    assert!(output.ends_with(OUTPUT_TRUNCATED_MARKER));
    assert!(output.starts_with("Traceback (most recent call last):\n"));
    assert!(output.contains("Member0: first line\n"));

    let record = FemtoLogRecord::new("core", FemtoLevel::Error, "wide").with_exception(group);
    let rendered = DefaultFormatter.format(&record);
    assert_eq!(rendered, format!("core [ERROR] wide\n{output}"));
}
