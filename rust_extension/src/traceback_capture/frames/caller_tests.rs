//! Unit tests for the live-frame lookup's failure classification.
//!
//! The shallow-stack `ValueError` and an audit hook's identically worded error
//! differ in origin, and only the first means there is no stack to capture.

use pyo3::prelude::*;

use super::is_shallow_stack_error;

#[test]
fn a_python_raised_shallow_stack_message_is_not_a_missing_stack() {
    Python::attach(|py| {
        let error = py
            .run(
                c"raise ValueError('call stack is not deep enough')",
                None,
                None,
            )
            .expect_err("source should raise");

        assert!(
            !is_shallow_stack_error(&error, py),
            "an error that crossed a Python frame is a lost stack, not a missing one"
        );
    });
}

#[test]
fn the_interpreter_shallow_stack_error_is_a_missing_stack() {
    Python::attach(|py| {
        let sys = py.import("sys").expect("sys should import");
        let error = sys
            .call_method1("_getframe", (999_999,))
            .expect_err("the depth should exceed the stack");

        assert!(
            is_shallow_stack_error(&error, py),
            "the interpreter's own shallow-stack error means there is no frame"
        );
    });
}
