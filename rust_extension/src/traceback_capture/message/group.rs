//! Bounded rendering of an exception group's member sequence.
//!
//! `repr` on the caller's sequence would call `__repr__` on every member,
//! including the ones the group walker drops, and build the whole text before
//! the byte ceiling could apply. This module represents only the members the
//! walker can retain, with one extra position read to prove that a tail exists.
//! Keeping it beside the message assembly would push that file over the
//! repository's module-size ceiling.

use pyo3::prelude::*;
use pyo3::types::PyIterator;

use crate::traceback_capture::limits::{CaptureLimits, TRUNCATION_SUFFIX};
use crate::traceback_capture::values::{self, BoundedText};

/// A bounded rendering of an exception group's member sequence.
pub(super) struct GroupMembers {
    /// The represented members, inside the per-argument byte ceiling.
    pub(super) text: BoundedText,
    /// Members whose representation raised and was replaced by a placeholder.
    pub(super) failed: u32,
}

/// The member texts read from a group's sequence, before the closing bracket.
#[derive(Default)]
struct MemberScan {
    /// Rendered members, comma-separated, starting with the opening bracket.
    rendered: String,
    /// Members whose representation raised.
    failed: u32,
    /// Members represented so far.
    kept: usize,
    /// Whether a retained member's representation was shortened.
    shortened: bool,
    /// Whether the width ceiling stopped the scan.
    tail: bool,
}

impl MemberScan {
    /// Start a member list.
    fn new() -> Self {
        Self {
            rendered: String::from("["),
            ..Self::default()
        }
    }

    /// Count one failed member read.
    fn record_failure(&mut self) {
        self.failed = self.failed.saturating_add(1);
    }

    /// Render one scanned position.
    fn push(&mut self, item: PyResult<Bound<'_, PyAny>>, limits: &CaptureLimits) {
        if self.kept > 0 {
            self.rendered.push_str(", ");
        }
        match item {
            Ok(item) => self.push_repr(&item, limits),
            Err(_) => {
                self.record_failure();
                self.rendered.push_str("<member unavailable>");
            }
        }
        self.kept += 1;
    }

    /// Render one member's representation, or its failure placeholder.
    fn push_repr(&mut self, item: &Bound<'_, PyAny>, limits: &CaptureLimits) {
        match values::repr_bounded(item, limits.max_arg_bytes) {
            Some(text) if !text.failed => {
                self.shortened |= text.truncated;
                self.rendered.push_str(&text.text);
            }
            _ => {
                self.record_failure();
                self.rendered.push_str("<repr conversion failed>");
            }
        }
    }

    /// Classify the position that decides whether a tail exists.
    ///
    /// Only a successful read proves a tail. An iterator that raises at the
    /// probe position has failed, not shortened the sequence, so the failure is
    /// counted instead of the tail flag being set.
    fn push_probe(&mut self, item: &PyResult<Bound<'_, PyAny>>) {
        match item {
            Ok(_) => self.tail = true,
            Err(_) => self.record_failure(),
        }
    }

    /// Close the member list, marking a dropped tail and the byte ceiling.
    fn finish(mut self, limit: usize) -> BoundedText {
        if self.tail && self.kept > 0 {
            self.rendered.push_str(", ");
        }
        if self.tail {
            self.rendered.push_str(TRUNCATION_SUFFIX);
        }
        self.rendered.push(']');
        let was_shortened = self.tail || self.shortened || self.rendered.len() > limit;
        let bounded = values::clamp(self.rendered, limit);
        BoundedText {
            truncated: bounded.truncated || was_shortened,
            ..bounded
        }
    }
}

/// Render an exception group's member sequence without representing every member.
///
/// `repr` on the caller's sequence would call `__repr__` on every member,
/// including the ones the group walker drops, and build the whole text before
/// the byte ceiling could apply. Only the members the walker can retain are
/// represented, with one extra position read to prove that a tail exists. A
/// member's failing `__repr__` becomes a placeholder and is counted, so the
/// summary never grows past the member and byte ceilings.
pub(super) fn group_members_text(value: &Bound<'_, PyAny>, limits: &CaptureLimits) -> GroupMembers {
    let placeholder = "<exception group members unavailable>";
    let Ok(iterator) = PyIterator::from_object(value) else {
        return GroupMembers {
            text: BoundedText::failure(placeholder, limits.max_arg_bytes),
            // Starting the iteration failed, so report the conversion failure
            // rather than presenting the placeholder as successful capture.
            failed: 1,
        };
    };
    let mut scan = MemberScan::new();
    let probe = limits.max_group_width.saturating_add(1);
    for (index, item) in iterator.take(probe).enumerate() {
        if index == limits.max_group_width {
            scan.push_probe(&item);
            break;
        }
        scan.push(item, limits);
    }
    let failed = scan.failed;
    GroupMembers {
        text: scan.finish(limits.max_arg_bytes),
        failed,
    }
}
