//! Saturated-count rendering tests for the socket handler's drop warnings.
//!
//! The formatters are shared by every socket drop path, so these tests call
//! them directly rather than driving a handler. The contract under test is the
//! rendered text at and below the saturation boundary.

use crate::handlers::file::test_support::{install_test_logger, take_logged_messages};
use crate::socket_handler::warning::{warn_cumulative_drops, warn_pending_drops};

/// A saturated count is rendered as a lower bound, keeping the cause suffix.
#[test]
#[serial_test::serial]
fn a_saturated_count_is_rendered_as_a_lower_bound() {
    install_test_logger();
    warn_cumulative_drops(u64::MAX, "queue full");
    warn_pending_drops(u64::MAX);
    warn_pending_drops(u64::MAX - 1);

    let messages: Vec<String> = take_logged_messages()
        .into_iter()
        .map(|entry| entry.message)
        .collect();
    let saturated_with_cause = concat!(
        "FemtoSocketHandler dropped at least 18446744073709551615 records ",
        "since the last report; triggering cause: queue full"
    );
    let saturated_neutral = concat!(
        "FemtoSocketHandler dropped at least 18446744073709551615 records ",
        "since the last report"
    );
    let exact_below_saturation =
        "FemtoSocketHandler dropped 18446744073709551614 records since the last report";

    assert_eq!(
        messages
            .iter()
            .filter(|message| *message == saturated_with_cause)
            .count(),
        1,
        "a saturated count with a cause must keep the suffix: {messages:?}",
    );
    assert_eq!(
        messages
            .iter()
            .filter(|message| *message == saturated_neutral)
            .count(),
        1,
        "a saturated neutral report must use the same lower bound: {messages:?}",
    );
    assert_eq!(
        messages
            .iter()
            .filter(|message| *message == exact_below_saturation)
            .count(),
        1,
        "a count one below saturation must stay an exact decimal figure: {messages:?}",
    );
}
