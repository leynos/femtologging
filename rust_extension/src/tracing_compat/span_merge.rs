//! Span-field storage, updates and event merging for the tracing bridge.
//!
//! A span's fields are captured at creation and may be replaced by later
//! `record` calls. They are stored in the span's extensions with a running byte
//! total, and merged into an event's metadata under `span.<depth>` keys. The
//! same capture budget that bounds event fields also bounds these maps, so a
//! span cannot accumulate an unbounded payload and a merge cannot push the
//! event past the documented aggregate limit.

use std::collections::{BTreeMap, VecDeque};

use tracing::{Event, Subscriber};
use tracing_subscriber::layer::Context;
use tracing_subscriber::registry::{LookupSpan, SpanRef};

use super::StoredSpanFields;
use super::bounded_text::truncate_text;
use super::capture_budget::{
    CaptureBudget, CaptureLoss, MAX_KEY_BYTES, MAX_SPAN_DEPTH, ReplacementAdmission,
};

/// Add root-to-leaf span names and stored fields with `span.<depth>` prefixes.
///
/// The event scope iterates from the nearest span outward. Retaining it in a
/// deque lets the bridge keep the root-most [`MAX_SPAN_DEPTH`] spans and drop
/// the nearest ones when an application nests deeper, which keeps `span.0`
/// naming the real root of the retained context. The merge budget is seeded
/// from the event's own fields so span metadata shares the same key-count and
/// byte limits as the record it joins.
pub(super) fn merge_span_context<S>(
    key_values: &mut BTreeMap<String, String>,
    ctx: &Context<'_, S>,
    event: &Event<'_>,
) -> CaptureLoss
where
    S: Subscriber + for<'span> LookupSpan<'span>,
{
    let Some(scope) = ctx.event_scope(event) else {
        return CaptureLoss::default();
    };

    let (spans, omitted_spans) = retain_root_most(scope, MAX_SPAN_DEPTH);
    let mut loss = CaptureLoss {
        omitted_spans,
        ..CaptureLoss::default()
    };

    let seeded_bytes = key_values
        .iter()
        .map(|(key, value)| key.len() + value.len())
        .sum();
    let mut budget = CaptureBudget::seeded(key_values.len(), seeded_bytes);
    for (depth, span) in spans.iter().enumerate() {
        merge_span(&mut budget, key_values, depth, span);
    }
    loss.merge(budget.loss());
    loss
}

/// The budget and map a span field is merged into.
struct MergeTarget<'a> {
    /// Budget tracking the merged record's retained keys and bytes.
    budget: &'a mut CaptureBudget,
    /// Merged record metadata receiving the prefixed span fields.
    key_values: &'a mut BTreeMap<String, String>,
}

impl MergeTarget<'_> {
    /// Admit one `prefix.key` entry into the merged map under the budget.
    ///
    /// The stored value's length is already known, so a short value that fits
    /// its replacement room is admitted in full even when the remaining room is
    /// below the truncation-marker width. Only a candidate that does not fit is
    /// capped and truncated.
    fn insert(&mut self, prefix: &str, key: &str, value: &str) {
        let full_key = format!("{prefix}.{key}");
        let previous_len = self.key_values.get(&full_key).map(String::len);
        let retained =
            match self
                .budget
                .try_reserve_replacement(&full_key, value.len(), previous_len)
            {
                ReplacementAdmission::Fits => value.to_owned(),
                ReplacementAdmission::Capped(cap) => {
                    let bounded = truncate_text(value, cap);
                    if bounded.is_truncated() {
                        self.budget.record_truncated_value();
                    }
                    bounded.into_string()
                }
                ReplacementAdmission::Omitted => return,
            };
        self.budget.admit(&full_key, retained.len(), previous_len);
        self.key_values.insert(full_key, retained);
    }
}

/// Retain the root-most `max_depth` items of a leaf-to-root scope.
///
/// Items arrive from the nearest span outward. Each new item is pushed to the
/// front, so the deque ends up ordered root to leaf; once it exceeds the depth
/// limit the leaf-most item is dropped. The returned count is the number of
/// dropped spans.
fn retain_root_most<T>(scope: impl Iterator<Item = T>, max_depth: usize) -> (VecDeque<T>, u64) {
    let mut retained = VecDeque::with_capacity(max_depth);
    let mut omitted = 0;
    for item in scope {
        retained.push_front(item);
        if retained.len() > max_depth {
            retained.pop_back();
            omitted += 1;
        }
    }
    (retained, omitted)
}

/// Merge one span's name and stored fields under its depth prefix.
fn merge_span<S>(
    budget: &mut CaptureBudget,
    key_values: &mut BTreeMap<String, String>,
    depth: usize,
    span: &SpanRef<'_, S>,
) where
    S: Subscriber + for<'span> LookupSpan<'span>,
{
    let mut target = MergeTarget { budget, key_values };
    let prefix = format!("span.{depth}");
    target.insert(&prefix, "name", span.metadata().name());

    // The read guard must outlive the references it hands out, so it is bound
    // rather than dropped at the end of the `let` statement.
    let extensions = span.extensions();
    let Some(stored) = extensions.get::<StoredSpanFields>() else {
        return;
    };
    for (key, value) in &stored.fields {
        // The prefix may push a stored key past the key cap. Checking the
        // length before building the key avoids the allocation for a field
        // that could never be admitted.
        if prefix.len() + 1 + key.len() > MAX_KEY_BYTES {
            target.budget.record_omitted_field();
            continue;
        }
        target.insert(&prefix, key, value);
    }
}

/// Apply a span update to its stored fields under a seeded budget.
///
/// Candidates were captured under a fresh per-record budget before this runs,
/// so their values are already bounded. The seeded budget decides how much of
/// each candidate the span's accumulated payload can still hold, applies
/// replacement accounting against the currently retained value, and keeps the
/// stored byte total in step.
pub(super) fn apply_span_update(
    stored: &mut StoredSpanFields,
    candidates: BTreeMap<String, String>,
    loss: &mut CaptureLoss,
) {
    let mut budget = CaptureBudget::seeded(stored.fields.len(), stored.total_bytes);
    for (key, value) in candidates {
        let previous_len = stored.fields.get(&key).map(String::len);
        let retained = match budget.try_reserve_replacement(&key, value.len(), previous_len) {
            ReplacementAdmission::Fits => value,
            ReplacementAdmission::Capped(cap) => {
                let bounded = truncate_text(&value, cap);
                if bounded.is_truncated() {
                    budget.record_truncated_value();
                }
                bounded.into_string()
            }
            ReplacementAdmission::Omitted => continue,
        };
        budget.admit(&key, retained.len(), previous_len);
        stored.fields.insert(key, retained);
    }
    stored.total_bytes = budget.total_bytes();
    loss.merge(budget.loss());
}

#[cfg(test)]
mod tests {
    //! Tests for span-field merge admission.

    use std::collections::BTreeMap;

    use proptest::prelude::*;

    use super::{MAX_SPAN_DEPTH, MergeTarget, retain_root_most};
    use crate::tracing_compat::capture_budget::{CaptureBudget, MAX_TOTAL_BYTES};

    #[test]
    fn a_short_stored_value_replaces_a_field_at_the_aggregate_cap() {
        let mut key_values = BTreeMap::new();
        key_values.insert("span.0.a".to_owned(), "x".to_owned());
        // One byte remains after freeing the previous value, enough for the
        // one-byte replacement but not for a truncation marker.
        let mut budget = CaptureBudget::seeded(1, MAX_TOTAL_BYTES - 1);

        {
            let mut target = MergeTarget {
                budget: &mut budget,
                key_values: &mut key_values,
            };
            target.insert("span.0", "a", "y");
        }

        assert_eq!(key_values.get("span.0.a").map(String::as_str), Some("y"));
        assert!(!budget.loss().is_loss());
    }

    proptest! {
        /// The merge keeps exactly the root-most spans from a leaf-to-root scope.
        #[test]
        fn the_root_most_spans_are_retained(depth in 0usize..64) {
            let (retained, omitted) = retain_root_most(0..depth, MAX_SPAN_DEPTH);
            prop_assert_eq!(retained.len(), depth.min(MAX_SPAN_DEPTH));
            prop_assert_eq!(omitted as usize, depth.saturating_sub(MAX_SPAN_DEPTH));
            let expected: Vec<usize> =
                (depth.saturating_sub(MAX_SPAN_DEPTH)..depth).rev().collect();
            prop_assert_eq!(retained.into_iter().collect::<Vec<_>>(), expected);
        }
    }
}
