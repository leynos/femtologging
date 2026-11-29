//! Boundary tests for the exception nesting budget.
//!
//! The root payload is at depth 0. A cause, context, or group-member descent
//! adds one edge. These tests pin the last rendered level, the replacement of
//! exactly one over-depth subtree, and the contexts that the formatter skips
//! before the budget can apply to them.

use rstest::rstest;

use super::super::writer::DEPTH_TRUNCATED_MARKER;
use super::super::{
    MAX_EXCEPTION_FORMAT_BYTES, MAX_EXCEPTION_FORMAT_DEPTH, format_exception_with_limits,
};
use super::limits_with;
use crate::exception_schema::ExceptionPayload;

/// Which link a chain builder follows.
#[derive(Clone, Copy, Debug)]
enum ChainKind {
    /// An explicit `raise ... from ...` cause.
    Cause,
    /// An implicit `__context__` link.
    Context,
}

impl ChainKind {
    /// Return the separator that follows a retained link of this kind.
    fn separator(self) -> &'static str {
        match self {
            Self::Cause => "The above exception was the direct cause of the following exception:",
            Self::Context => "During handling of the above exception, another exception occurred:",
        }
    }
}

/// Build a chain with `edges` links of `kind` and uniquely named nodes.
fn chain(edges: usize, kind: ChainKind) -> ExceptionPayload {
    let mut current = ExceptionPayload::new("Level0", "leaf");
    for level in 1..=edges {
        let mut wrapper = ExceptionPayload::new(format!("Level{level}"), format!("group {level}"));
        match kind {
            ChainKind::Cause => wrapper.cause = Some(Box::new(current)),
            ChainKind::Context => wrapper.context = Some(Box::new(current)),
        }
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

/// The retained names and scenario description used by a depth assertion.
struct NameExpectation<'a> {
    /// The scenario description used in assertion messages.
    description: &'a str,
    /// The substrings that must be present.
    names: &'a [&'a str],
}

/// Assert that every retained name is present and no nesting marker was written.
fn assert_all_names_present(output: &str, expectation: &NameExpectation<'_>) {
    for name in expectation.names {
        assert!(
            output.contains(name),
            "{}: missing {name}: {output}",
            expectation.description
        );
    }
    assert!(
        !output.contains(DEPTH_TRUNCATED_MARKER),
        "{}: unexpected nesting marker: {output}",
        expectation.description
    );
}

/// Assert that `names` appear in the given order.
fn assert_retained_order(output: &str, names: &[&str], description: &str) {
    let mut last = 0;
    for name in names {
        let Some(position) = output.find(name) else {
            panic!("{description}: missing {name}");
        };
        assert!(position >= last, "{description}: {name} is out of order");
        last = position;
    }
}

#[rstest]
#[case(ChainKind::Cause, 2, "cause at the limit")]
#[case(ChainKind::Cause, 3, "cause below the limit")]
#[case(ChainKind::Context, 2, "context at the limit")]
#[case(ChainKind::Context, 3, "context below the limit")]
fn chain_within_the_limit_renders_every_link(
    #[case] kind: ChainKind,
    #[case] max_depth: usize,
    #[case] description: &str,
) {
    let output = render_at_depth(&chain(2, kind), max_depth);

    assert_all_names_present(
        &output,
        &NameExpectation {
            description,
            names: &["Level0: leaf", "Level1: group 1", "Level2: group 2"],
        },
    );
}

#[rstest]
#[case(ChainKind::Cause, "cause")]
#[case(ChainKind::Context, "context")]
fn chain_beyond_the_limit_replaces_the_whole_excess_subtree(
    #[case] kind: ChainKind,
    #[case] description: &str,
) {
    let output = render_at_depth(&chain(4, kind), 2);

    for retained in ["Level4: group 4", "Level3: group 3", "Level2: group 2"] {
        assert!(
            output.contains(retained),
            "{description}: missing {retained}: {output}"
        );
    }
    assert!(!output.contains("Level1: group 1"));
    assert!(!output.contains("Level0: leaf"));
    assert_eq!(output.matches(DEPTH_TRUNCATED_MARKER).count(), 1);

    let marker = output
        .find(DEPTH_TRUNCATED_MARKER)
        .expect("the nesting marker should be present");
    let separator = output
        .find(kind.separator())
        .expect("the chain separator should be present");
    let retained = output
        .find("Level2: group 2")
        .expect("the last permitted node should be present");
    assert!(
        marker < separator && separator < retained,
        "{description}: the marker, separator and retained body must be ordered: {output}"
    );
    assert_retained_order(
        &output,
        &["Level2: group 2", "Level3: group 3", "Level4: group 4"],
        description,
    );
}

#[rstest]
#[case(2, "at the limit")]
#[case(3, "below the limit")]
fn nested_groups_within_the_limit_render_every_member(
    #[case] max_depth: usize,
    #[case] description: &str,
) {
    let output = render_at_depth(&nested_groups(2), max_depth);

    assert_all_names_present(
        &output,
        &NameExpectation {
            description,
            names: &[
                "Level0: leaf",
                "Level1: group 1",
                "Level2: group 2",
                "Sibling1: sibling 1",
                "Sibling2: sibling 2",
            ],
        },
    );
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
    assert_retained_order(
        &output,
        &[
            "Level3: group 3",
            "Sibling3: sibling 3",
            "Level2: group 2",
            "Sibling2: sibling 2",
            "Level1: group 1",
        ],
        "nested groups beyond the limit",
    );

    let first_marker = "+---- [1]   |     ... exception nesting truncated ...";
    let second_marker = "+---- [2]   |     ... exception nesting truncated ...";
    assert_eq!(output.matches(first_marker).count(), 1);
    assert_eq!(output.matches(second_marker).count(), 1);
    let first = output.find(first_marker).expect("first over-depth slot");
    let second = output.find(second_marker).expect("second over-depth slot");
    assert!(
        first < second,
        "the numbered member slots must stay in order: {output}"
    );
}

#[test]
fn the_default_nesting_budget_allows_128_edges() {
    let payload = chain(MAX_EXCEPTION_FORMAT_DEPTH, ChainKind::Cause);

    let output = render_at_depth(&payload, MAX_EXCEPTION_FORMAT_DEPTH);

    assert!(output.contains(&format!(
        "Level{MAX_EXCEPTION_FORMAT_DEPTH}: group {MAX_EXCEPTION_FORMAT_DEPTH}"
    )));
    assert!(output.contains("Level0: leaf"));
    assert!(!output.contains(DEPTH_TRUNCATED_MARKER));
}

#[test]
fn one_edge_beyond_the_default_budget_is_marked() {
    let payload = chain(MAX_EXCEPTION_FORMAT_DEPTH + 1, ChainKind::Cause);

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
