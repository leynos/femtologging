//! Unit tests for bounded exception-group traversal.
//!
//! Exception groups have their own ceilings — width, depth and member identity
//! — so they are exercised apart from the per-field limits in
//! [`super::traceback_capture_limits_tests`]. Each case checks both halves of
//! the contract: the retained members are the prefix the ceiling allows, and
//! the marker reports the members that were left out.

use pyo3::prelude::*;
use rstest::rstest;

use crate::exception_schema::ExceptionPayload;
use crate::test_utils::capture_limit_helpers::{capture_raised, marker, tiny_limits};

#[rstest]
fn group_width_and_depth_are_enforced() {
    Python::attach(|py| {
        let payload = capture_raised(
            py,
            c"
members = [ValueError(str(index)) for index in range(6)]
raise ExceptionGroup('wide', members)
",
            &tiny_limits(),
        );

        assert_eq!(payload.exceptions.len(), 2);
        // The retained members are the *first* two, in order. A length check
        // alone would also pass if capture kept the last two instead.
        let messages: Vec<&str> = payload
            .exceptions
            .iter()
            .map(|member| member.message.as_str())
            .collect();
        assert_eq!(messages, vec!["0", "1"]);
        assert_eq!(marker(&payload).exceptions_omitted, 4);
        assert!(marker(&payload).members_truncated);
    });
}

/// Assert that a malformed group lost one member and reported the failure.
fn assert_malformed_member(payload: &ExceptionPayload) {
    let marker = marker(payload);
    assert_eq!(marker.exceptions_omitted, 1);
    assert_eq!(marker.failed_elements, 1);
    assert!(marker.members_truncated);
}

#[rstest]
fn failed_exception_group_children_are_reported() {
    Python::attach(|py| {
        let payload = capture_raised(
            py,
            c"
class BrokenGroup(ExceptionGroup):
    @property
    def exceptions(self):
        raise RuntimeError('children unavailable')

raise BrokenGroup('broken', [ValueError('child')])
",
            &tiny_limits(),
        );

        assert!(payload.exceptions.is_empty());
        assert_malformed_member(&payload);
        assert!(
            marker(&payload).exceptions_omitted_is_lower_bound,
            "an unreadable child collection is a lower bound, not a measured count"
        );
    });
}

#[rstest]
fn non_exception_group_children_are_skipped_and_reported() {
    Python::attach(|py| {
        let payload = capture_raised(
            py,
            c"
class MalformedGroup(ExceptionGroup):
    @property
    def exceptions(self):
        return [ValueError('retained'), object()]

raise MalformedGroup('malformed', [ValueError('constructor child')])
",
            &tiny_limits(),
        );

        assert_eq!(payload.exceptions.len(), 1);
        assert_eq!(payload.exceptions[0].type_name, "ValueError");
        assert_malformed_member(&payload);
    });
}

#[rstest]
fn nested_groups_stop_at_the_depth_ceiling() {
    Python::attach(|py| {
        // Three levels of nesting against a ceiling of two. The root is at depth
        // zero, so the middle group is visited at depth one and the innermost at
        // depth two — where the check fires and its children are reported as
        // omitted instead of being descended into.
        let payload = capture_raised(
            py,
            c"
innermost = ExceptionGroup('innermost', [ValueError('leaf')])
middle = ExceptionGroup('middle', [innermost])
raise ExceptionGroup('outer', [middle])
",
            &tiny_limits(),
        );

        assert_eq!(payload.exceptions.len(), 1);
        let middle = &payload.exceptions[0];
        assert_eq!(middle.type_name, "ExceptionGroup");
        assert_eq!(middle.exceptions.len(), 1);

        let innermost = &middle.exceptions[0];
        assert_eq!(innermost.type_name, "ExceptionGroup");
        assert!(
            innermost.exceptions.is_empty(),
            "the depth ceiling should stop the descent"
        );
        assert_eq!(marker(innermost).exceptions_omitted, 1);
        assert!(marker(innermost).members_truncated);
        assert!(marker(&payload).budget_exhausted);
    });
}

#[rstest]
fn a_group_whose_exceptions_property_returns_none_is_reported() {
    Python::attach(|py| {
        let payload = capture_raised(
            py,
            c"
class Sneaky(ExceptionGroup):
    @property
    def exceptions(self):
        return None

raise Sneaky('g', [ValueError('child')])
",
            &tiny_limits(),
        );

        let marker = marker(&payload);
        assert!(
            payload.exceptions.is_empty(),
            "an unreadable child collection yields no members"
        );
        assert_eq!(
            marker.failed_elements, 1,
            "the invalid child collection must be reported as a failed read"
        );
        assert_eq!(
            marker.exceptions_omitted, 1,
            "the native group's children must not disappear unmarked"
        );
    });
}

#[rstest]
fn a_retained_member_cut_marks_the_group_as_shortened() {
    Python::attach(|py| {
        // One member, no width or depth omission, so the only possible source
        // of the group marker is the member's own truncation.
        let payload = capture_raised(
            py,
            c"raise ExceptionGroup('g', [ValueError('x' * 100)])",
            &tiny_limits(),
        );

        assert_eq!(payload.exceptions.len(), 1);
        assert!(
            marker(&payload.exceptions[0]).message_truncated,
            "the member must be truncated for this case to prove the propagation"
        );
        let marker = marker(&payload);
        assert_eq!(
            marker.exceptions_omitted, 0,
            "no member was dropped, so nothing is omitted"
        );
        assert!(
            marker.members_truncated,
            "a group holding a shortened member is itself shortened"
        );
    });
}

#[rstest]
fn a_group_child_already_on_the_active_path_is_omitted() {
    Python::attach(|py| {
        // A group that lists itself would be rejected by the native
        // constructor, so a property supplies the self-reference instead. The
        // identity check must drop it rather than recurse until the stack runs
        // out.
        let payload = capture_raised(
            py,
            c"
class SelfGroup(ExceptionGroup):
    @property
    def exceptions(self):
        return [self]

raise SelfGroup('loop', [ValueError('child')])
",
            &tiny_limits(),
        );

        assert!(payload.exceptions.is_empty());
        let marker = marker(&payload);
        assert_eq!(marker.exceptions_omitted, 1);
        assert!(marker.members_truncated);
        assert!(
            !marker.budget_exhausted,
            "a cycle is not a spent allowance, so it must not report exhaustion"
        );
    });
}

#[rstest]
fn a_group_child_beyond_the_node_allowance_is_omitted() {
    Python::attach(|py| {
        // Two nodes in total: the root and one member. The remaining members
        // cannot be visited, and the spent allowance must be reported.
        let limits = crate::traceback_capture::CaptureLimits {
            max_nodes: 2,
            ..crate::traceback_capture::CaptureLimits::default()
        };
        let payload = capture_raised(
            py,
            c"
members = [ValueError(str(index)) for index in range(3)]
raise ExceptionGroup('nodes', members)
",
            &limits,
        );

        assert_eq!(payload.exceptions.len(), 1);
        assert_eq!(payload.exceptions[0].message, "0");
        let marker = marker(&payload);
        assert_eq!(marker.exceptions_omitted, 2);
        assert!(marker.members_truncated);
        assert!(marker.budget_exhausted);
    });
}

#[rstest]
fn a_group_child_iterator_failure_is_reported() {
    Python::attach(|py| {
        // The property returns a list subclass whose iterator raises after the
        // first member. The retained prefix survives and the failure is
        // reported without claiming a width omission.
        let payload = capture_raised(
            py,
            c"
class FailingChildren(list):
    def __iter__(self):
        def generate():
            yield ValueError('first')
            raise RuntimeError('iterator failed')
        return generate()

class BrokenGroup(ExceptionGroup):
    @property
    def exceptions(self):
        return FailingChildren([ValueError('first')])

raise BrokenGroup('broken', [ValueError('first')])
",
            &tiny_limits(),
        );

        assert_eq!(payload.exceptions.len(), 1);
        assert_eq!(payload.exceptions[0].message, "first");
        let marker = marker(&payload);
        assert_eq!(
            marker.exceptions_omitted, 0,
            "a failed read is not an omission caused by the width ceiling"
        );
        assert_eq!(marker.failed_elements, 1);
        assert!(marker.members_truncated);
    });
}

#[rstest]
fn a_failed_depth_stop_scan_marks_the_group_as_shortened() {
    Python::attach(|py| {
        // With no group depth left, the children are only counted. A count
        // that cannot even be taken is a loss the group must report, exactly as
        // the normal member path does.
        let limits = crate::traceback_capture::CaptureLimits {
            max_group_depth: 0,
            ..crate::traceback_capture::CaptureLimits::default()
        };
        let payload = capture_raised(
            py,
            c"
class Unreadable(ExceptionGroup):
    @property
    def exceptions(self):
        return 42

raise Unreadable('g', [ValueError('child')])
",
            &limits,
        );

        assert!(payload.exceptions.is_empty());
        let marker = marker(&payload);
        assert_eq!(marker.failed_elements, 1);
        assert_eq!(marker.exceptions_omitted, 0);
        assert!(
            marker.members_truncated,
            "an unreadable child collection shortens the group"
        );
        assert!(!marker.budget_exhausted);
    });
}

#[rstest]
fn unknown_length_group_children_report_a_lower_bound() {
    Python::attach(|py| {
        // A generator exposes no length, so the scan can prove that a tail
        // exists but not how long it is. The marker must say the count is a
        // minimum rather than an exact remainder.
        let limits = crate::traceback_capture::CaptureLimits {
            max_group_width: 2,
            ..crate::traceback_capture::CaptureLimits::default()
        };
        let payload = capture_raised(
            py,
            c"
class ManyChildren(ExceptionGroup):
    @property
    def exceptions(self):
        return iter([ValueError(str(i)) for i in range(5)])

raise ManyChildren('many', [ValueError('child')])
",
            &limits,
        );

        assert_eq!(payload.exceptions.len(), 2);
        let marker = marker(&payload);
        assert_eq!(marker.exceptions_omitted, 1);
        assert!(
            marker.exceptions_omitted_is_lower_bound,
            "an unmeasured tail is a lower bound, not a remainder"
        );
        assert!(marker.members_truncated);
    });
}

#[rstest]
fn an_unknown_length_scan_failure_reports_a_lower_bound() {
    Python::attach(|py| {
        // Width two: the first child is malformed, the second is retained, and
        // the iterator then raises while an unmeasured tail may remain. The
        // failure is not normal exhaustion, so the count cannot be exact.
        let limits = crate::traceback_capture::CaptureLimits {
            max_group_width: 2,
            ..crate::traceback_capture::CaptureLimits::default()
        };
        let payload = capture_raised(
            py,
            c"
class FailingChildren:
    def __init__(self):
        self.step = 0

    def __iter__(self):
        return self

    def __next__(self):
        self.step += 1
        if self.step == 1:
            return object()
        if self.step == 2:
            return ValueError('retained')
        raise RuntimeError('iterator failed')

class BrokenGroup(ExceptionGroup):
    @property
    def exceptions(self):
        return FailingChildren()

raise BrokenGroup('broken', [ValueError('child')])
",
            &limits,
        );

        assert_eq!(payload.exceptions.len(), 1);
        let marker = marker(&payload);
        assert_eq!(marker.exceptions_omitted, 1);
        // Two failures are reported: the malformed member, and the iterator
        // that raised after it. Neither is an omission by the width ceiling.
        assert_eq!(marker.failed_elements, 2);
        assert!(
            marker.exceptions_omitted_is_lower_bound,
            "a failed scan has not measured the tail"
        );
    });
}
