//! The body text of a rendered container.
//!
//! Rendering an entry and deciding how much of it fits are separate concerns:
//! the container module answers what to render, while this child module keeps
//! the accumulated text, its byte boundaries and the reclaiming of complete
//! entries when the truncation marker must fit. A child module can read the
//! parent's private items, so the piece renderer and the marker helpers stay in
//! one place without widening any public surface.

use crate::traceback_capture::limits::TRUNCATION_SUFFIX;

use super::{
    BoundedText, ContainerKind, MAX_CONTAINER_ITEMS, Piece, fits, is_single_tuple, render_piece,
};

/// Presentation of one container: its delimiters and remaining body space.
pub(super) struct ContainerFrame<'a> {
    /// Which built-in container is being rendered.
    pub(super) kind: ContainerKind,
    /// Opening delimiter, already bounded.
    pub(super) open: &'a str,
    /// Closing delimiter, already bounded.
    pub(super) close: &'a str,
    /// Byte ceiling for the complete rendering.
    pub(super) limit: usize,
    /// Container nesting already rendered above this value.
    pub(super) depth: usize,
}

impl ContainerFrame<'_> {
    /// Bytes available to the entries between the delimiters.
    fn body_budget(&self) -> usize {
        self.limit - self.open.len() - self.close.len()
    }
}

/// The body text accumulated while entries are rendered.
struct ContainerBody {
    /// Rendered entries, comma-separated.
    text: String,
    /// Byte offset of the end of each retained entry.
    boundaries: Vec<usize>,
    /// Entries offered by the snapshot.
    offered: usize,
    /// Entries retained so far.
    kept: usize,
    /// Whether any entry, item or byte ceiling cut the rendering.
    shortened: bool,
    /// Whether this call's byte ceiling forced the cut.
    byte_cut: bool,
    /// Whether a nested rendering was cut by the space this body allowed it.
    clipped: bool,
    /// Whether an entry conversion failed.
    failed: bool,
}

impl ContainerBody {
    /// Start an empty body for a snapshot of `offered` entries.
    fn new(offered: usize) -> Self {
        Self {
            text: String::new(),
            boundaries: Vec::with_capacity(offered),
            offered,
            kept: 0,
            shortened: false,
            byte_cut: false,
            clipped: false,
            failed: false,
        }
    }

    /// Bytes a prospective singleton tuple's trailing comma needs.
    ///
    /// The reservation is made before any entry is admitted: the comma is added
    /// after the last entry, so a one-entry tuple whose entry exactly fills the
    /// body would otherwise exceed the ceiling by that byte.
    fn reserved_comma(&self, frame: &ContainerFrame<'_>) -> usize {
        usize::from(is_single_tuple(frame.kind, 1, self.offered))
    }

    /// Render one entry; returns false when the cut stops the loop.
    ///
    /// Every ceiling is checked before the next value is converted, so a piece
    /// whose text could not be kept never runs its `__repr__`.
    fn push(&mut self, index: usize, piece: &Piece<'_>, frame: &ContainerFrame<'_>) -> bool {
        if index == MAX_CONTAINER_ITEMS {
            self.shortened = true;
            return false;
        }
        let budget = frame.body_budget();
        let room = budget.saturating_sub(self.reserved_comma(frame));
        let separator = usize::from(self.kept > 0) * 2;
        if self.text.len() + separator >= room {
            // No room even for a separator and one byte of entry, so rendering
            // the next value could only run user code whose text is discarded.
            self.shortened = true;
            self.byte_cut = true;
            return false;
        }
        let piece_limit = budget
            .saturating_sub(self.text.len())
            .saturating_sub(separator)
            .max(1);
        let piece = match render_piece(piece, piece_limit, frame.depth + 1) {
            Some(piece) => piece,
            None => {
                // The entry is missing from the body, so the text present is a
                // prefix of the container even though no byte ceiling forced
                // the cut. Marking it shortened keeps the marker honest.
                self.failed = true;
                self.shortened = true;
                return false;
            }
        };
        self.shortened |= piece.truncated;
        // A child cut by the piece limit this body computed is a cut by this
        // call's byte allowance, which the aggregate accounting reads.
        self.clipped |= piece.clipped;
        self.failed |= piece.failed;
        if !fits(&mut self.text, &piece.text, room) {
            self.shortened = true;
            self.byte_cut = true;
            return false;
        }
        self.boundaries.push(self.text.len());
        self.kept += 1;
        true
    }

    /// Wrap the body in the frame's delimiters.
    fn finish(mut self, frame: &ContainerFrame<'_>) -> BoundedText {
        let (body, reclaimed) = self.finish_text(frame);
        let mut text = String::with_capacity(body.len() + frame.open.len() + frame.close.len());
        text.push_str(frame.open);
        text.push_str(&body);
        text.push_str(frame.close);
        BoundedText {
            text,
            truncated: self.shortened,
            failed: self.failed,
            // Only a cut by this call's byte allowance counts as clipped; item
            // and depth limits summarise without claiming the byte budget ran
            // out.
            clipped: self.byte_cut || reclaimed || self.clipped,
        }
    }

    /// Build the body text, adding the marker when the rendering was cut.
    ///
    /// Entries are rendered into the space the delimiters leave. When the
    /// result turns out to be shortened, the marker and its separator must also
    /// fit, so entries are removed from the end at their separators until they
    /// do. Returns the body and whether the byte ceiling forced an entry out.
    fn finish_text(&mut self, frame: &ContainerFrame<'_>) -> (String, bool) {
        if !self.shortened {
            self.close_complete(frame);
            return (std::mem::take(&mut self.text), false);
        }
        let reclaimed = self.trim_to_marker(frame.body_budget());
        (std::mem::take(&mut self.text), reclaimed)
    }

    /// Close a complete body, adding the singleton tuple's comma.
    fn close_complete(&mut self, frame: &ContainerFrame<'_>) {
        if is_single_tuple(frame.kind, self.kept, self.offered) {
            // `(1)` is not a tuple; CPython prints `(1,)`.
            self.text.push(',');
        }
    }

    /// Trim entries until the marker fits; return whether one was cut.
    fn trim_to_marker(&mut self, budget: usize) -> bool {
        let mut reclaimed = false;
        while !self.marker_fits(budget) && self.kept > 0 {
            reclaimed = true;
            self.drop_last_entry();
        }
        if !self.marker_fits(budget) {
            // The marker alone does not fit; keep the part of it the ceiling
            // allows rather than overflowing.
            self.clip_marker(budget);
            return true;
        }
        if self.kept > 0 {
            self.text.push_str(", ");
        }
        self.text.push_str(TRUNCATION_SUFFIX);
        reclaimed
    }

    /// Report whether the marker and its separator fit the remaining budget.
    fn marker_fits(&self, budget: usize) -> bool {
        let separator = usize::from(self.kept > 0) * 2;
        self.text.len() + separator + TRUNCATION_SUFFIX.len() <= budget
    }

    /// Keep the part of the marker the ceiling allows.
    fn clip_marker(&mut self, budget: usize) {
        let room = budget.min(TRUNCATION_SUFFIX.len());
        self.text.clear();
        self.text
            .push_str(TRUNCATION_SUFFIX.get(..room).unwrap_or_default());
    }

    /// Remove the last retained entry at its recorded boundary.
    fn drop_last_entry(&mut self) {
        self.kept -= 1;
        // Truncate at the recorded end of the previous entry. Searching for
        // the separator text would find a comma inside an entry's own string.
        match self
            .kept
            .checked_sub(1)
            .and_then(|index| self.boundaries.get(index))
        {
            Some(end) => self.text.truncate(*end),
            None => self.text.clear(),
        }
    }
}

/// Render a snapshotted container inside `frame`.
pub(super) fn render_entries(entries: &[Piece<'_>], frame: &ContainerFrame<'_>) -> BoundedText {
    let mut body = ContainerBody::new(entries.len());
    for (index, piece) in entries.iter().enumerate() {
        if !body.push(index, piece, frame) {
            break;
        }
    }
    body.finish(frame)
}
