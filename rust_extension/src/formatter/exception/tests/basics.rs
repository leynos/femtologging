//! Behavioural checks that predate the bounded-writer refactor.
//!
//! These tests describe the public formatting contract rather than a byte
//! layout; the exact layouts live in the `literal` submodule.

use super::super::{ExceptionFormat, format_exception_payload, format_stack_payload};
use crate::exception_schema::{ExceptionPayload, StackFrame, StackTracePayload};

#[test]
fn trait_output_matches_function_output() {
    // Verify ExceptionFormat trait produces identical output to public functions
    let frame = StackFrame::new("test.py", 42, "test_func");
    let stack = StackTracePayload::new(vec![frame]);
    assert_eq!(stack.format_exception(), format_stack_payload(&stack));

    let exc = ExceptionPayload::new("ValueError", "test error");
    assert_eq!(exc.format_exception(), format_exception_payload(&exc));
}

#[test]
fn format_stack_frame_with_source_line() {
    let mut frame = StackFrame::new("example.py", 5, "do_something");
    frame.source_line = Some("    result = calculate()".to_string());

    let output = frame.format_exception();

    assert!(output.contains("example.py"));
    assert!(output.contains("line 5"));
    assert!(output.contains("do_something"));
    assert!(output.contains("result = calculate()"));
}

#[test]
fn format_stack_frame_with_column_indicators() {
    let mut frame = StackFrame::new("test.py", 10, "func");
    frame.source_line = Some("    x = foo()".to_string());
    frame.colno = Some(9); // 1-indexed, pointing to 'foo'
    frame.end_colno = Some(14); // end of 'foo()'

    let output = frame.format_exception();

    // Should have underline indicators
    assert!(output.contains("^"));
}

#[test]
fn format_exception_with_cause_chain() {
    let cause = ExceptionPayload::new("OSError", "file not found");
    let mut effect = ExceptionPayload::new("RuntimeError", "operation failed");
    effect.cause = Some(Box::new(cause));

    let output = format_exception_payload(&effect);

    assert!(output.contains("OSError: file not found"));
    assert!(output.contains("RuntimeError: operation failed"));
    assert!(output.contains("The above exception was the direct cause"));
}

#[test]
fn format_exception_with_context_chain() {
    let context = ExceptionPayload::new("ValueError", "invalid input");
    let mut effect = ExceptionPayload::new("TypeError", "type mismatch");
    effect.context = Some(Box::new(context));

    let output = format_exception_payload(&effect);

    assert!(output.contains("ValueError: invalid input"));
    assert!(output.contains("TypeError: type mismatch"));
    assert!(output.contains("During handling of the above exception"));
}

#[test]
fn format_exception_with_module() {
    let mut exception = ExceptionPayload::new("CustomError", "custom message");
    exception.module = Some("myapp.errors".to_string());

    let output = format_exception_payload(&exception);

    assert!(output.contains("myapp.errors.CustomError: custom message"));
}

#[test]
fn format_exception_with_notes() {
    let mut exception = ExceptionPayload::new("ValueError", "bad value");
    exception.notes = vec!["Note 1".to_string(), "Note 2".to_string()];

    let output = format_exception_payload(&exception);

    assert!(output.contains("  Note 1"));
    assert!(output.contains("  Note 2"));
}

#[test]
fn format_exception_group() {
    let nested1 = ExceptionPayload::new("ValueError", "value error");
    let nested2 = ExceptionPayload::new("TypeError", "type error");
    let mut group = ExceptionPayload::new("ExceptionGroup", "multiple errors");
    group.exceptions = vec![nested1, nested2];

    let output = format_exception_payload(&group);

    assert!(output.contains("[1]"));
    assert!(output.contains("[2]"));
    assert!(output.contains("ValueError: value error"));
    assert!(output.contains("TypeError: type error"));
}

#[test]
fn format_deep_exception_chain_no_stack_overflow() {
    // Build a 100-level cause chain and format it
    let mut current = ExceptionPayload::new("BaseError", "root cause");
    for i in 1..100 {
        let mut wrapper = ExceptionPayload::new(format!("Error{i}"), format!("level {i}"));
        wrapper.cause = Some(Box::new(current));
        current = wrapper;
    }

    // This should not stack overflow
    let output = format_exception_payload(&current);

    // Verify output contains markers from different levels
    assert!(output.contains("BaseError: root cause"));
    assert!(output.contains("Error99: level 99"));
    assert!(output.contains("The above exception was the direct cause"));
}
