//! Checked byte budgets for bounded message materialization.
//!
//! Two independent [`ByteBudget`] instances guard the Python message boundary:
//! one admits the interpolation template, the other accumulates the output.
//! Both use the fixed 64 KiB logical text limit the message design specifies,
//! and both are expressed in the accounting domain of the [`bytebudget`]
//! crate, whose `ByteCount` exposes checked add/subtract only. That keeps the
//! overflow and over-release rules in one reviewed place rather than in
//! ad-hoc counters spread across the boundary.
//!
//! This module has no Python dependency. A native build compiles and tests it,
//! so the accounting behaviour is exercised by the same source the Python
//! lanes use; tests do not reimplement the arithmetic and call it evidence.
//!
//! The accumulator models the output contract directly: it retains UTF-8 text
//! whose emitted byte length always equals the bytes charged to its budget.
//! A rejected reservation leaves the charge unchanged. Once the text overflows,
//! the accumulator trims the retained text to the longest scalar-aligned
//! prefix that still fits alongside a three-byte `...` marker, releases the
//! trimmed bytes, and charges the marker.

use bytebudget::{ByteBudget, ByteCount};

/// The fixed logical text limit shared by the template and output budgets.
///
/// The message design fixes this at 64 KiB. It is a logical limit on retained
/// UTF-8 text, not an estimate of allocator capacity or process memory.
pub(crate) const MESSAGE_BYTE_LIMIT: u64 = 65_536;

/// The ASCII marker appended to a truncated result.
pub(crate) const TRUNCATION_MARKER: &str = "...";

/// The three-byte charge the marker consumes inside the output budget.
pub(crate) const TRUNCATION_SUFFIX_BYTES: u64 = 3;

/// The fixed sentinel emitted when message conversion fails.
///
/// Ordinary `Exception` failures produce this text instead of the intended
/// message. It contains no formatter output or exception detail, so a hostile
/// object cannot turn a failed conversion into an unbounded diagnostic.
pub(crate) const FORMAT_FAILURE_SENTINEL: &str = "<message formatting failed>";

/// The maximum number of positional arguments a single call may carry.
///
/// Exceeding it yields the failure sentinel without visiting any argument, so
/// a call cannot force the boundary to walk an arbitrarily long tuple. This is
/// a count limit, not a byte quantity, and is deliberately separate from the
/// byte budgets.
pub(crate) const MAX_ARGUMENTS: usize = 32;

/// How a materialized message was produced.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Disposition {
    /// The message was produced in full, with no clipping.
    Complete,
    /// The message was produced in part and ends with the truncation marker.
    Truncated,
}

/// Why a byte reservation or release was refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum AccountingError {
    /// A reservation could not fit in the remaining capacity.
    CapacityExceeded,
    /// A release exceeded the bytes currently charged.
    OverRelease,
    /// Checked byte arithmetic could not represent the operation.
    ArithmeticOverflow,
}

/// The template-admission budget.
///
/// A converted template is charged in full before any interpolation runs. A
/// template that does not fit fails the call rather than being clipped, because
/// clipping a template could silently change its syntax.
#[derive(Debug)]
pub(crate) struct TemplateBudget {
    /// The underlying checked budget.
    budget: ByteBudget,
}

impl TemplateBudget {
    /// Create an empty template budget with the standard limit.
    pub(crate) fn new() -> Self {
        Self::with_limit(MESSAGE_BYTE_LIMIT)
    }

    /// Create an empty template budget with an explicit limit.
    ///
    /// Tests use this to exercise boundaries without allocating 64 KiB, but
    /// production always takes [`Self::new`]. The constructor is not test-only
    /// because the accumulator's behaviour is specified in terms of an
    /// arbitrary limit.
    pub(crate) fn with_limit(limit: u64) -> Self {
        Self {
            budget: ByteBudget::new(ByteCount::new(limit)),
        }
    }

    /// Charge the full template, failing when it exceeds the limit.
    ///
    /// A rejected admission leaves the charge unchanged.
    pub(crate) fn admit(&mut self, bytes: u64) -> Result<(), AccountingError> {
        self.budget
            .try_reserve(ByteCount::new(bytes))
            .map_err(|_| AccountingError::CapacityExceeded)
    }

    /// Return whether a template of `bytes` bytes would be admitted.
    #[cfg(test)]
    pub(crate) fn admits(&self, bytes: u64) -> bool {
        self.budget.can_reserve(ByteCount::new(bytes))
    }

    /// Return the bytes currently charged.
    #[cfg(test)]
    pub(crate) fn charged(&self) -> u64 {
        self.budget.used().get()
    }

    /// Release previously charged bytes.
    ///
    /// Production never releases a template charge, so this exists to exercise
    /// the budget's transactional release contract — in particular that an
    /// over-release is refused and leaves the charge unchanged.
    #[cfg(test)]
    pub(crate) fn release(&mut self, bytes: u64) -> Result<(), AccountingError> {
        self.budget
            .release(ByteCount::new(bytes))
            .map_err(|_| AccountingError::OverRelease)
    }
}

/// An accumulator for a bounded UTF-8 output.
///
/// The accumulator owns both the retained text and its charge, so the two can
/// never disagree: every append is preceded by a reservation for exactly the
/// bytes it adds, and trimming releases exactly the bytes it removes. The
/// `truncated` flag records that overflow was observed, which the caller
/// reports as a truncation even when the retained prefix is empty.
#[derive(Debug)]
pub(crate) struct OutputAccumulator {
    /// The retained UTF-8 prefix.
    text: String,
    /// The budget the retained bytes are charged against.
    budget: ByteBudget,
    /// Whether an append overflowed and the text now ends with the marker.
    truncated: bool,
}

impl OutputAccumulator {
    /// Create an empty accumulator with the standard limit.
    pub(crate) fn new() -> Self {
        Self::with_limit(MESSAGE_BYTE_LIMIT)
    }

    /// Create an empty accumulator with an explicit limit.
    pub(crate) fn with_limit(limit: u64) -> Self {
        Self {
            text: String::new(),
            budget: ByteBudget::new(ByteCount::new(limit)),
            truncated: false,
        }
    }

    /// Return the retained text.
    #[cfg(test)]
    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    /// Return the retained text, consuming the accumulator.
    pub(crate) fn into_text(self) -> String {
        self.text
    }

    /// Return the bytes currently charged.
    #[cfg(test)]
    pub(crate) fn charged(&self) -> u64 {
        self.budget.used().get()
    }

    /// Return whether the retained text ends with the truncation marker.
    pub(crate) fn is_truncated(&self) -> bool {
        self.truncated
    }

    /// Return the disposition implied by the accumulator's state.
    pub(crate) fn disposition(&self) -> Disposition {
        if self.truncated {
            Disposition::Truncated
        } else {
            Disposition::Complete
        }
    }

    /// Append a complete UTF-8 scalar, clipping or truncating as required.
    ///
    /// A scalar that fits is retained exactly. A scalar that overflows trims
    /// the retained text to fit alongside the marker, charges the marker, and
    /// ignores any later append. The first overflowing scalar establishes
    /// truncation; subsequent scalars are discarded, which keeps the result
    /// independent of how the caller chunks its input.
    ///
    /// Returns [`AccountingError::ArithmeticOverflow`] when the scalar's byte
    /// length cannot be represented, which takes the fixed failure policy in
    /// the caller.
    pub(crate) fn push_scalar(&mut self, scalar: char) -> Result<(), AccountingError> {
        if self.truncated {
            return Ok(());
        }
        let mut buffer = [0_u8; 4];
        let encoded = scalar.encode_utf8(&mut buffer);
        self.push_chunk(encoded)
    }

    /// Append a chunk of already valid UTF-8 text.
    ///
    /// The chunk must be on a scalar boundary. A chunk that fits is charged and
    /// appended whole. A chunk that does not fit establishes truncation: the
    /// retained text plus the chunk is trimmed to the longest scalar-aligned
    /// prefix that fits alongside the marker, any removed retained bytes are
    /// released, and the marker is charged and appended.
    pub(crate) fn push_chunk(&mut self, chunk: &str) -> Result<(), AccountingError> {
        if self.truncated {
            return Ok(());
        }
        let chunk_bytes = byte_len(chunk)?;
        if self.budget.can_reserve(ByteCount::new(chunk_bytes)) {
            self.reserve_and_append(chunk_bytes, chunk)?;
            return Ok(());
        }
        self.truncate_with_marker(chunk)?;
        Ok(())
    }

    /// Trim to fit alongside the marker, then charge and append the marker.
    ///
    /// The content capacity is the limit less the marker's three bytes. The
    /// retained text followed by `chunk` is the desired content, and the
    /// result must be a *prefix* of it. Two cases decide what `chunk` can
    /// contribute:
    ///
    /// - If the retained text already fills the content capacity, every byte
    ///   released by trimming comes from the desired content *before* the
    ///   chunk, so no part of the chunk may be kept. Appending any of it would
    ///   skip the released bytes and produce text that is not a prefix.
    /// - Otherwise the retained text is kept whole and the chunk contributes
    ///   the longest scalar-aligned prefix that still fits.
    fn truncate_with_marker(&mut self, chunk: &str) -> Result<(), AccountingError> {
        let content_capacity = self
            .budget
            .limit()
            .get()
            .checked_sub(TRUNCATION_SUFFIX_BYTES)
            .ok_or(AccountingError::CapacityExceeded)?;
        let charged = self.budget.used().get();
        let retained_fits = charged <= content_capacity;
        if retained_fits {
            let remaining = content_capacity - charged;
            let wanted = remaining.min(byte_len(chunk)?);
            let cut = scalar_boundary_at_or_before(chunk, to_usize(wanted)?);
            if cut > 0 {
                // `cut` comes from a scalar-boundary walk, so `get` always
                // yields a prefix; the guard keeps the panic-free lint happy
                // without an unchecked slice.
                let prefix = chunk
                    .get(..cut)
                    .ok_or(AccountingError::ArithmeticOverflow)?
                    .to_owned();
                let prefix_bytes = byte_len(&prefix)?;
                self.reserve_and_append(prefix_bytes, &prefix)?;
            }
        } else {
            let kept = scalar_boundary_at_or_before(&self.text, to_usize(content_capacity)?);
            let kept_text = self
                .text
                .get(..kept)
                .ok_or(AccountingError::ArithmeticOverflow)?;
            let removed = charged - byte_len(kept_text)?;
            self.budget
                .release(ByteCount::new(removed))
                .map_err(|_| AccountingError::OverRelease)?;
            self.text.truncate(kept);
        }
        self.budget
            .try_reserve(ByteCount::new(TRUNCATION_SUFFIX_BYTES))
            .map_err(|_| AccountingError::CapacityExceeded)?;
        self.text.push_str(TRUNCATION_MARKER);
        self.truncated = true;
        Ok(())
    }

    /// Charge `bytes` and append `chunk`, preserving the charge/text invariant.
    fn reserve_and_append(&mut self, bytes: u64, chunk: &str) -> Result<(), AccountingError> {
        self.budget
            .try_reserve(ByteCount::new(bytes))
            .map_err(|_| AccountingError::CapacityExceeded)?;
        self.text.push_str(chunk);
        Ok(())
    }
}

/// Return the byte length of `text` in the accounting domain.
fn byte_len(text: &str) -> Result<u64, AccountingError> {
    u64::try_from(text.len()).map_err(|_| AccountingError::ArithmeticOverflow)
}

/// Convert a byte count to a host index, failing when it does not fit.
fn to_usize(bytes: u64) -> Result<usize, AccountingError> {
    usize::try_from(bytes).map_err(|_| AccountingError::ArithmeticOverflow)
}

/// Return the largest scalar boundary of `text` at or before `index`.
///
/// `text` is valid UTF-8, so walking backwards over continuation bytes finds a
/// boundary within three steps.
fn scalar_boundary_at_or_before(text: &str, index: usize) -> usize {
    let mut boundary = index.min(text.len());
    while boundary > 0 && !text.is_char_boundary(boundary) {
        boundary -= 1;
    }
    boundary
}
