//! Boundary tests for the exception nesting budget.
//!
//! The root payload is at depth 0. A cause, context, or group-member descent
//! adds one edge. These tests pin the last rendered level, the replacement of
//! exactly one over-depth subtree, and the contexts that the formatter skips
//! before the budget can apply to them.

use super::super::writer::DEPTH_TRUNCATED_MARKER;
use super::super::{
    MAX_EXCEPTION_FORMAT_BYTES, MAX_EXCEPTION_FORMAT_DEPTH, format_exception_with_limits,
};
use super::limits_with;
use crate::exception_schema::ExceptionPayload;

/// Build a cause chain with `edges` links and uniquely named nodes.
fn cause_chain(edges: usize) -> ExceptionPayload {
    let mut current = ExceptionPayload::new("Level0", "leaf");
    for level in 1..=edges {
        let mut wrapper = ExceptionPayload::new(format!("Level{level}"), format!("group {level}"));
        wrapper.cause = Some(Box::new(current));
        current = wrapper;
    }
    current
}

/// Build nested groups with `edges` links and a sibling at every level.
fn nested_groups(edges: usize) -> ExceptionPayload {
    let mut current = ExceptionPayload::new("Level0", "leaf");
    for level in 1..=edges {
        let mut group = ExceptionPayload::new(format!("Level{level}"), format!("group {level}"));
        group.exceptions = vec![
            ExceptionPayload::new(format!("Sibling{level}"), format!("sibling {level}")),
            current,
        ];
        current = group;
    }
    current
}

/// Render at `max_depth` with the default byte ceiling.
fn render_at_depth(payload: &ExceptionPayload, max_depth: usize) -> String {
    format_exception_with_limits(payload, limits_with(MAX_EXCEPTION_FORMAT_BYTES, max_depth))
}

#[test]
fn cause_chain_below_the_limit_renders_every_link() {
    let output = render_at_depth(&cause_chain(2), 3);

    for name in ["Level0: leaf", "Level1: group 1", "Level2: group 2"] {
        assert!(output.contains(name), "missing {name}: {output}");
    }
    assert!(!output.contains(DEPTH_TRUNCATED_MARKER));
}

#[test]
fn cause_chain_at_the_limit_renders_the_last_permitted_node() {
    let output = render_at_depth(&cause_chain(2), 2);

    for name in ["Level0: leaf", "Level1: group 1", "Level2: group 2"] {
        assert!(output.contains(name), "missing {name}: {output}");
    }
    assert!(!output.contains(DEPTH_TRUNCATED_MARKER));
}

#[test]
fn cause_chain_beyond_the_limit_replaces_the_whole_excess_subtree() {
    let output = render_at_depth(&cause_chain(4), 2);

    for retained in ["Level4: group 4", "Level3: group 3", "Level2: group 2"] {
        assert!(output.contains(retained), "missing {retained}: {output}");
    }
    assert!(!output.contains("Level1: group 1"));
    assert!(!output.contains("Level0: leaf"));
    assert_eq!(output.matches(DEPTH_TRUNCATED_MARKER).count(), 1);

    let marker = output
        .find(DEPTH_TRUNCATED_MARKER)
        .expect("the nesting marker should be present");
    let retained = output
        .find("Level2: group 2")
        .expect("the last permitted node should be present");
    assert!(
        marker < retained,
        "the marker stands where the excess cause belonged, before the retained body: {output}"
    );
}

#[test]
fn nested_groups_below_the_limit_render_every_member() {
    let output = render_at_depth(&nested_groups(2), 3);

    for name in [
        "Level0: leaf",
        "Level1: group 1",
        "Level2: group 2",
        "Sibling1: sibling 1",
        "Sibling2: sibling 2",
    ] {
        assert!(output.contains(name), "missing {name}: {output}");
    }
    assert!(!output.contains(DEPTH_TRUNCATED_MARKER));
}

#[test]
fn nested_groups_at_the_limit_render_the_last_permitted_level() {
    let output = render_at_depth(&nested_groups(2), 2);

    for name in [
        "Level0: leaf",
        "Level1: group 1",
        "Level2: group 2",
        "Sibling1: sibling 1",
        "Sibling2: sibling 2",
    ] {
        assert!(output.contains(name), "missing {name}: {output}");
    }
    assert!(!output.contains(DEPTH_TRUNCATED_MARKER));
}

#[test]
fn nested_groups_beyond_the_limit_mark_each_excess_member() {
    let output = render_at_depth(&nested_groups(3), 2);

    for retained in [
        "Level3: group 3",
        "Level2: group 2",
        "Level1: group 1",
        "Sibling3: sibling 3",
        "Sibling2: sibling 2",
    ] {
        assert!(output.contains(retained), "missing {retained}: {output}");
    }
    assert!(!output.contains("Level0: leaf"));
    assert!(!output.contains("Sibling1: sibling 1"));
    assert_eq!(output.matches(DEPTH_TRUNCATED_MARKER).count(), 2);
}

#[test]
fn the_default_nesting_budget_allows_128_edges() {
    let payload = cause_chain(MAX_EXCEPTION_FORMAT_DEPTH);

    let output = render_at_depth(&payload, MAX_EXCEPTION_FORMAT_DEPTH);

    assert!(output.contains(&format!(
        "Level{MAX_EXCEPTION_FORMAT_DEPTH}: group {MAX_EXCEPTION_FORMAT_DEPTH}"
    )));
    assert!(output.contains("Level0: leaf"));
    assert!(!output.contains(DEPTH_TRUNCATED_MARKER));
}

#[test]
fn one_edge_beyond_the_default_budget_is_marked() {
    let payload = cause_chain(MAX_EXCEPTION_FORMAT_DEPTH + 1);

    let output = render_at_depth(&payload, MAX_EXCEPTION_FORMAT_DEPTH);

    assert!(output.contains(&format!(
        "Level{MAX_EXCEPTION_FORMAT_DEPTH}: group {MAX_EXCEPTION_FORMAT_DEPTH}"
    )));
    assert!(!output.contains("Level0: leaf"));
    assert_eq!(output.matches(DEPTH_TRUNCATED_MARKER).count(), 1);
}

#[test]
fn a_suppressed_context_does_not_consume_the_nesting_budget() {
    let mut payload = ExceptionPayload::new("Outer", "outer");
    payload.context = Some(Box::new(ExceptionPayload::new("Context", "hidden")));
    payload.suppress_context = true;

    let output = render_at_depth(&payload, 0);

    assert!(!output.contains("Context: hidden"));
    assert!(!output.contains(DEPTH_TRUNCATED_MARKER));
}

#[test]
fn a_retained_cause_bypasses_context_at_the_nesting_limit() {
    let mut payload = ExceptionPayload::new("Outer", "outer");
    payload.cause = Some(Box::new(ExceptionPayload::new("Cause", "cause")));
    payload.context = Some(Box::new(ExceptionPayload::new("Context", "hidden")));

    let output = render_at_depth(&payload, 0);

    assert!(!output.contains("Cause: cause"));
    assert!(!output.contains("Context: hidden"));
    assert_eq!(output.matches(DEPTH_TRUNCATED_MARKER).count(), 1);
    assert!(output.starts_with(DEPTH_TRUNCATED_MARKER));
}
