//! Compatibility bridge for the Rust `tracing` ecosystem.
//!
//! This module provides [`FemtoTracingLayer`], a
//! `tracing_subscriber::Layer` implementation that converts tracing events
//! into [`crate::FemtoLogRecord`] values and routes them through the existing
//! femtologging logger and handler pipeline. Each event captures Rust scoped
//! context active on the emitting OS thread when the record is created, with
//! explicit event and span metadata taking precedence for duplicate keys.
//! Python task-local context is not transferred to this Rust bridge.
//!
//! Field capture is bounded before the record reaches the logger queue. The
//! budget and its policy live in [`capture_budget`], the UTF-8-safe truncation
//! primitives in [`bounded_text`], and the rate-limited loss diagnostic in
//! [`diagnostics`]. Captured values are truncated or omitted rather than
//! rejecting the event; final logger admission remains the authority on whether
//! the completed record is accepted.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt::Write as _;

use pyo3::prelude::*;
use tracing::{Event, Level, Subscriber, span::Attributes, span::Id, span::Record};
use tracing_subscriber::layer::{Context, Layer};
use tracing_subscriber::registry::LookupSpan;

use crate::http_handler::transport_origin;
use crate::level::FemtoLevel;
use crate::log_record::{FemtoLogRecord, RecordMetadata, RecordOrigin};
use crate::manager;

mod bounded_text;
mod capture_budget;
mod diagnostics;
pub mod python;
mod span_merge;
mod visitor;

#[cfg(test)]
mod tests;

#[cfg(test)]
#[path = "capture_boundary_tests.rs"]
mod capture_boundary_tests;

#[cfg(test)]
#[path = "capture_limits_tests.rs"]
mod capture_limits_tests;

#[cfg(test)]
#[path = "field_count_tests.rs"]
mod field_count_tests;

#[cfg(test)]
#[path = "span_limits_tests.rs"]
mod span_limits_tests;

#[cfg(test)]
#[path = "test_support.rs"]
mod test_support;

#[cfg(test)]
#[path = "origin_tests.rs"]
mod origin_tests;

#[cfg(all(test, not(loom), feature = "python"))]
#[path = "cardinality_tests.rs"]
mod cardinality_tests;

use bounded_text::{BoundedText, BoundedWriter};
use capture_budget::{CaptureLoss, MAX_TRACING_MESSAGE_BYTES};

/// Message used when a tracing event has no `message` field.
const FALLBACK_EVENT_MESSAGE: &str = "tracing event";

/// Span fields captured at creation or update until an event merges them.
///
/// Event merging clones these values into the record, so the extension stays
/// available for later events emitted inside the same span.
#[derive(Debug, Default)]
struct StoredSpanFields {
    /// Latest string representations keyed by tracing field name.
    fields: BTreeMap<String, String>,
    /// UTF-8 bytes retained across `fields` keys and values.
    total_bytes: usize,
}

/// One event's captured payload, taken before the interpreter is attached.
///
/// The transport origin travels with the fields because both are captured at
/// the same point, before any user code can run, and both are consumed only by
/// [`FemtoTracingLayer::dispatch_event`]. Keeping them together leaves that
/// hand-off with one payload instead of two arguments that must stay paired.
struct CapturedEvent {
    /// String representations of the event's fields, keyed by field name.
    fields: visitor::CapturedFields,
    /// Transport marker observed before field capture.
    origin: RecordOrigin,
}

/// Losses from the two capture stages of one event.
///
/// Event field capture and active-span merging are separate captures in the
/// diagnostic count unit, so they are returned separately and each can be
/// reported once.
struct EventCaptureLosses {
    /// Event field capture, including fallback-message truncation.
    fields: CaptureLoss,
    /// Span metadata merged into the event.
    spans: CaptureLoss,
}

/// A `tracing_subscriber::Layer` that forwards tracing events to femtologging.
#[derive(Clone, Copy, Debug, Default)]
pub struct FemtoTracingLayer;

/// Construct a tracing layer that forwards events into femtologging.
#[must_use]
pub const fn layer() -> FemtoTracingLayer {
    FemtoTracingLayer
}

impl FemtoTracingLayer {
    /// Convert tracing's five levels to the corresponding femtologging level.
    const fn map_level(level: Level) -> FemtoLevel {
        match level {
            Level::TRACE => FemtoLevel::Trace,
            Level::DEBUG => FemtoLevel::Debug,
            Level::INFO => FemtoLevel::Info,
            Level::WARN => FemtoLevel::Warn,
            Level::ERROR => FemtoLevel::Error,
        }
    }

    /// Convert Rust's `module::target` spelling to femtologging's dotted name.
    fn normalize_target(target: &str) -> Cow<'_, str> {
        if target.contains("::") {
            Cow::Owned(target.replace("::", "."))
        } else {
            Cow::Borrowed(target)
        }
    }

    /// Identify the bridge's own targets so it does not recursively log itself.
    fn should_ignore_target(target: &str) -> bool {
        let normalized = Self::normalize_target(target);
        normalized == "femtologging" || normalized.starts_with("femtologging.")
    }

    /// Resolve a normalized target, creating a missing valid logger through
    /// `manager::get_logger` and falling back to the root logger on error.
    fn resolve_logger<'a>(
        py: Python<'_>,
        target: &'a str,
    ) -> Option<(Cow<'a, str>, Py<crate::FemtoLogger>)> {
        let normalized = Self::normalize_target(target);
        if let Ok(logger) = manager::get_logger(py, normalized.as_ref()) {
            return Some((normalized, logger));
        }
        manager::get_logger(py, "root")
            .ok()
            .map(|logger| (Cow::Borrowed("root"), logger))
    }

    /// Build record source metadata, then add the event's active span fields.
    ///
    /// Returns the merged loss so the caller can report truncation or omission
    /// once the dispatch path no longer holds span extension guards.
    fn build_record_metadata<S>(
        event: &Event<'_>,
        ctx: &Context<'_, S>,
        key_values: BTreeMap<String, String>,
    ) -> (RecordMetadata, CaptureLoss)
    where
        S: Subscriber + for<'span> LookupSpan<'span>,
    {
        let mut metadata = RecordMetadata {
            module_path: event
                .metadata()
                .module_path()
                .unwrap_or_default()
                .to_owned(),
            filename: event.metadata().file().unwrap_or_default().to_owned(),
            line_number: event.metadata().line().unwrap_or(0),
            key_values,
            ..Default::default()
        };
        let loss = span_merge::merge_span_context(&mut metadata.key_values, ctx, event);
        (metadata, loss)
    }

    /// Resolve an event's logger and queue the captured record.
    ///
    /// A target that cannot be resolved, or a logger that refuses the event by
    /// level, drops the event silently, matching the layer's enablement
    /// decision. `captured.origin` is the transport marker taken before field
    /// capture, so HTTP-worker diagnostics keep their provenance through the
    /// queue. The returned losses also include any capture performed before an
    /// early return, because bounding already happened on the caller's thread.
    fn dispatch_event<S>(
        py: Python<'_>,
        event: &Event<'_>,
        ctx: &Context<'_, S>,
        captured: CapturedEvent,
    ) -> EventCaptureLosses
    where
        S: Subscriber + for<'span> LookupSpan<'span>,
    {
        let mut fields = captured.fields;
        let mut field_loss = fields.loss;
        let no_span_loss = EventCaptureLosses {
            fields: field_loss,
            spans: CaptureLoss::default(),
        };

        let Some((_, logger)) = Self::resolve_logger(py, event.metadata().target()) else {
            return no_span_loss;
        };

        let level = Self::map_level(*event.metadata().level());
        {
            let guarded = logger.borrow(py);
            if guarded.refuse_if_disabled() || !guarded.is_enabled_for(level) {
                return no_span_loss;
            }
        }

        let message = match fields.message.take() {
            Some(message) => message,
            None => {
                let fallback = Self::fallback_message(&fields.key_values);
                if fallback.is_truncated() {
                    field_loss.record_truncated_value();
                }
                fallback.into_string()
            }
        };
        let (metadata, span_loss) = Self::build_record_metadata(event, ctx, fields.key_values);

        let guarded = logger.borrow(py);
        let prebuilt = FemtoLogRecord::with_metadata(guarded.name(), level, &message, metadata)
            .with_origin(captured.origin);
        let _ = guarded.log_prebuilt(prebuilt);
        EventCaptureLosses {
            fields: field_loss,
            spans: span_loss,
        }
    }

    /// Build a stable fallback message from captured fields when no message exists.
    ///
    /// The rendering is written incrementally into a bounded sink so a
    /// message-less event cannot duplicate its whole metadata payload as a
    /// second allocation. The prefix stays readable when the cap is reached.
    fn fallback_message(key_values: &BTreeMap<String, String>) -> BoundedText {
        if key_values.is_empty() {
            return BoundedText::complete(FALLBACK_EVENT_MESSAGE.to_owned());
        }

        let mut writer = BoundedWriter::new(MAX_TRACING_MESSAGE_BYTES);
        let _ = writer.write_str(FALLBACK_EVENT_MESSAGE);
        let _ = writer.write_str(" (");
        for (index, (key, value)) in key_values.iter().enumerate() {
            if index > 0 {
                let _ = writer.write_str(", ");
            }
            let _ = write!(writer, "{key}={value}");
        }
        let _ = writer.write_str(")");
        writer.finish()
    }
}

impl<S> Layer<S> for FemtoTracingLayer
where
    S: Subscriber + for<'span> LookupSpan<'span>,
{
    fn enabled(&self, metadata: &tracing::Metadata<'_>, _ctx: Context<'_, S>) -> bool {
        if Self::should_ignore_target(metadata.target()) {
            return false;
        }

        // Check logger-level filtering to avoid evaluating field expressions for disabled events.
        let level = Self::map_level(*metadata.level());
        Python::attach(|py| {
            let Some((_, logger)) = Self::resolve_logger(py, metadata.target()) else {
                return false;
            };
            logger.borrow(py).is_enabled_for(level)
        })
    }

    fn on_new_span(&self, attrs: &Attributes<'_>, id: &Id, ctx: Context<'_, S>) {
        let Some(span) = ctx.span(id) else {
            return;
        };

        let captured = visitor::capture_attributes(attrs);
        let total_bytes = captured.total_bytes();
        let stored = StoredSpanFields {
            fields: captured.key_values,
            total_bytes,
        };
        span.extensions_mut().insert(stored);
        if captured.loss.is_loss() {
            diagnostics::record_capture_loss();
        }
    }

    fn on_record(&self, id: &Id, values: &Record<'_>, ctx: Context<'_, S>) {
        let Some(span) = ctx.span(id) else {
            return;
        };

        // Capture outside the extensions guard so a hostile `Debug`
        // implementation runs without holding the span's extension lock.
        let captured = visitor::capture_record(values);
        let mut loss = captured.loss;
        {
            let mut extensions = span.extensions_mut();
            if extensions.get_mut::<StoredSpanFields>().is_none() {
                extensions.insert(StoredSpanFields::default());
            }
            // The insert above guarantees a value here; the `else` keeps the
            // logging path panic-free even if that invariant ever changes.
            let Some(stored) = extensions.get_mut::<StoredSpanFields>() else {
                return;
            };
            span_merge::apply_span_update(stored, captured.key_values, &mut loss);
        }
        if loss.is_loss() {
            diagnostics::record_capture_loss();
        }
    }

    /// Process a tracing event and dispatch it to the femtologging handler pipeline.
    ///
    /// # Performance Characteristics
    ///
    /// This method acquires the Python GIL (Global Interpreter Lock) **for every tracing event**
    /// to resolve the logger, check level filtering, and dispatch the record. While
    /// [`visitor::capture_event`], [`Self::resolve_logger`], [`Self::build_record_metadata`],
    /// and [`FemtoLogRecord::with_metadata`] run before or around the GIL boundary, the per-event
    /// GIL acquisition can introduce latency in high-throughput scenarios.
    ///
    /// Field capture is bounded before dispatch: values are formatted through a
    /// byte-capped sink and a field that cannot fit the capture budget is
    /// omitted, so the producer thread never retains an attacker-controlled
    /// payload larger than the documented tracing limits.
    ///
    /// ## Mitigation Strategies
    ///
    /// For applications emitting thousands of tracing events per second, consider these approaches
    /// to reduce per-event GIL overhead:
    ///
    /// - **Buffering in Rust**: Collect event data (target, level, message, fields) in a
    ///   lock-free queue or bounded channel on the Rust side, then flush to Python periodically
    ///   or in a dedicated worker thread. This amortizes GIL acquisition across batches of events.
    ///
    /// - **Lock-Free Queues**: Use structures like `crossbeam::queue::ArrayQueue` or
    ///   `crossbeam::channel` with a background thread that calls `Python::attach` once per batch,
    ///   decoupling event capture from Python dispatch.
    ///
    /// - **Async Dispatch**: Enqueue serialized event payloads and flush them asynchronously,
    ///   allowing the hot path to return immediately after pushing to the queue.
    ///
    /// ## Trade-Offs
    ///
    /// Buffering introduces memory overhead and may delay event visibility in logs. For most
    /// applications, the per-event GIL acquisition is acceptable. Profile your workload to
    /// determine if batching is necessary.
    fn on_event(&self, event: &Event<'_>, ctx: Context<'_, S>) {
        if Self::should_ignore_target(event.metadata().target()) {
            return;
        }

        // Capture the transport marker before field capture and logger
        // resolution, then suspend it so user code reached during dispatch
        // emits ordinary records rather than inheriting the transport marker.
        let origin = transport_origin::capture_record_origin();
        let _suspended = transport_origin::suspend_http_transport();

        let captured = CapturedEvent {
            fields: visitor::capture_event(event),
            origin,
        };
        let losses = Python::attach(|py| Self::dispatch_event(py, event, &ctx, captured));
        if losses.fields.is_loss() {
            diagnostics::record_capture_loss();
        }
        if losses.spans.is_loss() {
            diagnostics::record_capture_loss();
        }
    }
}
