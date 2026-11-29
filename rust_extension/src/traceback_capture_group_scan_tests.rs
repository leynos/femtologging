//! Unit tests for failure paths in bounded exception-group scanning.
//!
//! A scan that cannot start or that raises mid-way has not measured what
//! remains, so its omission count is a minimum. These cases live apart from the
//! main group tests to keep both modules inside the repository's line ceiling.

use pyo3::prelude::*;
use rstest::rstest;

use crate::test_utils::capture_limit_helpers::{capture_raised, marker};
use crate::traceback_capture::CaptureLimits;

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
class BrokenGroup(ExceptionGroup):
    @property
    def exceptions(self):
        def children():
            yield object()
            yield ValueError('retained')
            raise RuntimeError('iterator failed')
        return children()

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

#[rstest]
fn a_non_iterable_group_children_attribute_is_a_lower_bound() {
    Python::attach(|py| {
        // The property returns something the scan cannot iterate at all, so no
        // count derived from it is exact.
        let payload = capture_raised(
            py,
            c"
class Unreadable(ExceptionGroup):
    @property
    def exceptions(self):
        return 42

raise Unreadable('g', [ValueError('child')])
",
            &CaptureLimits::default(),
        );

        assert!(payload.exceptions.is_empty());
        let marker = marker(&payload);
        assert_eq!(marker.exceptions_omitted, 1);
        assert_eq!(marker.failed_elements, 1);
        assert!(
            marker.exceptions_omitted_is_lower_bound,
            "a collection that never scanned cannot give an exact count"
        );
    });
}

#[rstest]
fn a_failed_scan_after_the_width_limit_reports_an_omitted_member() {
    Python::attach(|py| {
        // Two members are retained and the generator then raises while an
        // unmeasured tail may remain. The text formatter only prints the group
        // tail for a positive count, so the failure must contribute one.
        let limits = CaptureLimits {
            max_group_width: 2,
            ..CaptureLimits::default()
        };
        let payload = capture_raised(
            py,
            c"
class BrokenGroup(ExceptionGroup):
    @property
    def exceptions(self):
        def children():
            yield ValueError('first')
            yield ValueError('second')
            raise RuntimeError('iterator failed')
        return children()

raise BrokenGroup('broken', [ValueError('child')])
",
            &limits,
        );

        assert_eq!(payload.exceptions.len(), 2);
        let marker = marker(&payload);
        assert_eq!(marker.exceptions_omitted, 1);
        assert!(marker.exceptions_omitted_is_lower_bound);
        assert!(marker.members_truncated);
    });
}
