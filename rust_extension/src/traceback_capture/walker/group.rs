//! Bounded retention of an exception group's children.
//!
//! A group is the only node whose payload has children of its own, so its
//! width, depth and node allowances are checked here rather than in the shared
//! traversal. Splitting the module keeps the walker under the repository's
//! file-size ceiling while leaving `Walker`'s state and `visit` in one place:
//! a child module can read the parent's private fields and call its private
//! methods, so no state is duplicated.

use pyo3::prelude::*;

use crate::exception_schema::{ExceptionPayload, PayloadTruncation};
use crate::traceback_capture::attrs::{as_u32, bounded_sequence, identity, traceback_attribute};
use crate::traceback_capture::recursion::Recursion;
use crate::traceback_capture::types::{is_exception, is_exception_group};

use super::{TracebackSource, Walker};

impl Walker<'_> {
    /// Collect an exception group's children within the width and depth limits.
    pub(super) fn retain_group(
        &mut self,
        exception: &Bound<'_, PyAny>,
        at: Recursion,
        marker: &mut PayloadTruncation,
    ) -> Vec<ExceptionPayload> {
        let Some(children) = self.group_children(exception, marker) else {
            return Vec::new();
        };
        if at.group_depth >= self.limits.max_group_depth {
            self.record_depth_stop(&children, marker);
            return Vec::new();
        }
        self.retain_group_members(&children, at, marker)
    }

    /// Read a group's child sequence, reporting why it is unavailable.
    ///
    /// A group that cannot expose its children must not read as a group with
    /// none, so the failed read, the omitted members and the shortened group
    /// are all recorded here.
    fn group_children<'py>(
        &self,
        exception: &Bound<'py, PyAny>,
        marker: &mut PayloadTruncation,
    ) -> Option<Bound<'py, PyAny>> {
        if !is_exception_group(self.py, exception) {
            return None;
        }
        match exception.getattr("exceptions") {
            Ok(children) if !children.is_none() => Some(children),
            Ok(_) | Err(_) => {
                marker.failed_elements = marker.failed_elements.saturating_add(1);
                // The children could not be read, so the group is known to have
                // lost members without having measured how many.
                marker.exceptions_omitted = 1;
                marker.exceptions_omitted_is_lower_bound = true;
                marker.members_truncated = true;
                None
            }
        }
    }

    /// Record the members a depth ceiling stopped before descending into.
    ///
    /// The children are counted but never captured, so only their number and
    /// whether the count was exact survive.
    fn record_depth_stop(&mut self, children: &Bound<'_, PyAny>, marker: &mut PayloadTruncation) {
        let bounded = bounded_sequence(children, 0);
        record_scan_failure(bounded.failed, marker);
        marker.exceptions_omitted = as_u32(bounded.omitted);
        marker.exceptions_omitted_is_lower_bound |= bounded.is_lower_bound;
        marker.members_truncated = bounded.omitted > 0 || bounded.failed;
        self.exhausted |= bounded.omitted > 0;
    }

    /// Retain the group's children that fit the width and node allowances.
    fn retain_group_members(
        &mut self,
        children: &Bound<'_, PyAny>,
        at: Recursion,
        marker: &mut PayloadTruncation,
    ) -> Vec<ExceptionPayload> {
        let bounded = bounded_sequence(children, self.limits.max_group_width);
        record_scan_failure(bounded.failed, marker);
        marker.exceptions_omitted_is_lower_bound |= bounded.is_lower_bound;
        let mut retained = Vec::with_capacity(bounded.items.len());
        let mut tally = MemberTally {
            omitted: bounded.omitted,
            member_cut: false,
        };
        for child in &bounded.items {
            match self.retain_member(child, at, marker) {
                MemberOutcome::Retained(payload) => {
                    tally.member_cut |= payload.truncation.is_some();
                    retained.push(*payload);
                }
                MemberOutcome::NotAnException | MemberOutcome::Dropped => {
                    tally.omitted = tally.omitted.saturating_add(1);
                }
            }
        }
        // A group counts as shortened when a member was cut or when a member was
        // dropped outright. `members_truncated` is the only such signal at the
        // group level: each member reports its own omissions on itself, and a
        // dropped member has no payload left to report them.
        marker.exceptions_omitted = as_u32(tally.omitted);
        marker.members_truncated |= tally.member_cut || tally.omitted > 0 || bounded.failed;
        retained
    }

    /// Capture one group member, or report why it was dropped.
    ///
    /// A member is dropped when it is not an exception, when it is already on
    /// the active path, or when the node allowance is spent. Only the last of
    /// those can mark the capture exhausted; a cycle is not a spent allowance.
    fn retain_member(
        &mut self,
        child: &Bound<'_, PyAny>,
        at: Recursion,
        marker: &mut PayloadTruncation,
    ) -> MemberOutcome {
        if !is_exception(self.py, child) {
            marker.failed_elements = marker.failed_elements.saturating_add(1);
            return MemberOutcome::NotAnException;
        }
        if self.active.contains(&identity(child)) || !self.budget.charge_node() {
            self.exhausted |= self.budget.is_exhausted();
            return MemberOutcome::Dropped;
        }
        let (traceback, read_failed) = traceback_attribute(child);
        let source = TracebackSource::new(traceback.as_ref(), read_failed);
        MemberOutcome::Retained(Box::new(self.visit(child, source, at.through_group())))
    }
}

/// What happened to one attempted group member.
enum MemberOutcome {
    /// The member was captured.
    ///
    /// The payload is boxed so the enum stays pointer-sized: a payload is much
    /// larger than the two drop reasons, and every member would otherwise make
    /// the outcome as large as itself.
    Retained(Box<ExceptionPayload>),
    /// The member was not an exception, so its failed read is already recorded.
    NotAnException,
    /// The member was already active or the node allowance was spent.
    Dropped,
}

/// What happened to a group's members while they were retained.
struct MemberTally {
    /// Members the width ceiling, a cycle, the node allowance or a failed
    /// conversion dropped.
    omitted: usize,
    /// Whether a retained member carried its own truncation marker.
    member_cut: bool,
}

/// Add one to the failure count when a child scan itself failed.
fn record_scan_failure(failed: bool, marker: &mut PayloadTruncation) {
    if failed {
        marker.failed_elements = marker.failed_elements.saturating_add(1);
    }
}
