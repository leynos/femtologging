//! The stream handler's one dropped-record warning.
//!
//! Every refusal path and every explicit report speaks through
//! [`warn_dropped`], so the wording lives in one place. It sits beside the
//! handler rather than inside it because the handler module is at its size
//! limit, and this is the cohesive unit that can leave without splitting the
//! shutdown logic from the state it closes.

use log::warn;

use crate::rate_limited_warner::render_drop_count;

/// Report that `count` records were dropped by this handler.
///
/// Shaped to be passed directly as the reporting closure of
/// [`RateLimitedWarner::warn_if_due`] and [`RateLimitedWarner::flush`], so the
/// refusal paths in [`FemtoHandlerTrait::handle`], the flush-marker path, the
/// closed-handler flush, [`super::FemtoStreamHandler::take_shutdown`], and the
/// destructor all report through this one message.
///
/// The rendered text ends with `log records dropped since the last report`,
/// which `tests/stream_handler_logging_tests.rs` strips to read the count back.
/// That test cannot import this function, so it holds its own copy of the
/// suffix, and `tests/test_flush_drop_ownership.py` matches the whole line for
/// a restored flush count. Changing the wording here means changing both, or
/// the counts the tests assert will silently stop being parsed. "Since the
/// last report" rather than "in the last interval" because a suppressed
/// interval carries its drops into the next report, which can cover more than
/// one interval.
///
/// # Examples
///
/// ```ignore
/// warner.warn_if_due(warn_dropped);
/// ```
///
/// [`FemtoHandlerTrait::handle`]: crate::handler::FemtoHandlerTrait::handle
/// [`FemtoHandlerTrait::flush`]: crate::handler::FemtoHandlerTrait::flush
/// [`RateLimitedWarner::warn_if_due`]: crate::rate_limited_warner::RateLimitedWarner::warn_if_due
/// [`RateLimitedWarner::flush`]: crate::rate_limited_warner::RateLimitedWarner::flush
pub(super) fn warn_dropped(count: u64) {
    warn!(
        "FemtoStreamHandler: {} log records dropped since the last report",
        render_drop_count(count)
    );
}

#[cfg(test)]
mod tests {
    //! Tests for the stream handler's shutdown reporting.

    use crate::formatter::DefaultFormatter;
    use crate::handlers::file::test_support::{install_test_logger, take_logged_messages};
    use crate::stream_handler::FemtoStreamHandler;

    use super::warn_dropped;

    /// The Python `close()` path calls `take_shutdown` directly, so the flush
    /// must live there: the Python object stays alive after `handler.close()`,
    /// and nothing else reports what was still pending.
    #[test]
    fn take_shutdown_reports_pending_drops() {
        let handler = FemtoStreamHandler::new(std::io::sink(), DefaultFormatter);
        handler.warner.record_drop();
        assert_eq!(handler.warner.pending_drops(), 1);

        let shutdown = handler.take_shutdown();
        assert_eq!(
            handler.warner.pending_drops(),
            0,
            "shutdown must report the drops still pending",
        );
        shutdown.wait();
    }

    /// A saturated count is rendered as a lower bound.
    #[test]
    #[serial_test::serial]
    fn a_saturated_count_is_rendered_as_a_lower_bound() {
        install_test_logger();
        warn_dropped(u64::MAX);
        warn_dropped(u64::MAX - 1);

        let messages: Vec<String> = take_logged_messages()
            .into_iter()
            .map(|entry| entry.message)
            .collect();
        let saturated = concat!(
            "FemtoStreamHandler: at least 18446744073709551615 log records ",
            "dropped since the last report"
        );
        let exact_below_saturation =
            "FemtoStreamHandler: 18446744073709551614 log records dropped since the last report";

        assert!(
            messages.iter().any(|message| message == saturated),
            "a saturated count must render as a lower bound: {messages:?}",
        );
        assert!(
            messages
                .iter()
                .any(|message| message == exact_below_saturation),
            "a count one below saturation must stay exact: {messages:?}",
        );
    }
}
